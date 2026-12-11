package sh.amux.design

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class TerminalPaletteTest {
    /** Black and bright black, the two greys the theme keeps close to the ground on purpose. */
    private val faint = mapOf(Appearance.Dark to setOf(0, 8), Appearance.Light to setOf(8))

    @Test
    fun everyAnsiInkReadsAtFourAndAHalfOnTheGround() {
        for (appearance in Appearance.entries) {
            val palette = TerminalPalette.of(appearance)
            for (index in 0..15) {
                if (index in faint.getValue(appearance)) continue
                val ratio = TerminalPalette.contrast(palette.indexed(index), palette.background)
                assertTrue("$appearance ANSI $index must be >= 4.5:1, was ${"%.2f".format(ratio)}:1", ratio >= 4.5)
            }
            assertTrue(TerminalPalette.contrast(palette.foreground, palette.background) >= 7.0)
        }
    }

    @Test
    fun everyInkDrawnOnTheGroundReadsAtTheFloor() {
        for (appearance in Appearance.entries) {
            val palette = TerminalPalette.of(appearance)
            for (index in 0..255) {
                val drawn = palette.drawn(palette.indexed(index), palette.background)
                val ratio = TerminalPalette.contrast(drawn, palette.background)
                assertTrue("$appearance palette $index drawn at ${"%.2f".format(ratio)}:1", ratio >= TerminalPalette.FLOOR)
            }
        }
    }

    @Test
    fun theFloorLiftsAHardCodedColourAndLeavesAReadableOneAlone() {
        val light = TerminalPalette.of(Appearance.Light)
        val paleYellow = 0xFFFF66
        assertTrue(TerminalPalette.contrast(paleYellow, light.background) < TerminalPalette.FLOOR)
        val lifted = light.drawn(paleYellow, light.background)
        assertNotEquals(paleYellow, lifted)
        val ratio = TerminalPalette.contrast(lifted, light.background)
        assertTrue("lifted to ${"%.2f".format(ratio)}:1", ratio >= TerminalPalette.FLOOR && ratio < 3.3)

        val dark = TerminalPalette.of(Appearance.Dark)
        val navy = 0x101040
        val raised = dark.drawn(navy, dark.background)
        assertTrue(TerminalPalette.contrast(raised, dark.background) >= TerminalPalette.FLOOR)

        val readable = dark.indexed(2)
        assertEquals(readable, dark.drawn(readable, dark.background))
        // Against a bar a program painted, the floor is the bar's, not the ground's.
        val onWhite = dark.drawn(0xEEEEEE, 0xFFFFFF)
        assertTrue(TerminalPalette.contrast(onWhite, 0xFFFFFF) >= TerminalPalette.FLOOR)
    }

    @Test
    fun paletteTakesTheCodesHuesAndXtermsCubeAndGreys() {
        val dark = TerminalPalette.of(Appearance.Dark)
        val app = AmuxDesign.App
        assertEquals(app.ground.dark, dark.background)
        assertEquals(app.ink.dark, dark.indexed(15))
        assertEquals(app.removed.dark, dark.indexed(1))
        assertEquals(app.syntax.string.dark, dark.indexed(2))
        assertEquals(app.syntax.type.dark, dark.indexed(3))
        assertEquals(app.syntax.function.dark, dark.indexed(4))
        assertEquals(app.syntax.keyword.dark, dark.indexed(5))
        assertEquals(0x000000, dark.indexed(16))
        assertEquals(0xFF0000, dark.indexed(196))
        assertEquals(0xFFFFFF, dark.indexed(231))
        assertEquals(0x080808, dark.indexed(232))
        assertEquals(0xEEEEEE, dark.indexed(255))
    }
}
