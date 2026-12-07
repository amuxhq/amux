package sh.amux.features

import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.assertCountEquals
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.hasText
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.runtime.getValue
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.getUnclippedBoundsInRoot
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onAllNodesWithTag
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.test.performFirstLinkClick
import androidx.compose.ui.text.LinkAnnotation
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextLinkStyles
import androidx.compose.ui.text.style.TextDecoration
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import sh.amux.design.AmuxTheme
import sh.amux.design.Appearance
import sh.amux.testsupport.MarkdownFixtures
import sh.amux.testsupport.plainMarkdown
import sh.amux.uiview.InlineRun
import sh.amux.uiview.Markdown
import sh.amux.design.AmuxDesign
import sh.amux.uiview.FileLink
import sh.amux.uiview.InlineRun
import sh.amux.uiview.ProseBlock
import sh.amux.words.OpenableLink

@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [34], qualifiers = "w412dp-h915dp-xxhdpi")
class MarkdownViewTest {
    @get:Rule
    val composeRule = createComposeRule()

    private fun parsed(source: String): Markdown = MarkdownFixtures.parsed(source)

    @Test
    fun rendersHeadingsInlineFormattingAndLists() {
        val md = """
            # Release Plan
            ## Verification Steps
            Check **bold**, *italic*, ~~old~~, and `cargo test` inline.

            - First bullet
              - Nested bullet
            1. Step one
            2. Step two

            ---
        """.trimIndent()

        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                MarkdownView(markdown = parsed(md))
            }
        }

        composeRule.onNodeWithTag(MarkdownViewTags.ROOT).assertIsDisplayed()
        composeRule.onNodeWithText("Release Plan").assertIsDisplayed()
        composeRule.onNodeWithText("Verification Steps").assertIsDisplayed()
        composeRule.onNodeWithText("Check bold, italic, old, and cargo test inline.").assertIsDisplayed()
        composeRule.onNodeWithText("First bullet").assertIsDisplayed()
        composeRule.onNodeWithText("Nested bullet").assertIsDisplayed()
        composeRule.onNodeWithText("Step one").assertIsDisplayed()
        composeRule.onNodeWithText("Step two").assertIsDisplayed()
        composeRule.onNodeWithTag(MarkdownViewTags.RULE).assertIsDisplayed()
    }

    @Test
    fun rendersFencedCodeBlockAndInvokesCopyCallback() {
        val code = "fn main() {\n    println!(\"hello\");\n}"
        val md = "```rust\n$code\n```"
        val copied = mutableListOf<String>()

        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                MarkdownView(
                    markdown = parsed(md),
                    onCopyCode = { copied += it },
                )
            }
        }

        composeRule.onNodeWithTag(MarkdownViewTags.CODE_BLOCK).assertIsDisplayed()
        composeRule.onNodeWithText("rust").assertIsDisplayed()
        composeRule.onNodeWithText(code).assertIsDisplayed()
        composeRule.onNodeWithTag(MarkdownViewTags.CODE_COPY).performClick()
        assertEquals(listOf(code), copied)
    }

    @Test
    fun rendersDiffFenceLines() {
        val md = """
            ```diff
            @@ -1,2 +1,2 @@
            -old line
            +new line
             context line
            ```
        """.trimIndent()

        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                MarkdownView(markdown = parsed(md))
            }
        }

        composeRule.onNodeWithTag(MarkdownViewTags.CODE_BLOCK).assertIsDisplayed()
        composeRule.onNodeWithText("diff").assertIsDisplayed()
        composeRule.onNodeWithText("-old line").assertIsDisplayed()
        composeRule.onNodeWithText("+new line").assertIsDisplayed()
        composeRule.onNodeWithText(" context line").assertIsDisplayed()
    }

    @Test
    fun rendersQuoteAndTable() {
        val md = """
            > Keep surfaces neutral.
            > Spend colour only on attention.

            | Crate | Role |
            | --- | --- |
            | app-bridge | Shared runtime |
            | app-jni | Android JNI |
        """.trimIndent()

        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                MarkdownView(markdown = parsed(md))
            }
        }

        composeRule.onNodeWithTag(MarkdownViewTags.QUOTE).assertIsDisplayed()
        // The quote's two lines are one paragraph broken where the agent
        // broke it.
        composeRule.onNodeWithText("Keep surfaces neutral.\nSpend colour only on attention.").assertIsDisplayed()
        composeRule.onNodeWithTag(MarkdownViewTags.TABLE).assertIsDisplayed()
        composeRule.onNodeWithText("Crate").assertIsDisplayed()
        composeRule.onNodeWithText("Role").assertIsDisplayed()
        composeRule.onNodeWithText("app-bridge").assertIsDisplayed()
        composeRule.onNodeWithText("Shared runtime").assertIsDisplayed()
    }

    @Test
    fun rendersClickableOpenableLinkAndStreamingIndicator() {
        val opened = mutableListOf<OpenableLink>()
        val md = "See [amux docs](https://amux.sh/docs) and [ignored](amux://callback)."

        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                MarkdownView(
                    markdown = parsed(md),
                    workingNote = true,
                    streaming = true,
                    onOpenLink = { opened += it },
                )
            }
        }

        composeRule.onNodeWithText("See amux docs and ignored.").assertIsDisplayed()

        // Verify the built AnnotatedString carries only the openable https link and invokes onOpenLink.
        val paragraph = parsed(md).blocks.single() as sh.amux.uiview.ProseBlock.Paragraph
        val annotated = buildInlineAnnotatedString(
            runs = paragraph.text,
            colors = sh.amux.design.AmuxDesign.App.colors(Appearance.Light),
            onOpenLink = { opened += it },
        )
        val links = annotated.getLinkAnnotations(0, annotated.length)
        assertEquals(1, links.size)
        val clickable = links.single().item as androidx.compose.ui.text.LinkAnnotation.Clickable
        clickable.linkInteractionListener?.onClick(clickable)
        assertTrue(opened.any { it.url == "https://amux.sh/docs" })
    }

    @Test
    fun inlineCodeStandsApartFromTheWordsAroundItInAnAnswerAndInANote() {
        val colors = sh.amux.design.AmuxDesign.App.colors(Appearance.Dark)
        val code = listOf(
            InlineRun(text = "MAX", strong = false, emphasis = false, strikethrough = false, code = true, link = null),
        )
        fun ink(note: Boolean) =
            buildInlineAnnotatedString(runs = code, colors = colors, workingNote = note).spanStyles.single().item.color
        assertEquals(colors.inkMuted, ink(note = false))
        assertEquals(colors.ink, ink(note = true))
    }

    @Test
    fun streamingReplyIsOneStopThatSaysSoAndADoneOneIsNot() {
        var streaming by mutableStateOf(true)
        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                MarkdownView(markdown = parsed("First part.\n\nSecond part."), streaming = streaming)
            }
        }

        // TalkBack stops at the reply as a whole and hears its state there.
        composeRule.onNode(
            hasText("First part.") and hasText("Second part.") and
                SemanticsMatcher.expectValue(SemanticsProperties.StateDescription, "Streaming"),
        ).assertExists()

        streaming = false
        composeRule.waitForIdle()
        composeRule.onNodeWithText("First part.").assertIsDisplayed()
        composeRule.onAllNodes(SemanticsMatcher.keyIsDefined(SemanticsProperties.StateDescription))
            .assertCountEquals(0)
    }

    @Test
    fun streamingReplyWithNothingWrittenYetSaysItsState() {
        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                MarkdownView(markdown = plainMarkdown(""), streaming = true)
            }
        }

        composeRule.onNodeWithContentDescription("Streaming").assertExists()
    }

    @Test
    fun aListsWordsStartAtOneEdgeHoweverWideItsNumbers() {
        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                MarkdownView(markdown = parsed("9. Nine\n10. Ten"))
            }
        }

        composeRule.onNodeWithText("9.").assertIsDisplayed()
        composeRule.onNodeWithText("10.").assertIsDisplayed()
        val nine = composeRule.onNodeWithTag(MarkdownViewTags.item(depth = 0, index = 0)).getUnclippedBoundsInRoot()
        val ten = composeRule.onNodeWithTag(MarkdownViewTags.item(depth = 0, index = 1)).getUnclippedBoundsInRoot()
        assertEquals(nine.left, ten.left)
    }

    @Test
    fun aTaskListMarksWhatIsDoneAndWhatIsOpen() {
        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                MarkdownView(markdown = parsed("- [x] Write the parser\n- [ ] Port the clients"))
            }
        }

        composeRule.onNodeWithText("\u2713").assertIsDisplayed()
        composeRule.onNodeWithText("\u25CB").assertIsDisplayed()
        composeRule.onNodeWithText("Write the parser").assertIsDisplayed()
        composeRule.onNodeWithText("Port the clients").assertIsDisplayed()
    }

    @Test
    fun aFileOpensOnATapWhereFilesOpenAndIsItsWordsWhereTheyDoNot() {
        val file = FileLink(path = "src/main.rs", line = 12u)
        val run = InlineRun(
            text = "src/main.rs:12", strong = false, emphasis = false, strikethrough = false, code = true, file = file,
        )
        val markdown = Markdown(source = "`src/main.rs:12`", blocks = listOf(ProseBlock.Paragraph(listOf(run))))
        val opened = mutableListOf<FileLink>()
        var opens by mutableStateOf(true)
        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                CompositionLocalProvider(LocalOpenFile provides if (opens) ({ opened += it }) else null) {
                    MarkdownView(markdown = markdown)
                }
            }
        }
        composeRule.onNodeWithText("src/main.rs:12").performFirstLinkClick()
        assertEquals(listOf(file), opened)

        opens = false
        composeRule.waitForIdle()
        composeRule.onNodeWithText("src/main.rs:12").assertIsDisplayed()
        val plain = buildInlineAnnotatedString(listOf(run), AmuxDesign.App.colors(Appearance.Light))
        assertTrue(plain.getLinkAnnotations(0, plain.length).isEmpty())
        assertTrue(plain.fileMarks().isEmpty())

        // A file is marked in dots and keeps its words' ink; a web address
        // keeps its solid underline and the accent.
        val marked = buildInlineAnnotatedString(listOf(run), AmuxDesign.App.colors(Appearance.Light), onOpenFile = {})
        assertEquals(listOf(0 until run.text.length), marked.fileMarks())
        assertTrue(marked.spanStyles.none { it.item.textDecoration == TextDecoration.Underline })
        assertEquals(plain.spanStyles, marked.spanStyles)
        assertEquals(
            TextLinkStyles(style = SpanStyle()),
            (marked.getLinkAnnotations(0, marked.length).single().item as LinkAnnotation.Clickable).styles,
        )
    }
}
