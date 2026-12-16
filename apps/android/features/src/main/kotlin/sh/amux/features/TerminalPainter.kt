package sh.amux.features

import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.Path
import android.graphics.RectF
import android.icu.lang.UCharacter
import android.icu.lang.UProperty
import kotlin.math.ceil
import kotlin.math.max
import kotlin.math.roundToInt
import sh.amux.appvalues.TerminalCursorShape
import sh.amux.appvalues.TerminalCursorView
import sh.amux.appvalues.TerminalLine
import sh.amux.design.AmuxFonts
import sh.amux.design.MonoTypefaces
import sh.amux.design.TerminalPalette
import sh.amux.uiformat.TerminalInk
import sh.amux.uiformat.TerminalSpan
import sh.amux.uiformat.TerminalUnderlineStyle

/**
 * Draws a terminal's lines onto a canvas, each character in its cell: the
 * cell is the typeface's own advance and line at [fontPx], on whole pixels
 * so neighbouring cells meet without a seam.
 */
internal class TerminalPainter(
    private val faces: MonoTypefaces,
    val fontPx: Float,
    private val palette: TerminalPalette,
    /** What a command that failed is marked in. */
    private val failed: Int,
    /** What any other command is marked in. */
    private val ran: Int,
) {
    private val ink = Paint(Paint.ANTI_ALIAS_FLAG or Paint.SUBPIXEL_TEXT_FLAG).apply {
        textSize = fontPx
        typeface = faces.regular
        fontFeatureSettings = AmuxFonts.MonoFeatures
    }
    private val fill = Paint()
    private val shape = Paint(Paint.ANTI_ALIAS_FLAG)
    private val path = Path()
    private val box = RectF()

    private val advance = ink.measureText("0")
    val cellWidth: Float = max(1f, advance.roundToInt().toFloat())
    val cellHeight: Float
    private val baseline: Float
    private val stroke: Float = max(1f, (fontPx / 14f).roundToInt().toFloat())

    init {
        ink.letterSpacing = (cellWidth - advance) / fontPx
        val metrics = ink.fontMetrics
        val line = metrics.descent - metrics.ascent
        cellHeight = ceil(max(line, fontPx * LINE))
        baseline = ((cellHeight - line) / 2f - metrics.ascent).roundToInt().toFloat()
    }

    /**
     * One line at [x], [y]. [selected] is the columns a selection covers of
     * it; [cursor], the cursor when it is on this line, hollow unless the
     * terminal has the keyboard.
     */
    fun line(
        canvas: Canvas,
        line: TerminalLine,
        x: Float,
        y: Float,
        selected: IntRange?,
        cursor: TerminalCursorView?,
        focused: Boolean,
    ) {
        for (span in line.spans) background(canvas, span, x, y)
        if (selected != null && !selected.isEmpty()) {
            fill.color = palette.selection.alpha(SELECTION_ALPHA)
            canvas.drawRect(x + selected.first * cellWidth, y, x + (selected.last + 1) * cellWidth, y + cellHeight, fill)
        }
        for (span in line.spans) if (!span.invisible) text(canvas, span, x, y, over = null)
        if (cursor != null) cursor(canvas, line, cursor, x, y, focused)
    }

    /** The bar in the margin by the line a command starts on. */
    fun mark(canvas: Canvas, failed: Boolean, marginX: Float, y: Float) {
        shape.style = Paint.Style.FILL
        shape.color = (if (failed) this.failed else ran).alpha(0xFF)
        val width = stroke * 3f
        box.set(marginX - width, y + cellHeight * 0.2f, marginX, y + cellHeight * 0.8f)
        canvas.drawRoundRect(box, width / 2f, width / 2f, shape)
    }

    private fun background(canvas: Canvas, span: TerminalSpan, x: Float, y: Float) {
        val color = palette.behind(span)
        if (color == palette.background) return
        fill.color = color.alpha(0xFF)
        val left = x + span.column.toInt() * cellWidth
        canvas.drawRect(left, y, left + span.cells.toInt() * cellWidth, y + cellHeight, fill)
    }

    /** A run's characters, in its ink as it reads on its cells, or [over] a cursor that covers them. */
    private fun text(canvas: Canvas, span: TerminalSpan, x: Float, y: Float, over: Int?) {
        val given = over?.let { palette.background } ?: palette.given(span)
        val color = over?.let { palette.drawn(given, it) } ?: palette.inkOf(span)
        val on = over ?: palette.behind(span)
        val left = x + span.column.toInt() * cellWidth
        if (span.text.isNotBlank()) {
            ink.typeface = faces.of(bold = span.bold, italic = span.italic)
            ink.color = color.alpha(0xFF)
            characters(canvas, span, left, y, given)
        }
        if (span.underline != TerminalUnderlineStyle.NONE) {
            val under = if (span.underlineColor == TerminalInk.Default) {
                color
            } else {
                palette.drawn(palette.resolve(span.underlineColor, color), on)
            }
            underline(canvas, span.underline, left, y, span.cells.toInt() * cellWidth, under)
        }
        if (span.strikethrough) {
            fill.color = color.alpha(0xFF)
            val middle = y + baseline - fontPx * AmuxFonts.MonoXHeight / 2f
            canvas.drawRect(left, middle - stroke / 2f, left + span.cells.toInt() * cellWidth, middle + stroke / 2f, fill)
        }
    }

    /** [span]'s characters in [ink]; those that are patches of colour in [given], the colour the program asked for. */
    private fun characters(canvas: Canvas, span: TerminalSpan, left: Float, y: Float, given: Int) {
        val text = span.text
        if (standsAlone(text, span.cells.toInt())) {
            val width = ink.measureText(text)
            val room = span.cells.toInt() * cellWidth
            canvas.drawText(text, left + max(0f, (room - width) / 2f), y + baseline, ink)
            return
        }
        var from = 0
        var at = 0
        // Characters written as two, which are in one cell all the same.
        var paired = 0
        fun cellOf(index: Int): Int = index - paired
        // Characters every monospace has are drawn together; the rest, which
        // may come from another font, each at its own cell.
        while (at < text.length) {
            val char = text[at]
            if (char < FIRST_UNSURE) {
                at += 1
                continue
            }
            if (at > from) canvas.drawText(text, from, at, left + cellOf(from) * cellWidth, y + baseline, ink)
            val x = left + cellOf(at) * cellWidth
            val size = if (char.isHighSurrogate() && at + 1 < text.length) 2 else 1
            if (TerminalGlyphs.draws(char)) {
                shape.color = if (TerminalGlyphs.paints(char)) given.alpha(0xFF) else ink.color
                TerminalGlyphs.draw(canvas, char, x, y, cellWidth, cellHeight, shape, path)
            } else {
                canvas.drawText(text, at, at + size, x, y + baseline, ink)
            }
            paired += size - 1
            at += size
            from = at
        }
        if (at > from) canvas.drawText(text, from, at, left + cellOf(from) * cellWidth, y + baseline, ink)
    }

    private fun underline(canvas: Canvas, kind: TerminalUnderlineStyle, left: Float, y: Float, width: Float, color: Int) {
        val top = minOf(y + baseline + stroke * 1.5f, y + cellHeight - stroke * 2f)
        fill.color = color.alpha(0xFF)
        when (kind) {
            TerminalUnderlineStyle.NONE -> Unit
            TerminalUnderlineStyle.SINGLE -> canvas.drawRect(left, top, left + width, top + stroke, fill)
            TerminalUnderlineStyle.DOUBLE -> {
                canvas.drawRect(left, top - stroke, left + width, top, fill)
                canvas.drawRect(left, top + stroke, left + width, top + stroke * 2f, fill)
            }
            TerminalUnderlineStyle.DOTTED, TerminalUnderlineStyle.DASHED -> {
                val dash = if (kind == TerminalUnderlineStyle.DOTTED) stroke else cellWidth / 2f
                var at = left
                while (at < left + width) {
                    canvas.drawRect(at, top, minOf(at + dash, left + width), top + stroke, fill)
                    at += dash * 2f
                }
            }
            TerminalUnderlineStyle.CURLY -> {
                shape.style = Paint.Style.STROKE
                shape.strokeWidth = stroke
                shape.color = color.alpha(0xFF)
                path.rewind()
                path.moveTo(left, top)
                val half = cellWidth / 2f
                var at = left
                var up = true
                while (at < left + width - 0.5f) {
                    path.quadTo(at + half / 2f, top + if (up) -stroke * 2f else stroke * 2f, at + half, top)
                    up = !up
                    at += half
                }
                canvas.drawPath(path, shape)
                shape.style = Paint.Style.FILL
            }
        }
    }

    private fun cursor(canvas: Canvas, line: TerminalLine, cursor: TerminalCursorView, x: Float, y: Float, focused: Boolean) {
        val column = cursor.column.toInt()
        val under = line.spans.firstOrNull { column in it.column.toInt() until (it.column + it.cells).toInt() }
        val wide = under != null && standsAlone(under.text, under.cells.toInt())
        val left = x + column * cellWidth
        val right = left + (if (wide) under.cells.toInt() else 1) * cellWidth
        shape.color = palette.foreground.alpha(0xFF)
        if (!focused) {
            shape.style = Paint.Style.STROKE
            shape.strokeWidth = stroke
            val inset = stroke / 2f
            canvas.drawRect(left + inset, y + inset, right - inset, y + cellHeight - inset, shape)
            shape.style = Paint.Style.FILL
            return
        }
        shape.style = Paint.Style.FILL
        when (cursor.shape) {
            TerminalCursorShape.BAR -> canvas.drawRect(left, y, left + stroke * 2f, y + cellHeight, shape)
            TerminalCursorShape.UNDERLINE ->
                canvas.drawRect(left, y + cellHeight - stroke * 2f, right, y + cellHeight, shape)
            TerminalCursorShape.BLOCK -> {
                canvas.drawRect(left, y, right, y + cellHeight, shape)
                if (under != null && !under.invisible) {
                    canvas.save()
                    canvas.clipRect(left, y, right, y + cellHeight)
                    text(canvas, under, x, y, over = palette.foreground)
                    canvas.restore()
                }
            }
        }
    }

    private fun Int.alpha(alpha: Int): Int = (alpha shl 24) or (this and 0xFFFFFF)

    private companion object {
        /** A line's height over its type size, at the least. */
        const val LINE = 1.32f

        const val SELECTION_ALPHA = 0x4D

        /** Past Latin, a character may be drawn by a fallback font of another width. */
        const val FIRST_UNSURE = 'ɐ'
    }
}

