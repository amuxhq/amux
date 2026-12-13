package sh.amux.features

/**
 * A file's text as the rows its page lays out, one to a line.
 *
 * A line is found by its place in the text and cut out when it is drawn, so a
 * file of megabytes costs two numbers a line. A line longer than [PIECE], as
 * minified code and data are, runs over several rows: one row would have to
 * be laid out whole to be drawn at all, and a line of megabytes would stall
 * the page.
 */
internal class FileLines(private val text: String) {
    /** Where each row starts in the text, and the line it is of, from 1. */
    private val starts: IntArray
    private val numbers: IntArray

    /** The lines the text has, as `str::lines` counts them: a last newline ends a line and starts none. */
    val lineCount: Int

    init {
        // The line breaks are counted first, so a whole file is never boxed.
        var starts = IntArray(text.count { it == '\n' } + 1)
        var numbers = IntArray(starts.size)
        var rows = 0
        var number = 0
        var at = 0
        while (at < text.length) {
            number += 1
            val end = endOfLine(at)
            do {
                if (rows == starts.size) {
                    starts = starts.copyOf(rows * 2)
                    numbers = numbers.copyOf(rows * 2)
                }
                starts[rows] = at
                numbers[rows] = number
                rows += 1
                at = endOfPiece(at, end)
            } while (at < end)
            at = end + 1
        }
        this.starts = starts.copyOf(rows)
        this.numbers = numbers.copyOf(rows)
        lineCount = number
    }

    /** How many rows there are to lay out. */
    val rowCount: Int get() = starts.size

    /** The line [row] is of, from 1. */
    fun line(row: Int): Int = numbers[row]

    /** Whether [row] starts its line, and so is the one numbered. */
    fun startsLine(row: Int): Boolean = row == 0 || numbers[row - 1] != numbers[row]

    /** Whether [row] holds the whole of its line. */
    fun isWhole(row: Int): Boolean =
        startsLine(row) && (row == rowCount - 1 || numbers[row + 1] != numbers[row])

    /** The words of [row]. */
    fun words(row: Int): String {
        val start = starts[row]
        return text.substring(start, endOfPiece(start, endOfLine(start))).removeSuffix("\r")
    }

    /** The row [line] starts on; the last line's for a line past the end. */
    fun rowOf(line: Int): Int {
        if (rowCount == 0) return 0
        val wanted = line.coerceIn(1, lineCount)
        var low = 0
        var high = rowCount - 1
        while (low < high) {
            val middle = (low + high) / 2
            if (numbers[middle] < wanted) low = middle + 1 else high = middle
        }
        return low
    }

    /** The text of [wanted], as the file has it. */
    fun text(wanted: IntRange): String {
        if (rowCount == 0) return ""
        val last = rowOf(wanted.last + 1)
        val end = if (numbers[last] > wanted.last) starts[last] else text.length
        return text.substring(starts[rowOf(wanted.first)], end).trimEnd('\n', '\r')
    }

    private fun endOfLine(from: Int): Int = text.indexOf('\n', from).let { if (it < 0) text.length else it }

    /** Where the piece from [from] ends, no later than [end] and never inside a character. */
    private fun endOfPiece(from: Int, end: Int): Int {
        if (end - from <= PIECE) return end
        val cut = from + PIECE
        return if (text[cut].isLowSurrogate() && text[cut - 1].isHighSurrogate()) cut - 1 else cut
    }

    companion object {
        /** The most characters one row holds: more than a screenful of them. */
        const val PIECE: Int = 2_000
    }
}
