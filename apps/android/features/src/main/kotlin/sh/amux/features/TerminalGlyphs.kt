package sh.amux.features

import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.Path
import kotlin.math.ceil
import kotlin.math.floor
import kotlin.math.max
import kotlin.math.roundToInt

/**
 * Box-drawing (U+2500–257F) and block (U+2580–259F) characters, and the
 * separators prompts end a coloured segment with (U+E0B0–E0B7), drawn as
 * shapes that fill their cell rather than as the font's glyphs: a font's
 * stop short of a cell taller than its own line, which breaks every table,
 * border, progress bar and prompt a program draws.
 */
internal object TerminalGlyphs {
    fun draws(char: Char): Boolean = char in '─'..'▟' || char in SEPARATORS

    /**
     * Whether [char] is a patch of colour rather than something read, which
     * must keep the colour it was given to meet the cells beside it.
     */
    fun paints(char: Char): Boolean = char in '▀'..'▟' || char in SEPARATORS

    private const val FIRST_SEPARATOR = '\uE0B0'
    private val SEPARATORS = FIRST_SEPARATOR..'\uE0B7'

    /**
     * Draws [char] over the cell at [x], [y], of [width] by [height], in
     * [paint]'s colour. [paint]'s style and stroke are changed and left so;
     * [path] is the caller's to lend again.
     */
    fun draw(canvas: Canvas, char: Char, x: Float, y: Float, width: Float, height: Float, paint: Paint, path: Path) {
        paint.style = Paint.Style.FILL
        when {
            char in SEPARATORS -> separator(canvas, char, x, y, width, height, paint, path)
            char >= '▀' -> block(canvas, char, x, y, width, height, paint)
            else -> lines(canvas, char, x, y, width, height, paint, path)
        }
    }

    // --- Lines -------------------------------------------------------------

    private const val NONE = 0
    private const val LIGHT = 1
    private const val HEAVY = 2
    private const val DOUBLE = 3

    /**
     * Each of U+2500–257F as its four arms, left, up, right, down, by
     * weight: 0 none, 1 light, 2 heavy, 3 double. The dashes, arcs and
     * diagonals, which are not only arms, are drawn apart; the dashes and
     * arcs keep their arms here for what they join.
     */
    private const val ARMS: String =
        // 2500: ─ ━ │ ┃ ┄ ┅ ┆ ┇ ┈ ┉ ┊ ┋ ┌ ┍ ┎ ┏
        "1010" + "2020" + "0101" + "0202" + "1010" + "2020" + "0101" + "0202" +
            "1010" + "2020" + "0101" + "0202" + "0011" + "0021" + "0012" + "0022" +
            // 2510: ┐ ┑ ┒ ┓ └ ┕ ┖ ┗ ┘ ┙ ┚ ┛ ├ ┝ ┞ ┟
            "1001" + "2001" + "1002" + "2002" + "0110" + "0120" + "0210" + "0220" +
            "1100" + "2100" + "1200" + "2200" + "0111" + "0121" + "0211" + "0112" +
            // 2520: ┠ ┡ ┢ ┣ ┤ ┥ ┦ ┧ ┨ ┩ ┪ ┫ ┬ ┭ ┮ ┯
            "0212" + "0221" + "0122" + "0222" + "1101" + "2101" + "1201" + "1102" +
            "1202" + "2201" + "2102" + "2202" + "1011" + "2011" + "1021" + "2021" +
            // 2530: ┰ ┱ ┲ ┳ ┴ ┵ ┶ ┷ ┸ ┹ ┺ ┻ ┼ ┽ ┾ ┿
            "1012" + "2012" + "1022" + "2022" + "1110" + "2110" + "1120" + "2120" +
            "1210" + "2210" + "1220" + "2220" + "1111" + "2111" + "1121" + "2121" +
            // 2540: ╀ ╁ ╂ ╃ ╄ ╅ ╆ ╇ ╈ ╉ ╊ ╋ ╌ ╍ ╎ ╏
            "1211" + "1112" + "1212" + "2211" + "1221" + "2112" + "1122" + "2221" +
            "2122" + "2212" + "1222" + "2222" + "1010" + "2020" + "0101" + "0202" +
            // 2550: ═ ║ ╒ ╓ ╔ ╕ ╖ ╗ ╘ ╙ ╚ ╛ ╜ ╝ ╞ ╟
            "3030" + "0303" + "0031" + "0013" + "0033" + "3001" + "1003" + "3003" +
            "0130" + "0310" + "0330" + "3100" + "1300" + "3300" + "0131" + "0313" +
            // 2560: ╠ ╡ ╢ ╣ ╤ ╥ ╦ ╧ ╨ ╩ ╪ ╫ ╬ ╭ ╮ ╯
            "0333" + "3101" + "1303" + "3303" + "3031" + "1013" + "3033" + "3130" +
            "1310" + "3330" + "3131" + "1313" + "3333" + "0011" + "1001" + "1100" +
            // 2570: ╰ ╱ ╲ ╳ ╴ ╵ ╶ ╷ ╸ ╹ ╺ ╻ ╼ ╽ ╾ ╿
            "0110" + "0000" + "0000" + "0000" + "1000" + "0100" + "0010" + "0001" +
            "2000" + "0200" + "0020" + "0002" + "1020" + "0102" + "2010" + "0201"