private fun TerminalPalette.resolve(ink: TerminalInk, otherwise: Int): Int = when (ink) {
    TerminalInk.Default -> otherwise
    is TerminalInk.Palette -> indexed(ink.index.toInt())
    is TerminalInk.Rgb -> TerminalPalette.rgb(ink.r.toInt(), ink.g.toInt(), ink.b.toInt())
}

/** What a run's characters stand on. */
internal fun TerminalPalette.behind(span: TerminalSpan): Int =
    if (span.inverse) resolve(span.fg, foreground) else resolve(span.bg, background)

/** The colour the program asked for a run's characters in. */
private fun TerminalPalette.given(span: TerminalSpan): Int {
    val asked = if (span.inverse) resolve(span.bg, background) else resolve(span.fg, foreground)
    return if (span.faint) faint(asked, behind(span)) else asked
}

/** A run's characters as they are read: bold a step out of the text around it, and none below the floor. */
internal fun TerminalPalette.inkOf(span: TerminalSpan): Int {
    val ink = span.fg
    val on = behind(span)
    val asked = when {
        span.inverse -> resolve(span.bg, background)
        // Bold names the bright form of the eight named colours.
        span.bold && ink is TerminalInk.Palette && ink.index < 8u -> indexed(ink.index.toInt() + 8)
        span.bold -> resolve(ink, indexed(15))
        else -> resolve(ink, foreground)
    }
    return drawn(if (span.faint) faint(asked, on) else asked, on)
}

/**
 * Whether a run's [text] is one character over all of its [cells], rather
 * than a character in each. The runtime gives every wide or composed
 * character a run of its own, so only two in two cells are in doubt: two
 * narrow ones, or a wide one written as two, such as a flag.
 */
internal fun standsAlone(text: String, cells: Int): Boolean {
    val characters = text.codePointCount(0, text.length)
    if (characters != cells) return true
    if (cells != 2) return false
    val first = text.codePointAt(0)
    if (first < FIRST_COMPOSED) return false
    val second = text.codePointAt(Character.charCount(first))
    val width = UCharacter.getIntPropertyValue(first, UProperty.EAST_ASIAN_WIDTH)
    return width == UCharacter.EastAsianWidth.WIDE ||
        width == UCharacter.EastAsianWidth.FULLWIDTH ||
        UCharacter.hasBinaryProperty(first, UProperty.REGIONAL_INDICATOR) ||
        // A picture asked for with a variation selector.
        Character.getType(second) == Character.NON_SPACING_MARK.toInt()
}

/** No character under this is two cells wide, whatever follows it. */
private const val FIRST_COMPOSED = 0xA9
