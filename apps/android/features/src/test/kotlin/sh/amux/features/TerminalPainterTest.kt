package sh.amux.features

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import sh.amux.design.Appearance
import sh.amux.design.TerminalPalette
import sh.amux.uiformat.TerminalInk
import sh.amux.uiformat.TerminalSpan
import sh.amux.uiformat.TerminalUnderlineStyle

/** The colours a run is drawn in, the same as the Apple apps' `TerminalTheme`. */
class TerminalPainterTest {
    private fun span(
        fg: TerminalInk = TerminalInk.Default,
        bg: TerminalInk = TerminalInk.Default,
        bold: Boolean = false,
        faint: Boolean = false,
        inverse: Boolean = false,
    ) = TerminalSpan(
        text = "x", cells = 1u, column = 0u, fg = fg, bg = bg, bold = bold, italic = false, faint = faint,
        inverse = inverse, invisible = false, strikethrough = false, underline = TerminalUnderlineStyle.NONE,
        underlineColor = TerminalInk.Default,
    )

    private fun named(index: Int) = TerminalInk.Palette(index.toUByte())

    @Test
    fun boldTakesTheBrightFormOfTheNamedColours() {
        val dark = TerminalPalette.of(Appearance.Dark)
        assertEquals(dark.indexed(9), dark.inkOf(span(fg = named(1), bold = true)))
        assertEquals(dark.indexed(15), dark.inkOf(span(bold = true)))
        assertEquals(dark.indexed(40), dark.inkOf(span(fg = named(40), bold = true)))
        // As a ground it keeps its colour, to match the runs beside it.
        assertEquals(dark.indexed(1), dark.behind(span(fg = named(1), bold = true, inverse = true)))
    }

    @Test
    fun faintTextStillReads() {
        for (appearance in Appearance.entries) {
            val palette = TerminalPalette.of(appearance)
            for (index in 0..255) {
                val ratio = TerminalPalette.contrast(palette.inkOf(span(fg = named(index), faint = true)), palette.background)
                assertTrue("$appearance faint $index at $ratio", ratio >= TerminalPalette.FLOOR)
            }
        }
    }
}
