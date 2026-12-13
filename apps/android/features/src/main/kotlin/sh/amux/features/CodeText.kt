package sh.amux.features

import android.graphics.Paint
import android.graphics.Typeface
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.calculateCentroid
import androidx.compose.foundation.gestures.calculateZoom
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.IconButton
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.geometry.isSpecified
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.nativeCanvas
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalFontFamilyResolver
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.PlatformTextStyle
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.LineHeightStyle
import androidx.compose.ui.text.style.TextIndent
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.TextUnit
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.em
import androidx.compose.ui.unit.sp
import kotlin.math.round
import sh.amux.design.AmuxChrome
import sh.amux.design.AmuxIcon
import sh.amux.design.AmuxShapes
import sh.amux.design.AmuxTheme
import sh.amux.design.Icon
import sh.amux.design.Space
import sh.amux.design.ThumbTarget

/**
 * The size code is drawn at: one for files, the review and terminals, set by
 * pinching any of them. [keep] is told once a pinch ends.
 */
@Stable
class CodeSize(initial: Float = DEFAULT, private val keep: (Float) -> Unit = {}) {
    /** In sp, so the system's text size still applies on top. */
    var sp: Float by mutableFloatStateOf(rounded(initial))
        private set

    /** [sp] as the last pinch left it, for what is too costly to follow every step of one. */
    var settled: Float by mutableFloatStateOf(sp)
        private set

    /** Draws at [size], to the nearest step within bounds. */
    fun set(size: Float) {
        sp = rounded(size)
    }

    /** Ends a pinch: the size stays for the next visit. */
    fun settle() {
        settled = sp
        keep(sp)
    }

    companion object {
        const val DEFAULT: Float = 13f
        const val SMALLEST: Float = 8f
        const val LARGEST: Float = 24f

        // Every size is a fresh layout of what is on screen, so a pinch moves in steps.
        private const val STEP = 0.5f

        private fun rounded(size: Float): Float =
            if (size.isNaN()) DEFAULT else (round(size / STEP) * STEP).coerceIn(SMALLEST, LARGEST)
    }
}

/** The size code is drawn at; the app provides the one it keeps. */
val LocalCodeSize = staticCompositionLocalOf { CodeSize() }

/** How tall a row of code is, in its text's size. */
private const val CODE_LINE_HEIGHT = 1.55f

/** Columns a wrapped line's later rows sit in from its own indentation. */
private const val HANG = 2

/** The deepest a wrapped line's later rows start, so deeply nested code keeps room to be read in. */
private const val DEEPEST_HANG = 20

/**
 * How code is set at the size in use: its text, the column its line numbers
 * stand in, and the paints that draw them.
 *
 * A row of code is one text with its number, bars and tints drawn behind it,
 * so a screenful of code is a screenful of nodes rather than four times that.
 */
@Immutable
internal class CodeStyles(
    private val text: TextStyle,
    private val column: (Int) -> TextUnit,
    private val typeface: Typeface,
    private val numberPx: Float,
    textPx: Float,
    lineHeightPx: Float,
    private val numberRight: Float,
    /** Where a line's words start. */
    val start: Dp,
) {
    private val hanging = HashMap<Int, TextStyle>()

    // The number shares its line's baseline, though its text is smaller.
    private val baseline: Float = paint(textPx, Color.Black).fontMetrics.let { lineHeightPx / 2 - (it.ascent + it.descent) / 2 }
    private val numbers = HashMap<Color, Paint>()

    private fun paint(size: Float, color: Color) = Paint(Paint.ANTI_ALIAS_FLAG).also {
        it.typeface = typeface
        it.textSize = size
        it.color = color.toArgb()
    }

    /** The text of a line set in [lead] columns: what wraps hangs a little inside that. */
    fun text(lead: Int): TextStyle = hanging.getOrPut(lead) {
        text.copy(textIndent = TextIndent(restLine = column((lead + HANG).coerceAtMost(DEEPEST_HANG))))
    }

    /** Draws a line's number against its first row. */
    fun DrawScope.number(number: String, color: Color, top: Float = 0f) {
        val paint = numbers.getOrPut(color) { paint(numberPx, color) }
        val rtl = layoutDirection == LayoutDirection.Rtl
        paint.textAlign = if (rtl) Paint.Align.LEFT else Paint.Align.RIGHT
        drawContext.canvas.nativeCanvas.drawText(number, if (rtl) size.width - numberRight else numberRight, top + baseline, paint)
    }
}

/** How code is set at the size in use, with room for line numbers of [digits]. */
@Composable
internal fun rememberCodeStyles(digits: Int): CodeStyles {
    val sp = LocalCodeSize.current.sp
    val mono = AmuxTheme.typography.mono
    val ink = AmuxTheme.colors.ink
    val density = LocalDensity.current
    val resolver = LocalFontFamilyResolver.current
    return remember(sp, digits, mono, ink, density, resolver) {
        val typeface = resolver.resolve(fontFamily = mono.fontFamily, fontWeight = mono.fontWeight ?: FontWeight.Normal)
            .value as? Typeface ?: Typeface.MONOSPACE
        with(density) {
            val textPx = sp.sp.toPx()
            // Numbers are set smaller than the code, so they stay out of its way.
            val numberPx = textPx * 0.82f
            val lineHeightPx = textPx * CODE_LINE_HEIGHT
            fun width(size: Float) = Paint().also { it.typeface = typeface; it.textSize = size }.measureText("0000000000") / 10
            val columnPx = width(textPx)
            val numbersPx = Space.s.toPx() + width(numberPx) * digits.coerceAtLeast(2)
            CodeStyles(
                text = mono.copy(
                    color = ink,
                    fontSize = sp.sp,
                    lineHeight = CODE_LINE_HEIGHT.em,
                    lineHeightStyle = LineHeightStyle(LineHeightStyle.Alignment.Center, LineHeightStyle.Trim.None),
                    platformStyle = PlatformTextStyle(includeFontPadding = false),
                ),
                column = { columns -> (columns * columnPx).toSp() },
                typeface = typeface,
                numberPx = numberPx,
                textPx = textPx,
                lineHeightPx = lineHeightPx,
                numberRight = numbersPx,
                start = numbersPx.toDp() + Space.m,
            )
        }
    }
}

