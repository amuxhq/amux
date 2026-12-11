package sh.amux.features

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test
import sh.amux.appvalues.TerminalPoint
import sh.amux.appvalues.TerminalSelection

class TerminalGridTest {
    private fun at(row: Int, column: Int) = TerminalPoint(row = row.toULong(), column = column.toUInt())

    @Test
    fun aSelectionCoversItsFirstLineFromWhereItStartsAndItsLastToWhereItEnds() {
        val held = TerminalSelection(start = at(10, 4), end = at(12, 7))
        assertNull(within(held, row = 9, columns = 40))
        assertEquals(4..39, within(held, row = 10, columns = 40))
        assertEquals(0..39, within(held, row = 11, columns = 40))
        assertEquals(0..7, within(held, row = 12, columns = 40))
        assertNull(within(held, row = 13, columns = 40))
        assertEquals(4..7, within(TerminalSelection(at(10, 4), at(10, 7)), row = 10, columns = 40))
    }

    @Test
    fun draggingPastTheOtherEndTurnsTheSelectionRound() {
        assertEquals(TerminalSelection(at(3, 2), at(5, 0)), between(at(5, 0), at(3, 2)))
        assertEquals(TerminalSelection(at(3, 2), at(3, 9)), between(at(3, 2), at(3, 9)))
    }

    @Test
    fun draggingFromAHeldWordNeverLeavesTheWord() {
        val word = TerminalSelection(at(5, 10), at(5, 14))
        assertEquals(TerminalSelection(at(5, 10), at(6, 1)), over(word, at(6, 1)))
        assertEquals(TerminalSelection(at(4, 30), at(5, 14)), over(word, at(4, 30)))
        assertEquals(word, over(word, at(5, 12)))
    }
}