    private fun lines(canvas: Canvas, char: Char, x: Float, y: Float, width: Float, height: Float, paint: Paint, path: Path) {
        val light = max(1f, (width / 8f).roundToInt().toFloat())
        val heavy = light * 2f
        // The middle on whole pixels, so a light line is crisp and the next
        // cell's meets it.
        val midX = x + ((width - light) / 2f).roundToInt() + light / 2f
        val midY = y + ((height - light) / 2f).roundToInt() + light / 2f
        when (char) {
            in '╭'..'╰' -> return arc(canvas, char, x, y, width, height, midX, midY, light, paint, path)
            '╱', '╲', '╳' -> return diagonals(canvas, char, x, y, width, height, light, paint)
            in '┄'..'┋', in '╌'..'╏' ->
                return dashes(canvas, char, x, y, width, height, midX, midY, light, heavy, paint)
        }
        val at = (char - '─') * 4
        val left = ARMS[at] - '0'
        val up = ARMS[at + 1] - '0'
        val right = ARMS[at + 2] - '0'
        val down = ARMS[at + 3] - '0'
        // A double line is two light ones a light line apart.
        val gap = light
        fun thick(weight: Int): Float = if (weight == HEAVY) heavy else light
        // How far an arm reaches past the middle: over the arms across it,
        // so a corner is filled, and to a double one's far line.
        val across = maxOf(if (up == NONE) 0f else half(up, light, heavy, gap), if (down == NONE) 0f else half(down, light, heavy, gap))
        val along = maxOf(if (left == NONE) 0f else half(left, light, heavy, gap), if (right == NONE) 0f else half(right, light, heavy, gap))

        // Out to whole pixels: two arms meeting halfway through one would
        // each half cover it, and show as a seam in the line.
        fun rect(l: Float, t: Float, r: Float, b: Float) = canvas.drawRect(floor(l), floor(t), ceil(r), ceil(b), paint)

        /** A row of the horizontal arm, [offset] from the middle; stopped short where a double upright leaves a gap. */
        fun horizontal(weight: Int, toRight: Boolean) {
            if (weight == NONE) return
            if (weight == DOUBLE) {
                for (side in intArrayOf(-1, 1)) {
                    val line = midY + side * gap
                    // The inner line of a corner or tee stops at the upright's near line.
                    val arm = if (side < 0) up else down
                    val reach = if (arm == DOUBLE) -gap + light / 2f else across
                    if (toRight) {
                        rect(midX - reach.coerceAtMost(across), line - light / 2f, x + width, line + light / 2f)
                    } else {
                        rect(x, line - light / 2f, midX + reach.coerceAtMost(across), line + light / 2f)
                    }
                }
            } else {
                val half = thick(weight) / 2f
                // A single line into a double upright stops at its near line.
                val reach = if (up == DOUBLE && down == DOUBLE && left != right) -gap + light / 2f else across
                if (toRight) rect(midX - reach, midY - half, x + width, midY + half) else rect(x, midY - half, midX + reach, midY + half)
            }
        }

        fun vertical(weight: Int, toBottom: Boolean) {
            if (weight == NONE) return
            if (weight == DOUBLE) {
                for (side in intArrayOf(-1, 1)) {
                    val line = midX + side * gap
                    val arm = if (side < 0) left else right
                    val reach = if (arm == DOUBLE) -gap + light / 2f else along
                    if (toBottom) {
                        rect(line - light / 2f, midY - reach.coerceAtMost(along), line + light / 2f, y + height)
                    } else {
                        rect(line - light / 2f, y, line + light / 2f, midY + reach.coerceAtMost(along))
                    }
                }
            } else {
                val half = thick(weight) / 2f
                val reach = if (left == DOUBLE && right == DOUBLE && up != down) -gap + light / 2f else along
                if (toBottom) rect(midX - half, midY - reach, midX + half, y + height) else rect(midX - half, y, midX + half, midY + reach)
            }
        }
        horizontal(left, toRight = false)
        horizontal(right, toRight = true)
        vertical(up, toBottom = false)
        vertical(down, toBottom = true)
    }

