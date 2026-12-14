package sh.amux.core.runtime

import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch
import sh.amux.appvalues.DraftAttachment
import sh.amux.appvalues.TerminalCaptureOf
import sh.amux.appvalues.TerminalCopyOf
import sh.amux.appvalues.TerminalDelta
import sh.amux.appvalues.TerminalHeader
import sh.amux.appvalues.TerminalKeyPress
import sh.amux.appvalues.TerminalLine
import sh.amux.appvalues.TerminalListView
import sh.amux.appvalues.TerminalOutcome
import sh.amux.appvalues.TerminalPoint
import sh.amux.appvalues.TerminalRowKey
import sh.amux.appvalues.TerminalSelection

/** What a terminal page draws, as the runtime last handed it over. */
data class TerminalSessionState(
    /** The workspace's terminals, while followed; null until heard. */
    val list: TerminalListView? = null,
    /** The open terminal; null until its first frame. */
    val header: TerminalHeader? = null,
    /** The screen's lines, top first. */
    val lines: List<TerminalLine> = emptyList(),
    /** Rows above the screen read for a look back, by their history row. */
    val history: Map<Long, TerminalLine> = emptyMap(),
    /** A terminal is on its way and nothing of it has come. */
    val opening: Boolean = false,
    /** Why the last terminal asked for could not be opened; with a [header], that terminal is the one before it. */
    val failure: String? = null,
    /** The open terminal is not on its computer any more. */
    val gone: Boolean = false,
    /** What was typed last was dropped, the terminal's computer being out of reach. */
    val unsent: Boolean = false,
)

/**
 * The terminals of a chat's workspace, and the one open on the chat.
 *
 * The terminal runs on the agent's computer, which emulates it; the runtime
 * holds its screen and hands over the lines that changed, and this keeps
 * them for the page to draw. Every key, paste and tap goes back through the
 * runtime, which knows the shell's prompt and ⌃'s state, so none of it is
 * worked out here.
 *
 * The chat model owns one and hands it what the chat's deltas carry. The
 * list is followed while something shows it, counted, since the chat's menu
 * and the terminal page can both be up as one replaces the other.
 */
