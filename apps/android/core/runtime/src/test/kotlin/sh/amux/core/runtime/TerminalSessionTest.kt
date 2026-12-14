package sh.amux.core.runtime

import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import sh.amux.appvalues.DraftAttachment
import sh.amux.appvalues.TerminalAttachment
import sh.amux.appvalues.TerminalCaptureOf
import sh.amux.appvalues.TerminalCopyOf
import sh.amux.appvalues.TerminalControlKey
import sh.amux.appvalues.TerminalDelta
import sh.amux.appvalues.TerminalHeader
import sh.amux.appvalues.TerminalHistoryLine
import sh.amux.appvalues.TerminalItem
import sh.amux.appvalues.TerminalLine
import sh.amux.appvalues.TerminalLineAt
import sh.amux.appvalues.TerminalListView
import sh.amux.appvalues.TerminalOutcome
import sh.amux.appvalues.TerminalRunState
import sh.amux.uiview.TerminalInk
import sh.amux.uiview.TerminalSpan
import sh.amux.uiview.TerminalUnderlineStyle

@OptIn(ExperimentalCoroutinesApi::class)
class TerminalSessionTest {
    /** A chat whose terminals answer what the test says, and that writes down what it was asked. */
    private class TerminalChat(base: ChatSource = ReviewChat()) : ChatSource by base {
        var follows = 0
        var unfollows = 0
        val closes = mutableListOf<Boolean>()
        val opened = mutableListOf<Pair<String?, Boolean>>()
        val historyAsked = mutableListOf<LongRange>()
        var outcome = CompletableDeferred<TerminalOutcome>()
        var capture: TerminalOutcome = TerminalOutcome.Failed("no")
        var copy: TerminalOutcome = TerminalOutcome.Failed("no")
        var rows: Map<Long, TerminalLine> = emptyMap()

        override fun followTerminals() { follows += 1 }
        override fun unfollowTerminals() { unfollows += 1 }
        override fun closeTerminal(onPurpose: Boolean) { closes += onPurpose }
        override suspend fun openTerminal(id: String?, new: Boolean, cols: Int, rows: Int, dark: Boolean): TerminalOutcome {
            opened += id to new
            return outcome.await()
        }
        override suspend fun captureTerminal(of: TerminalCaptureOf): TerminalOutcome = capture
        override suspend fun copyTerminal(of: TerminalCopyOf): TerminalOutcome = copy
        override fun terminalHistory(first: ULong, count: Int): List<TerminalHistoryLine> {
            val asked = first.toLong() until first.toLong() + count
            historyAsked += asked
            return asked.mapNotNull { row -> rows[row]?.let { TerminalHistoryLine(row.toULong(), it) } }
        }
    }

    private fun words(line: TerminalLine): String = line.spans.joinToString("") { it.text }

    private fun line(text: String) = TerminalLine(
        spans = listOf(
            TerminalSpan(
                text = text,
                cells = text.length.toUInt(),
                column = 0u,
                fg = TerminalInk.Default,
                bg = TerminalInk.Default,
                bold = false,
                italic = false,
                faint = false,
                inverse = false,
                invisible = false,
                strikethrough = false,
                underline = TerminalUnderlineStyle.NONE,
                underlineColor = TerminalInk.Default,
            ),
        ),
        wrapped = false,
        mark = null,
        links = emptyList(),
    )

    private fun item(id: String) = TerminalItem(
        id = id, name = "zsh", state = TerminalRunState.PROMPT, command = "", exitCode = null,
        lastLine = "", cwd = "/work", views = 1u, runningSinceMs = 0uL, usedAtMs = 0uL,
    )

    private fun header(id: String = "a", rows: Int = 3, scrollback: Int = 0) = TerminalHeader(
        id = id, item = item(id), cols = 20u, rows = rows.toUInt(), cursor = null, title = "",
        altScreen = false, mouse = false, password = false, bracketedPaste = true, sizedHere = true,
        sizedFor = "", views = 1u, scrollback = scrollback.toULong(), connected = true, exited = false,
        exitCode = null, finished = false, keys = emptyList(), control = TerminalControlKey.OFF,
    )

