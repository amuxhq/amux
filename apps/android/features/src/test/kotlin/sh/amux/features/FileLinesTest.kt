package sh.amux.features

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class FileLinesTest {
    private fun words(text: String): List<String> = FileLines(text).let { lines ->
        List(lines.rowCount, lines::words)
    }

    @Test
    fun linesAreCountedAsTheSharedViewCountsThem() {
        assertEquals(emptyList<String>(), words(""))
        assertEquals(listOf(""), words("\n"))
        assertEquals(listOf("a", "b"), words("a\nb"))
        assertEquals(listOf("a", "b"), words("a\r\nb\n"))
        assertEquals(listOf("a", "", "b", ""), words("a\n\nb\n\n"))
    }

    @Test
    fun aLineTooLongForOneRowRunsOverSeveralUnderOneNumber() {
        val long = "x".repeat(FileLines.PIECE * 2 + 5)
        val lines = FileLines("a\n$long\nb\n")
        assertEquals(3, lines.lineCount)
        assertEquals(listOf(1, 2, 2, 2, 3), List(lines.rowCount, lines::line))
        assertEquals(listOf(true, true, false, false, true), List(lines.rowCount, lines::startsLine))
        assertEquals(listOf(true, false, false, false, true), List(lines.rowCount, lines::isWhole))
        assertEquals(long, (1..3).joinToString("") { lines.words(it) })
        assertEquals(4, lines.rowOf(3))
    }

    @Test
    fun aCharacterIsNeverSplitBetweenRows() {
        val smiles = "x" + "\uD83D\uDE00".repeat(FileLines.PIECE)
        val lines = FileLines(smiles)
        val rows = List(lines.rowCount, lines::words)
        assertEquals(smiles, rows.joinToString(""))
        assertFalse(rows.any { it.first().isLowSurrogate() || it.last().isHighSurrogate() })
    }

    @Test
    fun aLinePastTheEndIsTheLastOne() {
        val lines = FileLines(List(100) { "line" }.joinToString("\n"))
        assertEquals(0, lines.rowOf(1))
        assertEquals(49, lines.rowOf(50))
        assertEquals(99, lines.rowOf(900))
        assertEquals(0, FileLines("").rowOf(5))
    }

    @Test
    fun aFileOfMegabytesOnOneLineIsRowsTheScreenCanLayOut() {
        val lines = FileLines("y".repeat(8 * 1024 * 1024))
        assertEquals(1, lines.lineCount)
        assertTrue(List(lines.rowCount) { lines.words(it).length }.all { it in 1..FileLines.PIECE })
    }
}
