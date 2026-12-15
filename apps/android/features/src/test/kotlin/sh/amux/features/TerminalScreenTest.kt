package sh.amux.features

import android.view.inputmethod.EditorInfo
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.longClick
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTouchInput
import androidx.test.core.app.ApplicationProvider
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import sh.amux.appvalues.TerminalCaptureOf
import sh.amux.appvalues.TerminalControlKey
import sh.amux.appvalues.TerminalHeader
import sh.amux.appvalues.TerminalItem
import sh.amux.appvalues.TerminalKeyPress
import sh.amux.appvalues.TerminalLine
import sh.amux.appvalues.TerminalMarkView
import sh.amux.appvalues.TerminalNamedKey
import sh.amux.appvalues.TerminalPoint
import sh.amux.appvalues.TerminalRowKey
import sh.amux.appvalues.TerminalRunState
import sh.amux.appvalues.TerminalSelection
import sh.amux.design.AmuxTheme

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class TerminalScreenTest {
    @get:Rule
    val compose = createComposeRule()

    private val item = TerminalItem(
        id = "a1",
        name = "zsh",
        state = TerminalRunState.PROMPT,
        command = "",
        exitCode = null,
        lastLine = "",
        cwd = "/Users/ada/src/amux",
        views = 1u,
        runningSinceMs = 0uL,
        usedAtMs = 0uL,
    )

    private val header = TerminalHeader(
        id = "a1",
        item = item,
        cols = 40u,
        rows = 10u,
        cursor = null,
        title = "",
        altScreen = false,
        mouse = false,
        password = false,
        bracketedPaste = true,
        sizedHere = true,
        sizedFor = "",
        views = 1u,
        scrollback = 0uL,
        connected = true,
        exited = false,
        exitCode = null,
        finished = false,
        keys = listOf(TerminalRowKey.TAB, TerminalRowKey.CONTROL, TerminalRowKey.KEYBOARD),
        control = TerminalControlKey.OFF,
    )

    private fun show(header: TerminalHeader?, callbacks: TerminalCallbacks = TerminalCallbacks(), state: TerminalScreenState = TerminalScreenState()) {
        compose.setContent {
            AmuxTheme { TerminalScreen(state = state.copy(header = header), callbacks = callbacks, keyboardShown = false) }
        }
    }

    private fun menu(tag: String) {
        compose.onNodeWithTag(TerminalTags.MORE).performClick()
        compose.onNodeWithTag(tag).performClick()
    }

    @Test
    fun aTapOnControlArmsItAtOnceAndTypesNothing() {
        val keys = mutableListOf<TerminalRowKey>()
        val control = mutableListOf<Boolean>()
        show(header, TerminalCallbacks(onRowKey = { keys += it }, onControl = { control += it }))

        compose.onNodeWithTag(TerminalTags.key(TerminalRowKey.TAB)).performClick()
        compose.onNodeWithTag(TerminalTags.key(TerminalRowKey.CONTROL)).performClick()
        assertEquals(listOf(false), control)
        assertEquals(listOf(TerminalRowKey.TAB), keys)
    }

    @Test
    fun oneHoldPicksTheWordTheTerminalFindsThere() {
        val holds = mutableListOf<TerminalPoint>()
        val copied = mutableListOf<TerminalSelection>()
        var held by mutableStateOf<TerminalHold?>(null)
        compose.setContent {
            AmuxTheme {
                TerminalScreen(
                    state = TerminalScreenState(header = header, held = held),
                    callbacks = TerminalCallbacks(onHold = { holds += it }, onCopySelection = { copied += it }),
                    keyboardShown = false,
                )
            }
        }

        compose.onNodeWithTag(TerminalTags.GRID).performTouchInput { longClick(center) }
        assertEquals(1, holds.size)
        compose.onNodeWithTag(TerminalTags.COPY).assertDoesNotExist()

        // The answer comes after the finger has lifted.
        val at = holds[0]
        val word = TerminalSelection(at.copy(column = at.column - 2u), at.copy(column = at.column + 2u))
        held = TerminalHold(holds[0], word)
        compose.onNodeWithTag(TerminalTags.COPY).performClick()
        assertEquals(listOf(word), copied)
    }

    @Test
    fun aPasteGoesAsItIsForTheTerminalToAskAbout() {
        val pasted = mutableListOf<String>()
        show(header, TerminalCallbacks(onPaste = { pasted += it }, clipboard = { "make\nmake install" }))

        menu(TerminalTags.MENU_PASTE)
        assertEquals(listOf("make\nmake install"), pasted)
    }

    @Test
    fun whatTheTerminalAsksAboutAPasteIsDrawnAndAnswered() {
        val answers = mutableListOf<Boolean>()
        show(header, TerminalCallbacks(onAnswer = { answers += it }), TerminalScreenState(asking = TerminalAsking.Paste(lines = 2)))

        compose.onNodeWithText("Paste several lines?").assertIsDisplayed()
        compose.onNodeWithTag(TerminalTags.CONFIRM).performClick()
        assertEquals(listOf(true), answers)
    }

    @Test
    fun whatWasTypedOutOfReachIsSaidNotToBeSent() {
        show(header.copy(connected = false), state = TerminalScreenState(unsent = true))

        compose.onNodeWithText("What you typed wasn’t sent").assertIsDisplayed()
    }

    @Test
    fun aScreenReaderSendsACommandByItsWords() {
        val sent = mutableListOf<TerminalCaptureOf>()
        fun line(mark: TerminalMarkView?) = TerminalLine(spans = emptyList(), wrapped = false, mark = mark, links = emptyList())
        val mark = TerminalMarkView(command = "cargo test", exitCode = 101, durationMs = 9_000uL, row = 4uL)
        show(
            header,
            TerminalCallbacks(onSend = { sent += it }),
            TerminalScreenState(lines = listOf(line(mark), line(null), line(mark.copy(command = "ls", row = 6uL)))),
        )

        val offered = compose.onNodeWithTag(TerminalTags.GRID).fetchSemanticsNode()
            .config.getOrNull(SemanticsActions.CustomActions).orEmpty()
        assertEquals(listOf("Send “ls” to Chat", "Send “cargo test” to Chat"), offered.map { it.label })
        compose.runOnIdle { offered.last().action() }
        assertEquals(listOf<TerminalCaptureOf>(TerminalCaptureOf.Command(4uL)), sent)
    }

    @Test
    fun endingIsAskedOfTheTerminal() {
        val ended = mutableListOf<String>()
        show(header.copy(item = item.copy(state = TerminalRunState.RUNNING)), TerminalCallbacks(onEnd = { ended += it }))

        menu(TerminalTags.MENU_END)
        assertEquals(listOf("a1"), ended)
    }

    @Test
    fun whatTheTerminalAsksAboutEndingIsDrawnAndAnswered() {
        val answers = mutableListOf<Boolean>()
        show(header, TerminalCallbacks(onAnswer = { answers += it }), TerminalScreenState(asking = TerminalAsking.End("npm run dev")))

        compose.onNodeWithText("npm run dev is still running and will be stopped.").assertIsDisplayed()
        compose.onNodeWithTag(TerminalTags.CONFIRM).performClick()
        assertEquals(listOf(true), answers)
    }

    @Test
    fun aTerminalSizedForAnotherDeviceOffersThisPhonesSize() {
        var taken = 0
        show(header.copy(sizedHere = false, sizedFor = "studio"), TerminalCallbacks(onUseThisPhone = { taken += 1 }))
        compose.onNodeWithText("Sized for studio").assertIsDisplayed()
        compose.onNodeWithTag(TerminalTags.USE_PHONE).performClick()
        assertEquals(1, taken)
    }

    @Test
    fun theWholeScreenCanBeSentToTheChat() {
        val sent = mutableListOf<TerminalCaptureOf>()
        show(header, TerminalCallbacks(onSend = { sent += it }))
        menu(TerminalTags.MENU_SEND_SCREEN)
        assertEquals(listOf<TerminalCaptureOf>(TerminalCaptureOf.Screen), sent)
    }

    @Test
    fun aShellThatEndedHasANewTerminalWhereItsKeysWere() {
        var asked = 0
        show(header.copy(exited = true, exitCode = 3), TerminalCallbacks(onNewTerminal = { asked += 1 }))
        compose.onNodeWithText("The shell exited with status 3.").assertIsDisplayed()
        compose.onNodeWithTag(TerminalTags.key(TerminalRowKey.TAB)).assertDoesNotExist()
        compose.onNodeWithTag(TerminalTags.NEW).performClick()
        assertEquals(1, asked)
    }

    @Test
    fun thePageSaysItsSizeBeforeThereIsATerminalToOpen() {
        val sizes = mutableListOf<Pair<Int, Int>>()
        show(null, TerminalCallbacks(onSize = { cols, rows -> sizes += cols to rows }))
        compose.waitForIdle()
        val (cols, rows) = sizes.single()
        assertTrue("$cols x $rows", cols >= 20 && rows >= 10)
        compose.onNodeWithText("Opening a terminal").assertIsDisplayed()
    }

    @Test
    fun whatTheKeyboardTypesIsSentAsItIsTyped() {
        val pressed = mutableListOf<TerminalKeyPress>()
        val pasted = mutableListOf<String>()
        val view = TerminalInputView(ApplicationProvider.getApplicationContext()).apply {
            onPress = { pressed += it }
            onPaste = { pasted += it }
        }
        val typing = view.onCreateInputConnection(EditorInfo())
        val rubOut = TerminalKeys.plain(TerminalNamedKey.BACKSPACE)

        typing.commitText("l", 1)
        typing.commitText("\n", 1)
        typing.deleteSurroundingText(1, 0)
        assertEquals(listOf(TerminalKeyPress.Text("l"), TerminalKeys.plain(TerminalNamedKey.ENTER), rubOut), pressed)

        // A keyboard that changes a word as it goes has the change typed out.
        pressed.clear()
        typing.setComposingText("gti", 1)
        typing.setComposingText("git", 1)
        typing.commitText("git ", 1)
        assertEquals(
            listOf(TerminalKeyPress.Text("gti"), rubOut, rubOut, TerminalKeyPress.Text("it"), TerminalKeyPress.Text(" ")),
            pressed,
        )

        typing.commitText("one\ntwo", 1)
        assertEquals(listOf("one\ntwo"), pasted)
    }

    @Test
    fun aRunIsOneCharacterOnlyWhenItIsWideOrComposed() {
        assertFalse(standsAlone("ab", 2))
        assertFalse(standsAlone("──", 2))
        assertFalse(standsAlone("❯ ", 2))
        assertFalse(standsAlone("a", 1))
        assertTrue("a wide one", standsAlone("日", 2))
        assertTrue("written as two units", standsAlone("🚀", 2))
        assertTrue("a flag", standsAlone("🇩🇪", 2))
        assertTrue("a wide one with a mark", standsAlone("が", 2))
        assertTrue("a narrow one drawn as a picture", standsAlone("❤️", 2))
        assertTrue("a letter with a mark", standsAlone("é", 1))
    }
}
