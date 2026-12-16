package sh.amux.features

import org.junit.Assert.assertEquals
import org.junit.Test
import sh.amux.uiformat.LineKind
import sh.amux.appcore.ReviewCodeLine

class CodeTextTest {
    private fun line(text: String) = ReviewCodeLine(
        path = "a.rs", kind = LineKind.CONTEXT, text = text, runs = emptyList(), commented = false, extra = false,
    )

    @Test
    fun aPinchMovesInStepsWithinBoundsAndKeepsWhereItEnds() {
        val kept = mutableListOf<Float>()
        val size = CodeSize(keep = { kept += it })
        assertEquals(13f, size.sp)
        size.set(14.2f)
        assertEquals(14f, size.sp)
        assertEquals("what is costly waits for the pinch to end", 13f, size.settled)
        size.settle()
        assertEquals(14f, size.settled)
        assertEquals(listOf(14f), kept)

        size.set(2f)
        assertEquals(8f, size.sp)
        size.set(90f)
        assertEquals(24f, size.sp)
        size.set(Float.NaN)
        assertEquals(13f, size.sp)
        assertEquals("a size from before the bounds moved is brought within them", 24f, CodeSize(initial = 40f).sp)
    }

    @Test
    fun theIndentationLinesShareIsWhatTheLeastIndentedOfThemHas() {
        assertEquals(4, dedentOf(listOf(line("    fn open() {"), line(""), line("  "), line("        Ok(())"), line("    }"))))
        assertEquals("a tab counts as it is drawn", 4, dedentOf(listOf(line("\tfn open() {"), line("\t\treturn"))))
        assertEquals(0, dedentOf(listOf(line("}"), line("    x"))))
        assertEquals(0, dedentOf(listOf(line(""))))
    }
}
