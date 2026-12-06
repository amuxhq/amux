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
import sh.amux.uiview.FileBody
import sh.amux.uiview.FileLink
import sh.amux.uiview.FilePage
import sh.amux.uiview.HighlightedCode
import sh.amux.uiview.InlineRun
import sh.amux.uiview.Markdown
import sh.amux.uiview.ProseBlock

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
        path = path, name = path.substringAfterLast('/'), size = size.toULong(), cut = cut,
        line = line?.toUInt(), lastLine = lastLine?.toUInt(), body = body,
    )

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
        var state by mutableStateOf(FileScreenState(link = link, reading = true))
        show { state }
        composeRule.onNodeWithText("main.rs").assertIsDisplayed()
        composeRule.onNodeWithTag(FileTags.PATH, useUnmergedTree = true).assertTextEquals("src/main.rs")
        composeRule.onNodeWithTag(FileTags.READING).assertIsDisplayed()
        composeRule.onNodeWithTag(FileTags.MORE).assertDoesNotExist()

        state = FileScreenState(link = link, failure = "there is no file at /app/src/main.rs")
        composeRule.onNodeWithTag(FileTags.FAILED).assertTextEquals("there is no file at /app/src/main.rs")
        composeRule.onNodeWithTag(FileTags.TRY_AGAIN).performClick()
        composeRule.onNodeWithTag(FileTags.BACK).performClick()
        assertEquals(listOf(FileAction.ReadAgain, FileAction.Back), actions)
    }

    @Test
    fun codeOpensOnTheNamedLinesWithTheLinesAboveThemInSight() {
        show(FileScreenState(link = link, page = page(numbered(5_000), line = 3_000, lastLine = 3_002)))
        composeRule.onNodeWithTag(FileTags.PATH, useUnmergedTree = true).assertTextEquals("/app/src/main.rs")
        composeRule.onNodeWithTag(FileTags.line(2_997), useUnmergedTree = true).assertIsDisplayed()
        composeRule.onNodeWithTag(FileTags.line(3_002), useUnmergedTree = true).assertIsDisplayed()
        // Only what is on screen is laid out.
        composeRule.onNodeWithTag(FileTags.line(1), useUnmergedTree = true).assertDoesNotExist()
        composeRule.onNodeWithTag(FileTags.line(4_000), useUnmergedTree = true).assertDoesNotExist()
    }

    @Test
    fun aLineNamedPastTheEndOpensOnTheEnd() {
        show(FileScreenState(link = link, page = page(numbered(300), line = 900)))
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
                settled = true,
            )
        }
        show(FileScreenState(link = link, page = page(numbered(1))), highlighting)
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
    fun proseIsAPageUntilItsSourceIsAskedForOrALineOfItWasNamed() {
        val prose = FileBody.Prose(
            Markdown(source = "# Title", blocks = listOf(ProseBlock.Heading(level = 1u, text = listOf(words("Title"))))),
        )
        var state by mutableStateOf(FileScreenState(link = link, page = page(prose, path = "/app/README.md")))
        show { state }
        composeRule.onNodeWithText("Title").assertIsDisplayed()
        composeRule.onNodeWithTag(FileTags.LINES).assertDoesNotExist()
        composeRule.onNodeWithTag(FileTags.TOGGLE).performClick()
        composeRule.onNodeWithText("# Title", useUnmergedTree = true).assertIsDisplayed()
        composeRule.onNodeWithTag(FileTags.TOGGLE).performClick()
        composeRule.onNodeWithTag(FileTags.PAGE).assertIsDisplayed()
    }

    @Test
    fun proseWithALineNamedOpensAsItsSource() {
        val prose = FileBody.Prose(
            Markdown(source = "# Title", blocks = listOf(ProseBlock.Heading(level = 1u, text = listOf(words("Title"))))),
        )
        show(FileScreenState(link = link, page = page(prose, line = 1, path = "/app/README.md")))
        composeRule.onNodeWithTag(FileTags.LINES).assertIsDisplayed()
        composeRule.onNodeWithTag(FileTags.TOGGLE).performClick()
        composeRule.onNodeWithTag(FileTags.PAGE).assertIsDisplayed()
    }

    @Test
    fun aFileLinkedFromProseIsReadFromThatFilesFolder() {
        val prose = FileBody.Prose(
            Markdown(
                source = "[wire](WIRE.md#L4)",
                blocks = listOf(ProseBlock.Paragraph(listOf(words("wire", FileLink(path = "WIRE.md", line = 4u))))),
            ),
        )
        show(FileScreenState(link = link, page = page(prose, path = "/app/docs/README.md")))
        composeRule.onNodeWithText("wire").performFirstLinkClick()
        assertEquals(listOf(FileAction.OpenFile(FileLink(path = "/app/docs/WIRE.md", line = 4u))), actions)
    }

    @Test
    fun longProseLaysOutOnlyTheBlocksOnScreen() {
        val blocks = List(2_000) { ProseBlock.Paragraph(listOf(words("Paragraph $it"))) }
        val prose = FileBody.Prose(Markdown(source = "Paragraph", blocks = blocks))
        show(FileScreenState(link = link, page = page(prose, path = "/app/LONG.md")))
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
        show(FileScreenState(link = link, page = page(FileBody.Image("image/png", png), path = "/app/shot.png")))
        composeRule.onNodeWithTag(FileTags.PICTURE).assertIsDisplayed()
    }

    @Test
    fun aFileThatIsNotDrawnSaysSoAndOffersNothingToShare() {
        show(FileScreenState(link = link, page = page(FileBody.Other, path = "/app/a.zip")))
        composeRule.onNodeWithTag(FileTags.SAID).assertTextEquals("No preview for this file (20 KB).")
        composeRule.onNodeWithTag(FileTags.MORE).performClick()
        composeRule.onNodeWithTag(FileTags.READ_AGAIN).assertIsDisplayed()
        composeRule.onNodeWithTag(FileTags.SHARE).assertDoesNotExist()
    }

    @Test
    fun anEmptyFileSaysItIsEmpty() {
        show(FileScreenState(link = link, page = page(FileBody.Text(""), size = 0L)))
        composeRule.onNodeWithTag(FileTags.SAID).assertTextEquals("The file is empty.")
    }

    @Test
    fun aCutFileSaysOnlyItsStartIsHereAndSharesThat() {
        val cut = page(numbered(3), cut = true, size = 20L * 1024L * 1024L)
        show(FileScreenState(link = link, page = cut))
        composeRule.onNodeWithText("Only the start of this 20.0 MB file is shown.").assertIsDisplayed()
        composeRule.onNodeWithTag(FileTags.MORE).performClick()
        composeRule.onNodeWithText("Share the Start").performClick()
        assertEquals(listOf(FileAction.Share(cut)), actions)
    }

    @Test
    fun readingAgainKeepsThePageAndItsPlaceAndSaysWhenItFailed() {
        var state by mutableStateOf(FileScreenState(link = link, page = page(numbered(500))))
        show { state }
        composeRule.onNodeWithTag(FileTags.LINES).performScrollToNode(hasTestTag(FileTags.line(400)))
        menu(FileTags.READ_AGAIN)
        assertEquals(listOf(FileAction.ReadAgain), actions)

        state = state.copy(reading = true)
        composeRule.onNodeWithText("Reading it again").assertIsDisplayed()
        state = state.copy(reading = false, failure = "gone")
        composeRule.onNodeWithText("Couldn’t read it again: gone").assertIsDisplayed()
        composeRule.onNodeWithTag(FileTags.line(1), useUnmergedTree = true).assertDoesNotExist()

        state = FileScreenState(link = link, page = page(numbered(501)))
        composeRule.onNodeWithTag(FileTags.NOTE).assertDoesNotExist()
        composeRule.onNodeWithTag(FileTags.line(1), useUnmergedTree = true).assertDoesNotExist()
    }

    @Test
    fun talkBackHearsALineWithItsNumber() {
        show(FileScreenState(link = link, page = page(numbered(2))))
        composeRule.onNode(
            SemanticsMatcher("says line 2") { node ->
                node.config.getOrNull(SemanticsProperties.ContentDescription) == listOf("Line 2: let x = 2;")
            },
        ).assertTextContains("let x = 2;", substring = true)
        assertTrue(actions.isEmpty())
    }
}