class TerminalSession(
    private val source: ChatSource,
    private val scope: CoroutineScope,
) {
    private val _state = MutableStateFlow(TerminalSessionState())
    val state: StateFlow<TerminalSessionState> = _state.asStateFlow()

    private var followers = 0

    /** The history rows the page last asked for, read again when the history moves. */
    private var looking: LongRange? = null

    /** Opens asked for; only the newest one's answer says how the page stands. */
    private var opens = 0

    /** A terminal is open on the chat, or on its way. */
    private var open = false

    /** The terminal on the page as another was asked for. */
    private var leaving: String? = null

    private inline fun update(change: (TerminalSessionState) -> TerminalSessionState) {
        _state.value = change(_state.value)
    }

    // --- Following the chat ------------------------------------------------

    internal fun apply(list: TerminalListView?, delta: TerminalDelta?, unsent: Boolean? = null) {
        if (list != null) update { it.copy(list = list) }
        if (delta != null) apply(delta)
        if (unsent != null && open) update { it.copy(unsent = unsent) }
    }

    private fun apply(delta: TerminalDelta) {
        // One on its way as the page left says nothing any more.
        if (!open) return
        val held = _state.value
        val header = delta.header
        // Another terminal's lines say nothing of this one's.
        val fresh = delta.full || held.header?.id != header.id
        update {
            it.copy(
                header = header,
                lines = applied(if (fresh) emptyList() else held.lines, delta),
                history = if (fresh) emptyMap() else it.history,
                opening = it.opening && header.id == leaving,
                // A terminal its computer no longer has comes as one with no screen.
                gone = header.rows == 0u,
            )
        }
        if (fresh || delta.historyMoved) readAgain()
    }

    /** Follows the workspace's terminals until [unfollow]; each call is let go of once. */
    fun follow() {
        followers += 1
        if (followers == 1) source.followTerminals()
    }

    fun unfollow() {
        if (followers == 0) return
        followers -= 1
        if (followers == 0) source.unfollowTerminals()
    }

    // --- Opening and leaving -----------------------------------------------

    /**
     * Opens [id] at the view's size, or with none the terminal used last,
     * or a new one when there is none or [new] asks. The terminal open
     * before is left, not ended, and stays on the page until the other's
     * first screen takes its place. Answers which opening this is, to
     * [leave] it by.
     */
    fun open(id: String?, new: Boolean, cols: Int, rows: Int, dark: Boolean): Int {
        val asked = ++opens
        open = true
        looking = null
        leaving = _state.value.header?.id
        update { it.copy(opening = true, failure = null, gone = false, unsent = false) }
        source.expectTerminal()
        scope.launch {
            val outcome = source.openTerminal(id, new, cols, rows, dark)
            if (asked != opens) return@launch
            // Said again of the one already there, a terminal needs no
            // screen of its own to be open.
            leaving = null
            update {
                it.copy(
                    opening = it.opening && outcome !is TerminalOutcome.Failed && it.header == null,
                    failure = (outcome as? TerminalOutcome.Failed)?.reason,
                )
            }
        }
        return asked
    }

    /** Leaves what [opening] opened, unless another was opened since: one page can go after the next one's has come. */
    fun leave(opening: Int) {
        if (opening == opens) letGo(onPurpose = false)
    }

    /** The person closed the open terminal, which ends one waiting at its prompt. */
    fun close() = letGo(onPurpose = true)

    private fun letGo(onPurpose: Boolean) {
        if (!open) return
        opens += 1
        open = false
        looking = null
        _state.value = TerminalSessionState(list = _state.value.list)
        source.closeTerminal(onPurpose)
    }

    suspend fun end(id: String): TerminalOutcome = source.endTerminal(id)

    // --- Looking back ------------------------------------------------------

    /** Reads [count] history rows from [first] for the page to draw; those still on their way arrive later. */
    fun lookBack(first: Long, count: Int) {
        if (count <= 0) {
            looking = null
            return
        }
        val range = first.coerceAtLeast(0L)..(first + count - 1).coerceAtLeast(0L)
        if (range == looking) return
        looking = range
        readAgain()
    }

    private fun readAgain() {
        val range = looking ?: return
        val read = source.terminalHistory(range.first.toULong(), (range.last - range.first + 1).toInt())
        update { it.copy(history = read.associate { line -> line.row.toLong() to line.line }) }
    }

    // --- Typing, pointing and sizing -----------------------------------------

    fun press(press: TerminalKeyPress) = source.pressInTerminal(press)
    fun rowKey(key: TerminalRowKey) = source.pressRowKey(key)
    fun control(twice: Boolean) = source.tapTerminalControl(twice)
    fun paste(text: String) = source.pasteInTerminal(text)
    fun tap(line: Int, column: Int): Boolean = source.tapTerminal(line, column)
    fun wheel(up: Boolean, line: Int, column: Int) = source.wheelInTerminal(up, line, column)
    fun focus(focused: Boolean) = source.focusTerminal(focused)
    fun resize(cols: Int, rows: Int) = source.resizeTerminal(cols, rows)
    fun raise() = source.raiseTerminal()
    fun appearance(dark: Boolean) = source.terminalAppearance(dark)
    fun wordAt(point: TerminalPoint): TerminalSelection? = source.terminalWordAt(point)

    /** What [of] names, captured on the agent's computer as an attachment for its composer. */
    suspend fun capture(of: TerminalCaptureOf): Result<DraftAttachment> =
        when (val outcome = source.captureTerminal(of)) {
            is TerminalOutcome.Captured -> Result.success(outcome.attachment)
            is TerminalOutcome.Failed -> Result.failure(RuntimeFailure(outcome.reason))
            else -> Result.failure(RuntimeFailure(NOTHING_CAPTURED))
        }

    /** The text of a selection or of a command's output, whatever of it the page has not read. */
    suspend fun copy(of: TerminalCopyOf): Result<String> =
        when (val outcome = source.copyTerminal(of)) {
            is TerminalOutcome.Copied -> Result.success(outcome.text)
            is TerminalOutcome.Failed -> Result.failure(RuntimeFailure(outcome.reason))
            else -> Result.failure(RuntimeFailure("The text could not be read."))
        }

    companion object {
        private const val NOTHING_CAPTURED = "Nothing was captured."

        private val BLANK = TerminalLine(spans = emptyList(), wrapped = false, mark = null, links = emptyList())

        /** [held] with what [delta] moved: every line its own of a full one, the changed ones of the rest. */
        internal fun applied(held: List<TerminalLine>, delta: TerminalDelta): List<TerminalLine> {
            val rows = delta.header.rows.toInt()
            val lines = if (delta.full) MutableList(rows) { BLANK } else held.take(rows).toMutableList()
            while (lines.size < rows) lines += BLANK
            for (moved in delta.lines) {
                val index = moved.index.toInt()
                if (index in lines.indices) lines[index] = moved.line
            }
            return lines
        }
    }
}
