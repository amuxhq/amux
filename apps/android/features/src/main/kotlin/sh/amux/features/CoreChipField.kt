package sh.amux.features

import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.text.input.InputTransformation
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.delete
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.text.TextRange
import sh.amux.appcore.Chip
import sh.amux.appcore.Edit
import sh.amux.appcore.GivenView
import sh.amux.appcore.Words
import sh.amux.uiformat.AttachmentView
import sh.amux.uiformat.pastesAsAttachment

/**
 * The core's words in a field that draws each of their files as a chip.
 *
 * Each file the core lists among the words has a character of its own in
 * the field, from Unicode's private use area, which no keyboard types, so a
 * deletion, a cut or an undo moves or takes it as it would a letter; it
 * goes to the core as [FILE_PLACE], the files in the order their characters
 * stand. Otherwise it is a [CoreField]: the field owns what is being
 * written, each edit goes to the core with the number of the words it was
 * made to, and words the core hands back under a new number replace
 * what the field holds.
 *
 * A paste the shared layer takes as an attachment is not put in: it goes to
 * the core as one, to come back among the words as a file.
 */
@Stable
internal class CoreChipField(
    private val given: () -> GivenView?,
    private val chips: () -> List<Chip>,
    private val typed: (Edit) -> Unit,
    private val pasted: (text: String, at: UInt) -> Unit,
    private val composing: (TextFieldState) -> TextRange? = { it.composition },
    private val caretAway: CaretAway? = null,
) {
    /**
     * For a core that does otherwise while the words are being changed rather than gone on with:
     * whether the caret is away from their end, or something in them is selected. [known] is what
     * the core has now, and [says] tells it otherwise.
     */
    class CaretAway(val known: () -> Boolean, val says: (Boolean) -> Unit)

    private var toldAway = caretAway?.known?.invoke() ?: false

    val state = TextFieldState()

    private val marks = mutableMapOf<UInt, Char>()
    private val files = mutableMapOf<Char, UInt>()
    private var next = FIRST_MARK

    private val held = HeldWords()

    /** Whether [c] stands for a file here, rather than for itself. */
    fun isMark(c: Char): Boolean = c in files

    fun viewAt(c: Char): AttachmentView? = files[c]?.let { file -> chips().firstOrNull { it.file == file }?.view }

    /** Takes out the file whose character is at [index], as a deletion would. */
    fun remove(index: Int) {
        if (index !in 0 until state.text.length || !isMark(state.text[index])) return
        state.edit { delete(index, index + 1) }
    }

    @OptIn(ExperimentalFoundationApi::class)
    val typing = InputTransformation {
        if (changes.changeCount != 1) return@InputTransformation
        val range = changes.getRange(0)
        val words = asCharSequence().substring(range.min, range.max)
        if (words.length > 1 && words.none(::isMark) && pastesAsAttachment(words)) {
            replace(range.min, range.max, "")
            selection = TextRange(range.min)
            handOver()
            // Kept as the agent reads text, each line ending in a line feed.
            pasted(words.replace("\r\n", "\n"), range.min.toUInt())
        }
    }

    /** Hands each edit the field makes to the core, syncing deferred core updates once IME composition ends. */
    suspend fun hand() {
        snapshotFlow { Triple(state.text.toString(), state.selection, composing(state)) }.collect { (_, _, composition) ->
            handOver()
            if (composition == null) level()
        }
    }

    /**
     * Hands the core what was written since the last edit it was handed, and where the caret is. [hand] does so only once the
     * frame it was written in is drawn, so anything done with the words before that does this first.
     */
    fun handOver() {
        held.typed(core(state.text.toString()))?.let(typed)
        val away = state.selection != TextRange(state.text.length)
        if (caretAway != null && away != toldAway) {
            toldAway = away
            caretAway.says(away)
        }
    }

    /** Takes the core's words if they are others than the field was given. */
    fun level() {
        if (composing(state) != null || given()?.rev == held.rev) return
        val now = state.text.toString()
        // What was typed since the last edit was handed over goes first, or
        // the words put in its place would lose it.
        handOver()
        val given = given() ?: return
        held.take(given)
        val shown = shown(given.words)
        if (shown == now) return
        // The caret goes before what stood after it, as when something is
        // put in there or ahead of everything, else to the end.
        val after = now.substring(state.selection.max.coerceAtMost(now.length))
        val caret = if (shown.endsWith(after)) shown.length - after.length else shown.length
        state.edit {
            replace(0, length, shown)
            selection = TextRange(caret)
        }
    }

    /** The field's text as the core has it. */
    private fun core(text: String): Words {
        val inOrder = mutableListOf<UInt>()
        val words = buildString {
            for (c in text) {
                val file = files[c]
                if (file == null) {
                    append(c)
                } else {
                    inOrder += file
                    append(FILE_PLACE)
                }
            }
        }
        return Words(text = words, files = inOrder)
    }

    /** The core's words as the field shows them. */
    private fun shown(words: Words): String {
        var at = 0
        return buildString {
            for (c in words.text) {
                val file = if (c == FILE_PLACE) words.files.getOrNull(at++) else null
                append(if (file == null) c else mark(file))
            }
        }
    }

    private fun mark(file: UInt): Char = marks.getOrPut(file) {
        var mark = next
        while (mark in files) mark = if (mark == LAST_MARK) FIRST_MARK else mark + 1
        next = if (mark == LAST_MARK) FIRST_MARK else mark + 1
        files[mark] = file
        mark
    }

    private companion object {
        /**
         * The characters files are given, in Unicode's private use area: from
         * past its first page, which icon fonts fill first, to short of its
         * last character, which Apple's logo takes.
         */
        const val FIRST_MARK: Char = '\ue100'
        const val LAST_MARK: Char = '\uf8fe'
    }
}

/**
 * A [CoreChipField] over what [given] reads, the files in it drawn from
 * [chips]; each edit goes to [typed], and a long paste to [pasted]. [caretAway] is
 * as the field first has it.
 */
@Composable
internal fun rememberCoreChipField(
    given: () -> GivenView?,
    chips: () -> List<Chip>,
    typed: (Edit) -> Unit,
    pasted: (text: String, at: UInt) -> Unit,
    caretAway: CoreChipField.CaretAway? = null,
): CoreChipField {
    val read by rememberUpdatedState(given)
    val files by rememberUpdatedState(chips)
    val send by rememberUpdatedState(typed)
    val paste by rememberUpdatedState(pasted)
    val field = remember {
        CoreChipField(
            given = { read() },
            chips = { files() },
            typed = { send(it) },
            pasted = { text, at -> paste(text, at) },
            caretAway = caretAway,
        ).also { it.level() }
    }
    LaunchedEffect(field) { field.hand() }
    LaunchedEffect(given()?.rev) { field.level() }
    return field
}