    private fun delta(header: TerminalHeader, full: Boolean, vararg lines: Pair<Int, String>, historyMoved: Boolean = false) =
        TerminalDelta(
            header = header,
            full = full,
            lines = lines.map { (index, text) -> TerminalLineAt(index.toUInt(), line(text)) },
            historyMoved = historyMoved,
        )

    @Test
    fun aFullDeltaReplacesTheScreenAndALaterOneOnlyItsLines() {
        val full = TerminalSession.applied(listOf(line("old"), line("old")), delta(header(), true, 0 to "\$ ls", 1 to "src"))
        assertEquals(listOf("\$ ls", "src", ""), full.map(::words))
        val changed = TerminalSession.applied(full, delta(header(), false, 2 to "docs"))
        assertEquals(listOf("\$ ls", "src", "docs"), changed.map(::words))
        assertTrue("an unchanged line is the one held", changed[0] === full[0])
    }

    @Test
    fun aScreenOfAnotherSizeKeepsNoLinePastItAndALineOffItIsDropped() {
        val held = List(5) { line("l$it") }
        val cut = TerminalSession.applied(held, delta(header(rows = 2), false, 7 to "nowhere"))
        assertEquals(listOf("l0", "l1"), cut.map(::words))
        val grown = TerminalSession.applied(cut, delta(header(rows = 4), false, 3 to "new"))
        assertEquals(listOf("l0", "l1", "", "new"), grown.map(::words))
    }

    @Test
    fun theTerminalBeforeStaysUntilTheOthersScreenComes() = runTest {
        val chat = TerminalChat()
        val session = TerminalSession(chat, this)
        session.open(null, new = false, cols = 20, rows = 3, dark = true)
        runCurrent()
        assertTrue(session.state.value.opening)
        assertNull(session.state.value.header)
        session.apply(null, delta(header("a"), true, 0 to "first"))
        chat.outcome.complete(TerminalOutcome.Done)
        runCurrent()
        assertFalse(session.state.value.opening)

        chat.outcome = CompletableDeferred()
        session.open(null, new = true, cols = 20, rows = 3, dark = true)
        runCurrent()
        session.apply(null, delta(header("a"), false, 1 to "still here"))
        assertTrue("the one left says nothing of the one on its way", session.state.value.opening)
        assertEquals("first", words(session.state.value.lines[0]))
        session.apply(null, delta(header("b"), false, 2 to "other"))
        assertFalse(session.state.value.opening)
        assertEquals(listOf("", "", "other"), session.state.value.lines.map(::words))
        assertEquals(listOf(null to false, null to true), chat.opened)
        chat.outcome.complete(TerminalOutcome.Done)
    }

    @Test
    fun aTerminalThatWouldNotOpenSaysWhyAndALeftOneDrawsNothing() = runTest {
        val chat = TerminalChat()
        val session = TerminalSession(chat, this)
        chat.outcome.complete(TerminalOutcome.Failed("The computer is away."))
        session.open("a", new = false, cols = 20, rows = 3, dark = false)
        runCurrent()
        assertEquals("The computer is away.", session.state.value.failure)
        assertFalse(session.state.value.opening)

        session.close()
        session.apply(null, delta(header("a"), true, 0 to "late"))
        assertNull(session.state.value.header)
        assertEquals(listOf(true), chat.closes)
    }

    @Test
    fun whatWasTypedOutOfReachIsSaidNotToBeSentUntilAnotherTerminalIsOpened() = runTest {
        val chat = TerminalChat()
        val session = TerminalSession(chat, this)
        chat.outcome.complete(TerminalOutcome.Done)
        session.open("a", new = false, cols = 20, rows = 3, dark = false)
        session.apply(null, null, unsent = true)
        assertTrue(session.state.value.unsent)
        session.apply(null, delta(header("a"), true, 0 to "back"))
        assertTrue("its screen coming back sends nothing of it", session.state.value.unsent)
        session.apply(null, null, unsent = false)
        assertFalse(session.state.value.unsent)
        session.apply(null, null, unsent = true)
        session.open("b", new = false, cols = 20, rows = 3, dark = false)
        assertFalse(session.state.value.unsent)
        runCurrent()
    }

