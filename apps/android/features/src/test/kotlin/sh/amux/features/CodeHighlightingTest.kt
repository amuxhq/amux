package sh.amux.features

import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.test.junit4.createComposeRule
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import sh.amux.uiformat.CodeRun
import sh.amux.uiformat.HighlightedCode
import sh.amux.uiformat.TokenKind
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class CodeHighlightingTest {
    @get:Rule
    val composeRule = createComposeRule()

    private val block = CodeHighlighting.Request.Block(code = "let x", info = "rust")
    private val coloured = HighlightedCode(
        lines = listOf(listOf(0u, 3u, 1u)),
        hashes = listOf(lineHash("let x")),
    )

    /** A block's answer is kept on the first call and never crosses the bridge twice. */
    @Test
    fun anAnswerIsKeptAndNotAskedTwice() = runBlocking {
        var asked = 0
        val highlighting = CodeHighlighting { _ ->
            asked += 1
            coloured
        }
        val drawn = mutableListOf<HighlightedCode?>()
        highlighting.follow(block) { drawn += it }
        assertEquals(listOf<HighlightedCode?>(coloured), drawn)
        assertEquals(1, asked)
        assertEquals(coloured, highlighting.kept(block))

        highlighting.follow(block) { drawn += it }
        assertEquals("a kept answer does not cross the bridge again", 1, asked)
    }

    /** A whole file's colours are not kept in the shared cache. */
    @Test
    fun aFilesColoursAreNotKept() = runBlocking {
        val file = CodeHighlighting.Request.File(path = "/app/main.rs", text = "let x")
        val highlighting = CodeHighlighting { _ -> coloured }
        val drawn = mutableListOf<HighlightedCode?>()
        highlighting.follow(file) { drawn += it }
        assertEquals(listOf<HighlightedCode?>(coloured), drawn)
        assertNull(highlighting.kept(file))
    }

    @Test
    fun nothingThatCanColourDrawsPlain() = runBlocking {
        val drawn = mutableListOf<HighlightedCode?>()
        CodeHighlighting { null }.follow(block) { drawn += it }
        assertEquals(listOf<HighlightedCode?>(null), drawn)
        assertNull(CodeHighlighting.Plain.kept(block))
        // A failing call draws plain rather than failing the screen.
        CodeHighlighting { error("no bridge") }.follow(block) { drawn += it }
        assertEquals(listOf<HighlightedCode?>(null, null), drawn)
    }

    /** An answer for code that has moved on since never draws the wrong words: such a line is plain. */
    @Test
    fun aLineTheAnswerDoesNotMatchIsDrawnPlain() {
        val runs = coloured.runsFor(listOf("let x", "let y"))
        assertEquals(listOf(CodeRun("let", TokenKind.KEYWORD), CodeRun(" x", TokenKind.PLAIN)), runs[0])
        assertEquals(listOf(CodeRun("let y", TokenKind.PLAIN)), runs[1])
        assertEquals(listOf(emptyList<CodeRun>()), null.runsFor(listOf("")))
    }

    /**
     * A block that moves on, as a streaming message's does on every delta,
     * draws on with its last colours until the new text is answered rather
     * than flashing plain in between.
     */
    @Test
    fun aBlockThatMovesOnKeepsItsColoursUntilTheNewTextIsAnswered() {
        val first = CodeHighlighting.Request.Block(code = "let x", info = "rust")
        val second = CodeHighlighting.Request.Block(code = "let x\nlet", info = "rust")
        val grown = HighlightedCode(
            lines = coloured.lines + listOf(listOf(0u, 3u, 1u)),
            hashes = coloured.hashes + listOf(lineHash("let")),
        )
        val answered = CountDownLatch(1)
        val highlighting = CodeHighlighting { request ->
            if (request == second) {
                answered.await(10, TimeUnit.SECONDS)
                grown
            } else {
                coloured
            }
        }
        var request by mutableStateOf<CodeHighlighting.Request>(first)
        val drawn = mutableListOf<HighlightedCode?>()
        composeRule.setContent {
            CompositionLocalProvider(LocalCodeHighlighting provides highlighting) {
                drawn += rememberHighlighted(request)
            }
        }
        composeRule.waitUntil(5_000) { drawn.lastOrNull() == coloured }

        request = second
        composeRule.waitForIdle()
        assertEquals("the moved block draws its last colours while asked", coloured, drawn.last())

        answered.countDown()
        composeRule.waitUntil(5_000) { drawn.last() == grown }
    }
}