    private fun half(weight: Int, light: Float, heavy: Float, gap: Float): Float = when (weight) {
        LIGHT -> light / 2f
        HEAVY -> heavy / 2f
        else -> gap + light / 2f
    }

    private fun arc(
        canvas: Canvas,
        char: Char,
        x: Float,
        y: Float,
        width: Float,
        height: Float,
        midX: Float,
        midY: Float,
        light: Float,
        paint: Paint,
        path: Path,
    ) {
        val right = char == '╭' || char == '╰'
        val down = char == '╭' || char == '╮'
        val endX = if (right) x + width else x
        val endY = if (down) y + height else y
        val radius = minOf(width, height) / 2f
        path.rewind()
        path.moveTo(midX, endY)
        path.lineTo(midX, midY + if (down) radius else -radius)
        path.quadTo(midX, midY, midX + if (right) radius else -radius, midY)
        path.lineTo(endX, midY)
        paint.style = Paint.Style.STROKE
        paint.strokeWidth = light
        canvas.drawPath(path, paint)
        paint.style = Paint.Style.FILL
    }

    private fun diagonals(canvas: Canvas, char: Char, x: Float, y: Float, width: Float, height: Float, light: Float, paint: Paint) {
        paint.style = Paint.Style.STROKE
        paint.strokeWidth = light
        if (char != '╲') canvas.drawLine(x, y + height, x + width, y, paint)
        if (char != '╱') canvas.drawLine(x, y, x + width, y + height, paint)
        paint.style = Paint.Style.FILL
    }

    private fun dashes(
        canvas: Canvas,
        char: Char,
        x: Float,
        y: Float,
        width: Float,
        height: Float,
        midX: Float,
        midY: Float,
        light: Float,
        heavy: Float,
        paint: Paint,
    ) {
        val index = if (char <= '┋') char - '┄' else char - '╌'
        val count = if (char >= '╌') 2 else if (index < 4) 3 else 4
        val half = (if (index % 2 == 1) heavy else light) / 2f
        val upright = index % 4 >= 2
        val length = if (upright) height else width
        val step = length / count
        val dash = step * 0.6f
        for (n in 0 until count) {
            val from = n * step + (step - dash) / 2f
            if (upright) {
                canvas.drawRect(midX - half, y + from, midX + half, y + from + dash, paint)
            } else {
                canvas.drawRect(x + from, midY - half, x + from + dash, midY + half, paint)
            }
        }
    }