    @Test
    fun aTerminalItsComputerLostIsSaidGone() = runTest {
        val chat = TerminalChat()
        val session = TerminalSession(chat, this)
        chat.outcome.complete(TerminalOutcome.Done)
        session.open("a", new = false, cols = 20, rows = 3, dark = false)
        session.apply(null, delta(header("a", rows = 0), true))
        runCurrent()
        assertTrue(session.state.value.gone)
    }

    @Test
    fun rowsLookedBackAtAreReadAgainWhenTheHistoryMoves() = runTest {
        val chat = TerminalChat()
        chat.outcome.complete(TerminalOutcome.Done)
        val session = TerminalSession(chat, this)
        session.open("a", new = false, cols = 20, rows = 3, dark = false)
        session.apply(null, delta(header(scrollback = 50), true, 0 to "now", historyMoved = true))
        assertTrue("nothing is read until the page looks back", chat.historyAsked.isEmpty())

        session.lookBack(first = 40, count = 5)
        session.lookBack(first = 40, count = 5)
        assertEquals(listOf(40L..44L), chat.historyAsked)
        assertTrue(session.state.value.history.isEmpty())
        chat.rows = mapOf(41L to line("then"))
        session.apply(null, delta(header(scrollback = 50), false, historyMoved = true))
        assertEquals("then", session.state.value.history[41L]?.let(::words))
        session.lookBack(first = 0, count = 0)
        session.apply(null, delta(header(scrollback = 51), false, historyMoved = true))
        assertEquals(2, chat.historyAsked.size)
        runCurrent()
    }

    @Test
    fun theListIsFollowedWhileAnythingShowsIt() = runTest {
        val chat = TerminalChat()
        val session = TerminalSession(chat, this)
        session.follow()
        session.follow()
        session.unfollow()
        assertEquals(1 to 0, chat.follows to chat.unfollows)
        session.unfollow()
        session.unfollow()
        assertEquals(1 to 1, chat.follows to chat.unfollows)
        session.apply(TerminalListView(offered = true, terminals = listOf(item("a"))), null)
        assertEquals("a", session.state.value.list?.terminals?.single()?.id)
    }

    @Test
    fun aCaptureIsTheDraftsAttachmentOrWhyThereIsNone() = runTest {
        val chat = TerminalChat()
        val session = TerminalSession(chat, this)
        val attachment = DraftAttachment.Terminal(
            TerminalAttachment(name = "cargo-output.txt", command = "cargo test", exitCode = 101, text = "\$ cargo test", file = null, card = ByteArray(0)),
        )
        chat.capture = TerminalOutcome.Captured(attachment)
        assertEquals(attachment, session.capture(TerminalCaptureOf.Screen).getOrThrow())
        chat.capture = TerminalOutcome.Failed("gone")
        assertEquals("gone", session.capture(TerminalCaptureOf.Screen).exceptionOrNull()?.failureDescription)
    }

    @Test
    fun aCopyIsTheWholeTextOrWhyThereIsNone() = runTest {
        val chat = TerminalChat()
        val session = TerminalSession(chat, this)
        chat.copy = TerminalOutcome.Copied("cat: b: No such file\nand more")
        assertEquals("cat: b: No such file\nand more", session.copy(TerminalCopyOf.Output(4uL)).getOrThrow())
        chat.copy = TerminalOutcome.Failed("gone")
        assertEquals("gone", session.copy(TerminalCopyOf.Output(4uL)).exceptionOrNull()?.failureDescription)
    }

    @Test
    fun aPageGoingAfterTheNextOnesCameLeavesThatOneOpen() = runTest {
        val chat = TerminalChat()
        val session = TerminalSession(chat, this)
        chat.outcome.complete(TerminalOutcome.Done)
        val first = session.open("a", new = false, cols = 20, rows = 3, dark = false)
        val second = session.open("b", new = false, cols = 20, rows = 3, dark = false)
        session.leave(first)
        assertTrue(chat.closes.isEmpty())
        session.leave(second)
        assertEquals(listOf(false), chat.closes)
        runCurrent()
    }
}
