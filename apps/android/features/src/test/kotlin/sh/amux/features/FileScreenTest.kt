package sh.amux.features

import android.graphics.Bitmap
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertTextContains
import androidx.compose.ui.test.assertTextEquals
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performFirstLinkClick
import androidx.compose.ui.test.performScrollToNode
import androidx.compose.ui.text.TextLayoutResult
import java.io.ByteArrayOutputStream
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import sh.amux.design.AmuxDesign
import sh.amux.design.AmuxTheme
import sh.amux.design.Appearance
import sh.amux.appcore.FileBody
import sh.amux.appcore.FileCrumb
import sh.amux.uiformat.FileLink
import sh.amux.appcore.FileMarks
import sh.amux.appcore.FilesProblem
import sh.amux.appcore.LinesChanged
import sh.amux.appcore.MarkedLines
import sh.amux.appcore.FilePage
import sh.amux.uiformat.HighlightedCode
import sh.amux.uiformat.InlineRun
import sh.amux.uiformat.Markdown
import sh.amux.uiformat.ProseBlock

@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [34], qualifiers = "w412dp-h915dp-xxhdpi")
class FileScreenTest {
    @get:Rule
    val composeRule = createComposeRule()

    private val link = FileLink(path = "src/main.rs")
    private val actions = mutableListOf<FileAction>()

    private fun page(
        body: FileBody,
        line: Int? = null,
        lastLine: Int? = null,
        cut: Boolean = false,
        size: Long = 20_480L,
        path: String = "/app/src/main.rs",
    ) = FilePage(
        path = path, name = path.substringAfterLast('/'), place = path.removePrefix("/app/"), crumbs = crumbs, scopes = emptyList(), size = size.toULong(), cut = cut,
        line = line?.toUInt(), lastLine = lastLine?.toUInt(), body = body,
    )

    private val crumbs = listOf(FileCrumb("app", "/app"), FileCrumb("src", "/app/src"), FileCrumb("main.rs", "/app/src/main.rs"))

    private fun numbered(count: Int) = FileBody.Text((1..count).joinToString("\n") { "let x = $it;" })

    private fun words(text: String, file: FileLink? = null) = InlineRun(
        text = text, strong = false, emphasis = false, strikethrough = false, code = false, file = file,
    )

    private fun show(state: FileScreenState, highlighting: CodeHighlighting = CodeHighlighting.Plain) {
        show(highlighting) { state }
    }