    // --- Separators --------------------------------------------------------

    /** A point or a half round, facing right then left, each filled and then as its outline. */
    private fun separator(canvas: Canvas, char: Char, x: Float, y: Float, width: Float, height: Float, paint: Paint, path: Path) {
        val index = char - FIRST_SEPARATOR
        val right = index % 4 < 2
        val from = if (right) x else x + width
        val to = if (right) x + width else x
        path.rewind()
        path.moveTo(from, y)
        if (index < 4) {
            path.lineTo(to, y + height / 2f)
            path.lineTo(from, y + height)
        } else {
            // A cubic reaches three quarters of the way to its control points.
            val reach = from + (to - from) * 4f / 3f
            path.cubicTo(reach, y, reach, y + height, from, y + height)
        }
        if (index % 2 == 0) {
            path.close()
            canvas.drawPath(path, paint)
        } else {
            paint.style = Paint.Style.STROKE
            paint.strokeWidth = max(1f, (width / 8f).roundToInt().toFloat())
            canvas.drawPath(path, paint)
            paint.style = Paint.Style.FILL
        }
    }

    // --- Blocks ------------------------------------------------------------

    private const val UPPER_LEFT = 1
    private const val UPPER_RIGHT = 2
    private const val LOWER_LEFT = 4
    private const val LOWER_RIGHT = 8

    /** The quarters each of U+2596–259F fills. */
    private val QUARTERS = intArrayOf(
        LOWER_LEFT,
        LOWER_RIGHT,
        UPPER_LEFT,
        UPPER_LEFT or LOWER_LEFT or LOWER_RIGHT,
        UPPER_LEFT or LOWER_RIGHT,
        UPPER_LEFT or UPPER_RIGHT or LOWER_LEFT,
        UPPER_LEFT or UPPER_RIGHT or LOWER_RIGHT,
        UPPER_RIGHT,
        UPPER_RIGHT or LOWER_LEFT,
        UPPER_RIGHT or LOWER_LEFT or LOWER_RIGHT,
    )

    private fun block(canvas: Canvas, char: Char, x: Float, y: Float, width: Float, height: Float, paint: Paint) {
        val right = x + width
        val bottom = y + height
        val midX = x + (width / 2f).roundToInt()
        val midY = y + (height / 2f).roundToInt()
        when (char) {
            '▀' -> canvas.drawRect(x, y, right, midY, paint)
            in '▁'..'█' -> {
                val eighths = char - '▀'
                canvas.drawRect(x, bottom - (height * eighths / 8f).roundToInt(), right, bottom, paint)
            }
            in '▉'..'▏' -> {
                val eighths = 8 - (char - '█')
                canvas.drawRect(x, y, x + (width * eighths / 8f).roundToInt(), bottom, paint)
            }
            '▐' -> canvas.drawRect(midX, y, right, bottom, paint)
            '░', '▒', '▓' -> {
                val alpha = paint.alpha
                paint.alpha = alpha * (char - '▐') / 4
                canvas.drawRect(x, y, right, bottom, paint)
                paint.alpha = alpha
            }
            '▔' -> canvas.drawRect(x, y, right, y + max(1f, (height / 8f).roundToInt().toFloat()), paint)
            '▕' -> canvas.drawRect(right - max(1f, (width / 8f).roundToInt().toFloat()), y, right, bottom, paint)
            else -> {
                val quarters = QUARTERS[char - '▖']
                if (quarters and UPPER_LEFT != 0) canvas.drawRect(x, y, midX, midY, paint)
                if (quarters and UPPER_RIGHT != 0) canvas.drawRect(midX, y, right, midY, paint)
                if (quarters and LOWER_LEFT != 0) canvas.drawRect(x, midY, midX, bottom, paint)
                if (quarters and LOWER_RIGHT != 0) canvas.drawRect(midX, midY, right, bottom, paint)
            }
        }
    }
}
