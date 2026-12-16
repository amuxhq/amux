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
import sh.amux.uiformat.InlineRun
import sh.amux.uiformat.Markdown
import sh.amux.design.AmuxDesign
import sh.amux.uiformat.FileLink
import sh.amux.uiformat.ProseBlock
import sh.amux.uiformat.ProseItem
import sh.amux.uiformat.TableAlign
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.width
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.Density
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
        composeRule.onNodeWithText("Check bold, italic, old, and ${unbroken("cargo test")} inline.").assertIsDisplayed()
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
        val paragraph = parsed(md).blocks.single() as sh.amux.uiformat.ProseBlock.Paragraph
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
        composeRule.onNodeWithText(unbroken("src/main.rs:12")).performFirstLinkClick()
        assertEquals(listOf(file), opened)

        opens = false
        composeRule.waitForIdle()
        composeRule.onNodeWithText(unbroken("src/main.rs:12")).assertIsDisplayed()
        val plain = buildInlineAnnotatedString(listOf(run), AmuxDesign.App.colors(Appearance.Light))
        assertTrue(plain.getLinkAnnotations(0, plain.length).isEmpty())
        assertTrue(plain.fileMarks().isEmpty())

        // A file is marked in dots and keeps its words' ink; a web address
        // keeps its solid underline and the accent.
        val marked = buildInlineAnnotatedString(listOf(run), AmuxDesign.App.colors(Appearance.Light), onOpenFile = {})
        assertEquals(listOf(0 until unbroken(run.text).length), marked.fileMarks())
        assertTrue(marked.spanStyles.none { it.item.textDecoration == TextDecoration.Underline })
        assertEquals(plain.spanStyles, marked.spanStyles)
        assertEquals(
            TextLinkStyles(style = SpanStyle()),
            (marked.getLinkAnnotations(0, marked.length).single().item as LinkAnnotation.Clickable).styles,
        )
    }

    @Test
    fun aCodeSpanBreaksOnlyAfterASlashAndWhenLongAtItsSpaces() {
        val j = WORD_JOINER
        // Every two characters joined: no break after the `$`.
        val short = "\${location}:3000"
        assertEquals(short.toList().joinToString(j.toString()), unbroken(short))
        assertEquals(short, asWritten(unbroken(short)))
        // After a `/` it may break, but not inside `//`.
        assertEquals("a${j}/b", unbroken("a/b"))
        assertEquals("x$j:$j/$j/y", unbroken("x://y"))
        // Short, a span's spaces hold; long, it breaks at them.
        assertEquals("a$j $j" + "b", unbroken("a b"))
        val long = "cargo test --workspace --all"
        assertEquals(long, asWritten(unbroken(long)))
        assertTrue(unbroken(long).contains("t${j}e${j}s${j}t -$j-"))
        assertEquals("x", unbroken("x"))
        // A character outside the basic plane stays whole.
        assertEquals("a\u2060\uD83D\uDE00", unbroken("a\uD83D\uDE00"))
    }

    @Test
    fun aHeadingSitsCloserToWhatItHeadsThanToWhatCameBefore() {
        val prose = Prose(AmuxDesign.App.typography.body, Density(1f))
        val heading = ProseBlock.Heading(level = 2u, text = listOf(plainRun("Next")))
        val paragraph = ProseBlock.Paragraph(listOf(plainRun("Words.")))
        assertEquals(12f, prose.gap.value, 0.01f)
        assertEquals(19.2f, spacing(paragraph, heading, prose.gap, prose).value, 0.01f)
        assertEquals(6f, spacing(heading, paragraph, prose.gap, prose).value, 0.01f)
        assertEquals(18f, spacing(paragraph, ProseBlock.Rule, prose.gap, prose).value, 0.01f)
        assertEquals(18f, spacing(ProseBlock.Rule, heading, prose.gap, prose).value, 0.01f)
        assertEquals(12f, spacing(paragraph, paragraph, prose.gap, prose).value, 0.01f)
        // Sizes step down from 1.33 B to the body size at level 4; 5 and 6 share it.
        assertEquals(16f * 1.33f, prose.heading(1).fontSize.value, 0.01f)
        assertEquals(16f * 1.15f, prose.heading(2).fontSize.value, 0.01f)
        assertEquals(16f * 1.05f, prose.heading(3).fontSize.value, 0.01f)
        assertEquals(16f, prose.heading(4).fontSize.value, 0.01f)
        assertEquals(prose.heading(4), prose.heading(6))
    }

    private fun list(tight: Boolean) = Markdown(
        source = "",
        blocks = listOf(
            ProseBlock.List(
                ordered = true,
                start = 9uL,
                depth = 0u,
                tight = tight,
                items = listOf("Nine", "Ten").map { ProseItem(task = null, blocks = listOf(ProseBlock.Paragraph(listOf(plainRun(it))))) },
            ),
        ),
    )

    @Test
    fun aTightListKeepsItsItemsCloseAndALooseOnePartsThem() {
        var tight by mutableStateOf(true)
        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                MarkdownView(markdown = list(tight))
            }
        }
        fun gap(): Float {
            val nine = composeRule.onNodeWithTag(MarkdownViewTags.item(depth = 0, index = 0)).getUnclippedBoundsInRoot()
            val ten = composeRule.onNodeWithTag(MarkdownViewTags.item(depth = 0, index = 1)).getUnclippedBoundsInRoot()
            return (ten.top - nine.bottom).value
        }
        assertEquals(3f, gap(), 0.5f)
        tight = false
        composeRule.waitForIdle()
        assertEquals(12f, gap(), 0.5f)
    }

    @Test
    fun aListsMarkersEndAtOneEdgeOnTheirItemsFirstLine() {
        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                MarkdownView(markdown = list(tight = true))
            }
        }
        val nine = composeRule.onNodeWithTag(MarkdownViewTags.marker(depth = 0, index = 0)).getUnclippedBoundsInRoot()
        val ten = composeRule.onNodeWithTag(MarkdownViewTags.marker(depth = 0, index = 1)).getUnclippedBoundsInRoot()
        val words = composeRule.onNodeWithTag(MarkdownViewTags.item(depth = 0, index = 0)).getUnclippedBoundsInRoot()
        assertEquals(nine.right, ten.right)
        assertEquals(words.top, nine.top)
        // The marker column, then 0.45 B to the words.
        assertEquals(7.2f, (words.left - nine.right).value, 0.5f)
    }

    @Test
    fun aTablesColumnsTakeTheirWidthFromWhatTheyHold() {
        // Everything fits on one line: each column is its words' width.
        assertEquals(listOf(40, 100), tableColumns(intArrayOf(30, 60), intArrayOf(40, 100), room = 200, gap = 10).toList())
        // Not all of it: a narrow column takes all it needs and the wide
        // ones share the rest evenly.
        assertEquals(listOf(40, 100, 100), tableColumns(intArrayOf(20, 30, 30), intArrayOf(40, 400, 300), room = 260, gap = 10).toList())
        // Two wide columns share the room evenly, a long word counting for
        // no more than 0.4 of the room.
        assertEquals(listOf(90, 90), tableColumns(intArrayOf(20, 150), intArrayOf(400, 900), room = 200, gap = 20).toList())
        // A word longer than a good part of the room counts for at most an
        // even share of it (0.4 of the room here), and breaks.
        assertEquals(listOf(80, 110), tableColumns(intArrayOf(20, 300), intArrayOf(80, 900), room = 200, gap = 10).toList())
        // Not even the capped words fit: the table is that wide and scrolls.
        assertEquals(listOf(48, 48, 48), tableColumns(intArrayOf(60, 60, 60), intArrayOf(90, 90, 90), room = 100, gap = 10, narrowest = 48).toList())
    }

    @Test
    fun aCellTooNarrowForItsCodeBreaksItWhereTheTextEngineWould() {
        fun code(text: String) = InlineRun(text = text, strong = false, emphasis = false, strikethrough = false, code = true)
        val table = Markdown(
            source = "",
            blocks = listOf(
                ProseBlock.Table(
                    alignments = listOf(TableAlign.NONE),
                    header = listOf(listOf(plainRun("Address"))),
                    rows = listOf(listOf(listOf(code("localhost:300000000000")))),
                ),
            ),
        )
        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                Box(modifier = Modifier.width(100.dp)) { MarkdownView(markdown = table) }
            }
        }
        composeRule.onNodeWithText("localhost:\u200B300000000000").assertExists()
    }

    @Test
    fun codeLetGoInANarrowCellBreaksAfterADotOrAColonButNotInsideTheirPairs() {
        val z = BREAK_HERE
        val j = WORD_JOINER
        assertEquals("<${j}a>.$z" + "localhost:$z" + "3000", unjoined(unbroken("<a>.localhost:3000")))
        // A `$` and an opening bracket stay with what they open.
        assertEquals("\$$j{${j}location.${z}hostname}:${z}3000", unjoined(unbroken("\${location.hostname}:3000")))
        assertEquals("f($j[${j}x])", unjoined(unbroken("f([x])")))
        // Not inside `::` or `..`, and nothing else breaks.
        assertEquals("a::${z}b..${z}c", unjoined(unbroken("a::b..c")))
        assertEquals("abc", unjoined(unbroken("abc")))
        // A copy takes the breaks out with the joiners.
        assertEquals("<a>.localhost:3000", asWritten(unjoined(unbroken("<a>.localhost:3000"))))
    }
}