    private fun show(highlighting: CodeHighlighting = CodeHighlighting.Plain, state: () -> FileScreenState) {
        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                CompositionLocalProvider(LocalCodeHighlighting provides highlighting) {
                    FileScreen(state = state(), onAction = { actions += it })
                }
            }
        }
    }

    private fun menu(tag: String) {
        composeRule.onNodeWithTag(FileTags.MORE).performClick()
        composeRule.onNodeWithTag(tag).performClick()
    }

    @Test
    fun itSaysItIsReadingThenWhyItCouldNotAndTriesAgain() {
        var state by mutableStateOf(FileScreenState(link = link, device = "desk"))
        show { state }
        composeRule.onNodeWithText("main.rs").assertIsDisplayed()
        composeRule.onNodeWithTag(FileTags.SUBTITLE).assertTextEquals("desk")
        composeRule.onNodeWithTag(FilesTags.LOADING).assertIsDisplayed()
        composeRule.onNodeWithTag(FileTags.MORE).assertDoesNotExist()

        state = FileScreenState(link = link, device = "desk", problem = FilesProblem.Gone)
        composeRule.onNodeWithTag(FilesTags.PROBLEM).assertTextEquals("This file is gone.")
        composeRule.onNodeWithTag(FilesTags.TRY_AGAIN).performClick()
        composeRule.onNodeWithTag(FileTags.BACK).performClick()
        assertEquals(listOf(FileAction.Refresh, FileAction.Back), actions)
    }

    @Test
    fun codeOpensOnTheNamedLinesWithTheLinesAboveThemInSight() {
        show(FileScreenState(link = link, device = "desk", page = page(numbered(5_000), line = 3_000, lastLine = 3_002)))
        composeRule.onNodeWithTag(FileTags.line(2_997), useUnmergedTree = true).assertIsDisplayed()
        composeRule.onNodeWithTag(FileTags.line(3_002), useUnmergedTree = true).assertIsDisplayed()
        // Only what is on screen is laid out.
        composeRule.onNodeWithTag(FileTags.line(1), useUnmergedTree = true).assertDoesNotExist()
        composeRule.onNodeWithTag(FileTags.line(4_000), useUnmergedTree = true).assertDoesNotExist()
    }

    @Test
    fun aLineNamedPastTheEndOpensOnTheEnd() {
        show(FileScreenState(link = link, device = "desk", page = page(numbered(300), line = 900)))
        composeRule.onNodeWithTag(FileTags.line(300), useUnmergedTree = true).assertIsDisplayed()
    }

    @Test
    fun codeIsColouredAsTheSharedViewAnswers() {
        val asked = mutableListOf<CodeHighlighting.Request>()
        val keyword = listOf(0u, 3u, 1u)
        val highlighting = CodeHighlighting { request ->
            asked += request
            HighlightedCode(
                lines = listOf(keyword),
                hashes = listOf(lineHash("let x = 1;")),
            )
        }
        show(FileScreenState(link = link, device = "desk", page = page(numbered(1))), highlighting)
        composeRule.waitUntil { asked.isNotEmpty() }
        val expected = AmuxDesign.App.colors(Appearance.Light).syntax.keyword
        composeRule.waitUntil { inkOf("let x = 1;") == expected }
        assertEquals(CodeHighlighting.Request.File("/app/src/main.rs", "let x = 1;"), asked.first())
    }

    /** The colour the first word of [line] is drawn in, once it has one of its own. */
    private fun inkOf(line: String): Color? {
        val layouts = mutableListOf<TextLayoutResult>()
        composeRule.onNodeWithText(line, useUnmergedTree = true).fetchSemanticsNode()
            .config.getOrNull(SemanticsActions.GetTextLayoutResult)?.action?.invoke(layouts)
        return layouts.singleOrNull()?.layoutInput?.text?.spanStyles?.firstOrNull()?.item?.color
    }

    @Test
    fun proseIsAPageUntilItsSourceIsAskedFor() {
        val prose = FileBody.Prose(
            Markdown(source = "# Title", blocks = listOf(ProseBlock.Heading(level = 1u, text = listOf(words("Title"))))),
        )
        var state by mutableStateOf(FileScreenState(link = link, device = "desk", page = page(prose, path = "/app/README.md")))
        show { state }
        composeRule.onNodeWithText("Title").assertIsDisplayed()
        composeRule.onNodeWithTag(FileTags.LINES).assertDoesNotExist()
        composeRule.onNodeWithTag(FileTags.SOURCE).performClick()
        composeRule.onNodeWithText("# Title", useUnmergedTree = true).assertIsDisplayed()
        composeRule.onNodeWithTag(FileTags.PREVIEW).performClick()
        composeRule.onNodeWithTag(FileTags.PAGE).assertIsDisplayed()
    }

    @Test
    fun proseWithALineNamedOpensAsAPageToo() {
        val prose = FileBody.Prose(
            Markdown(source = "# Title", blocks = listOf(ProseBlock.Heading(level = 1u, text = listOf(words("Title"))))),
        )
        show(FileScreenState(link = link, device = "desk", page = page(prose, line = 1, path = "/app/README.md")))
        composeRule.onNodeWithTag(FileTags.PAGE).assertIsDisplayed()
        composeRule.onNodeWithTag(FileTags.SOURCE).performClick()
        composeRule.onNodeWithTag(FileTags.LINES).assertIsDisplayed()
    }

    @Test
    fun aFileLinkedFromProseOpens() {
        val prose = FileBody.Prose(
            Markdown(
                source = "[wire](WIRE.md#L4)",
                blocks = listOf(ProseBlock.Paragraph(listOf(words("wire", FileLink(path = "/app/docs/WIRE.md", line = 4u))))),
            ),
        )
        show(FileScreenState(link = link, device = "desk", page = page(prose, path = "/app/docs/README.md")))
        composeRule.onNodeWithText("wire").performFirstLinkClick()
        assertEquals(listOf(FileAction.OpenFile(FileLink(path = "/app/docs/WIRE.md", line = 4u))), actions)
    }

    @Test
    fun longProseLaysOutOnlyTheBlocksOnScreen() {
        val blocks = List(2_000) { ProseBlock.Paragraph(listOf(words("Paragraph $it"))) }
        val prose = FileBody.Prose(Markdown(source = "Paragraph", blocks = blocks))
        show(FileScreenState(link = link, device = "desk", page = page(prose, path = "/app/LONG.md")))
        composeRule.onNodeWithText("Paragraph 0").assertIsDisplayed()
        composeRule.onNodeWithText("Paragraph 1000").assertDoesNotExist()
        composeRule.onNodeWithTag(FileTags.PAGE)
            .performScrollToNode(androidx.compose.ui.test.hasText("Paragraph 1999"))
        composeRule.onNodeWithText("Paragraph 1999").assertIsDisplayed()
    }

    @Test
    fun aPictureIsDrawn() {
        val png = ByteArrayOutputStream().also {
            Bitmap.createBitmap(4, 4, Bitmap.Config.ARGB_8888).compress(Bitmap.CompressFormat.PNG, 100, it)
        }.toByteArray()
        show(FileScreenState(link = link, device = "desk", page = page(FileBody.Image("image/png", png), path = "/app/shot.png")))
        composeRule.onNodeWithTag(FileTags.PICTURE).assertIsDisplayed()
    }

    @Test
    fun aFileThatIsNotDrawnSaysSoAndCanStillBeShared() {
        val zip = page(FileBody.Other, path = "/app/a.zip")
        show(FileScreenState(link = link, device = "desk", page = zip))
        composeRule.onNodeWithTag(FileTags.SAID).assertTextContains("20 KB", substring = true)
        menu(FileTags.SHARE)
        assertEquals(listOf(FileAction.Share(zip)), actions)
    }

    @Test
    fun anEmptyFileSaysItIsEmpty() {
        show(FileScreenState(link = link, device = "desk", page = page(FileBody.Text(""), size = 0L)))
        composeRule.onNodeWithTag(FileTags.SAID).assertTextEquals("The file is empty.")
    }

    @Test
    fun aCutFileSaysHowMuchOfItIsHere() {
        show(FileScreenState(link = link, device = "desk", page = page(numbered(3), cut = true, size = 20L * 1024L * 1024L)))
        composeRule.onNodeWithTag(FileTags.NOTE).assertIsDisplayed()
        composeRule.onNodeWithText("20.0 MB", substring = true).assertIsDisplayed()
    }

    @Test
    fun readingAgainKeepsThePageAndItsPlaceAndSaysWhenItFailed() {
        var state by mutableStateOf(FileScreenState(link = link, device = "desk", page = page(numbered(500))))
        show { state }
        composeRule.onNodeWithTag(FileTags.LINES).performScrollToNode(hasTestTag(FileTags.line(400)))
        menu(FileTags.REFRESH)
        assertEquals(listOf(FileAction.Refresh), actions)

        state = state.copy(problem = FilesProblem.Offline)
        composeRule.onNodeWithText("desk is offline.", substring = true).assertIsDisplayed()
        composeRule.onNodeWithTag(FileTags.line(1), useUnmergedTree = true).assertDoesNotExist()

        state = FileScreenState(link = link, device = "desk", page = page(numbered(501)))
        composeRule.onNodeWithTag(FileTags.NOTE).assertDoesNotExist()
        composeRule.onNodeWithTag(FileTags.line(1), useUnmergedTree = true).assertDoesNotExist()
    }

    /** A number pressed picks its line, another stretches to it, and what is picked goes to the message. */
    @Test
    fun linesArePickedByTheirNumbersForTheNextMessage() {
        val read = page(numbered(20))
        show(FileScreenState(link = link, device = "desk", page = read))
        composeRule.onNodeWithTag(FileTags.PICKED).assertDoesNotExist()
        composeRule.onNodeWithTag(FileTags.number(7), useUnmergedTree = true).performClick()
        composeRule.onNodeWithTag(FileTags.PICKED, useUnmergedTree = true).assertTextEquals("Line 7")
        composeRule.onNodeWithTag(FileTags.number(4), useUnmergedTree = true).performClick()
        composeRule.onNodeWithTag(FileTags.PICKED, useUnmergedTree = true).assertTextEquals("Lines 4\u20137")
        composeRule.onNodeWithTag(FileTags.ADD).performClick()
        assertEquals(listOf(FileAction.AddToMessage(read, 4..7)), actions)
        composeRule.onNodeWithTag(FileTags.PICKED).assertDoesNotExist()

        composeRule.onNodeWithTag(FileTags.number(2), useUnmergedTree = true).performClick()
        composeRule.onNodeWithTag(FileTags.UNPICK).performClick()
        composeRule.onNodeWithTag(FileTags.PICKED).assertDoesNotExist()
    }

    /** On a device's own page there is no agent to write to, so what is picked is copied. */
    @Test
    fun withNoAgentLinesPickedAreCopied() {
        show(FileScreenState(link = link, device = "desk", page = page(numbered(3)), pick = FilePick.Copy))
        composeRule.onNodeWithTag(FileTags.number(1), useUnmergedTree = true).performClick()
        composeRule.onNodeWithTag(FileTags.number(2), useUnmergedTree = true).performClick()
        composeRule.onNodeWithTag(FileTags.ADD).performClick()
        assertEquals(listOf(FileAction.Copy("let x = 1;\nlet x = 2;")), actions)
    }

    @Test
    fun aChangedFileOpensInTheReviewAtTheLineReadAndAnUnchangedOneDoesNot() {
        val read = page(numbered(20))
        val marks = FileMarks(
            path = read.path, changed = LinesChanged(added = 2u, removed = 1u),
            lines = listOf(MarkedLines(start = 3u, count = 2u, removed = 0u)),
        )
        var state by mutableStateOf(FileScreenState(link = link, device = "desk", page = read))
        show { state }
        composeRule.onNodeWithTag(FileTags.REVIEW).assertDoesNotExist()
        state = state.copy(marks = marks)
        composeRule.onNodeWithTag(FileTags.REVIEW).performClick()
        composeRule.onNodeWithTag(FileTags.number(9), useUnmergedTree = true).performClick()
        composeRule.onNodeWithTag(FileTags.REVIEW).performClick()
        assertEquals(listOf(FileAction.Review(read, 1), FileAction.Review(read, 9)), actions)
    }

    @Test
    fun aFolderOfThePathOpens() {
        show(FileScreenState(link = link, device = "desk", page = page(numbered(1))))
        composeRule.onNodeWithTag(FilesTags.crumb("src")).performClick()
        assertEquals(listOf(FileAction.OpenFolder("/app/src")), actions)
    }

    @Test
    fun aMarkIsWhatChangedAtALine() {
        val marks = FileMarks(
            path = "/app/a.rs", changed = LinesChanged(added = 2u, removed = 4u),
            lines = listOf(MarkedLines(start = 3u, count = 2u, removed = 1u), MarkedLines(start = 9u, count = 0u, removed = 3u)),
        )
        assertNull(lineMark(marks.lines, 2))
        assertEquals(lineMark(marks.lines, 3), lineMark(marks.lines, 4))
        assertNull(lineMark(marks.lines, 5))
        assertNotNull(lineMark(marks.lines, 9))
        assertNotEquals("lines gone are not lines added", lineMark(marks.lines, 3), lineMark(marks.lines, 9))
    }

    @Test
    fun aPickStretchesFromWhereItIs() {
        assertEquals(7..7, stretched(null, 7))
        assertEquals(7..9, stretched(7..7, 9))
        assertEquals(3..7, stretched(7..7, 3))
        assertNull("the one line picked, pressed again, is let go", stretched(7..7, 7))
    }

    @Test
    fun talkBackHearsALineWithItsNumber() {
        show(FileScreenState(link = link, device = "desk", page = page(numbered(2))))
        composeRule.onNode(
            SemanticsMatcher("says line 2") { node ->
                node.config.getOrNull(SemanticsProperties.ContentDescription) == listOf("Line 2: let x = 2;")
            },
        ).assertTextContains("let x = 2;", substring = true)
        assertTrue(actions.isEmpty())
    }
}