/** The columns a line of code is set in: its leading blanks, a tab counting four. */
internal fun leadOf(line: CharSequence): Int {
    var columns = 0
    for (c in line) {
        when (c) {
            ' ' -> columns += 1
            '\t' -> columns += TAB.length
            else -> return columns
        }
    }
    return columns
}

/** What a tab is drawn as: the platform draws one barely wider than a letter. */
internal const val TAB: String = "    "

/** The bar down a line's edge, [width] wide from [x]. */
internal fun DrawScope.edgeBar(color: Color, width: Float, x: Float = 0f) {
    val left = if (layoutDirection == LayoutDirection.Rtl) size.width - x - width else x
    drawRect(color, topLeft = Offset(left, 0f), size = Size(width, size.height))
}

/**
 * Two fingers over a list of code size its text. The line between them stays
 * between them, whatever the lines above it come to at the new size.
 */
@Composable
internal fun Modifier.codePinch(listState: LazyListState): Modifier {
    val size = LocalCodeSize.current
    return pointerInput(size, listState) {
        awaitEachGesture {
            awaitFirstDown(requireUnconsumed = false, pass = PointerEventPass.Initial)
            var pinched = size.sp
            var began = false
            while (true) {
                // Seen before the list, which would scroll under two fingers.
                val event = awaitPointerEvent(PointerEventPass.Initial)
                if (event.changes.none { it.pressed }) break
                if (event.changes.count { it.pressed } < 2) {
                    if (began) event.changes.forEach { it.consume() }
                    continue
                }
                if (!began) {
                    began = true
                    pinched = size.sp
                }
                pinched = (pinched * event.calculateZoom()).coerceIn(CodeSize.SMALLEST, CodeSize.LARGEST)
                val centroid = event.calculateCentroid()
                event.changes.forEach { it.consume() }
                val was = size.sp
                size.set(pinched)
                if (size.sp != was && centroid.isSpecified) listState.holdRowAt(centroid.y, size.sp / was)
            }
            if (began) size.settle()
        }
    }
}

/**
 * Keeps the row at [y] there as the text drawn is grown by [growth]. Where in
 * a tall row the finger was is kept too, by how much of the row is above it.
 */
private fun LazyListState.holdRowAt(y: Float, growth: Float) {
    // A head pinned at the top is drawn over the row being read, which comes after it.
    val held = layoutInfo.visibleItemsInfo.lastOrNull { y >= it.offset && y < it.offset + it.size } ?: return
    requestScrollToItem(held.index, ((y - held.offset) * growth - y).toInt())
}

/** What is picked and the one thing to do with it, on a bar floating over the code. */
@Composable
internal fun CodePickBar(
    words: String,
    action: String,
    onAct: () -> Unit,
    actTag: String,
    wordsTag: String,
    modifier: Modifier = Modifier,
    enabled: Boolean = true,
    /** Null for what is not picked here, and so is not let go of here. */
    onClear: (() -> Unit)? = null,
    clearLabel: String? = null,
    clearTag: String = "",
) {
    val colors = AmuxTheme.colors
    // Side by side at this size, one of the two would be cut short.
    val stacked = LocalDensity.current.fontScale >= LARGE_TEXT_SCALE
    val about: @Composable (Modifier) -> Unit = { place ->
        Row(modifier = place, verticalAlignment = Alignment.CenterVertically) {
            if (onClear != null) {
                IconButton(onClick = onClear, modifier = Modifier.testTag(clearTag)) {
                    Icon(icon = AmuxIcon.X, contentDescription = clearLabel, tint = colors.inkMuted)
                }
            }
            Text(
                text = words,
                style = AmuxTheme.typography.body,
                color = colors.inkMuted,
                maxLines = 2,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier
                    .weight(1f)
                    .padding(start = if (onClear == null) Space.m else 0.dp, end = Space.s)
                    .testTag(wordsTag),
            )
        }
    }
    val act: @Composable (Modifier) -> Unit = { place ->
        Box(
            contentAlignment = Alignment.Center,
            modifier = place
                .heightIn(min = ThumbTarget.MinSize)
                .clip(AmuxShapes.Pill)
                .background(if (enabled) colors.ink else colors.sunken)
                .clickable(enabled = enabled, role = Role.Button, onClick = onAct)
                .padding(horizontal = Space.l)
                .testTag(actTag),
        ) {
            Text(
                text = action,
                style = AmuxTheme.typography.bodyEmphasis,
                color = if (enabled) colors.ground else colors.inkFaint,
                maxLines = 1,
                softWrap = false,
            )
        }
    }
    val shape = if (stacked) RoundedCornerShape(ThumbTarget.MinSize / 2 + Space.xs) else AmuxShapes.Pill
    AmuxChrome(shape = shape, modifier = modifier.fillMaxWidth()) {
        if (stacked) {
            Column(modifier = Modifier.padding(Space.xs)) {
                about(Modifier.fillMaxWidth().heightIn(min = ThumbTarget.MinSize))
                act(Modifier.fillMaxWidth())
            }
        } else {
            Row(modifier = Modifier.padding(Space.xs), verticalAlignment = Alignment.CenterVertically) {
                about(Modifier.weight(1f))
                act(Modifier)
            }
        }
    }
}
