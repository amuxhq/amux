package sh.amux.features

import androidx.compose.material3.Text
import androidx.compose.foundation.text.InlineTextContent
import androidx.compose.runtime.Composable
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.PointMode
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import sh.amux.design.AmuxTheme
import sh.amux.uiformat.FileLink

// The files an agent's words name, marked with a dotted underline and opened
// with a tap. A web address keeps its solid one.

/**
 * Opens a file named in the words being drawn. Null where files do not open,
 * and a file's name is drawn as the words around it are.
 */
val LocalOpenFile = compositionLocalOf<((FileLink) -> Unit)?> { null }

/** The annotation over a file's name, which [FileMarkedText] underlines. */
private const val FILE_MARK = "file"

/** Marks the words from [start] to [end] as a file's name. */
internal fun AnnotatedString.Builder.markFile(start: Int, end: Int) {
    addStringAnnotation(tag = FILE_MARK, annotation = "", start = start, end = end)
}

/** The ranges of this text marked as files' names. */
internal fun AnnotatedString.fileMarks(): List<IntRange> =
    getStringAnnotations(FILE_MARK, 0, length).map { it.start until it.end }

/**
 * [Text] with the files named in it underlined in dots. Compose's own text
 * decoration has only a solid line, so the dots are drawn from the laid-out
 * text, under each line a name runs over.
 */
@Composable
internal fun FileMarkedText(
    text: AnnotatedString,
    style: TextStyle,
    color: Color,
    modifier: Modifier = Modifier,
    textAlign: TextAlign? = null,
    overflow: TextOverflow = TextOverflow.Clip,
    maxLines: Int = Int.MAX_VALUE,
    inlineContent: Map<String, InlineTextContent> = emptyMap(),
) {
    val marks = remember(text) { text.fileMarks() }
    var laidOut by remember { mutableStateOf<TextLayoutResult?>(null) }
    val dots = AmuxTheme.colors.inkMuted
    Text(
        text = text,
        style = style,
        color = color,
        textAlign = textAlign,
        overflow = overflow,
        maxLines = maxLines,
        inlineContent = inlineContent,
        onTextLayout = { if (marks.isNotEmpty()) laidOut = it },
        modifier = if (marks.isEmpty()) {
            modifier
        } else {
            modifier.drawBehind {
                val layout = laidOut ?: return@drawBehind
                val step = DotStep.toPx()
                val points = marks.flatMap { dotsUnder(layout, it, step = step, drop = DotDrop.toPx()) }
                drawPoints(points, PointMode.Points, dots, strokeWidth = DotSize.toPx(), cap = StrokeCap.Round)
            }
        },
    )
}

private val DotSize = 1.5.dp
private val DotStep = 3.5.dp

/** How far under the letters' baseline the dots run. */
private val DotDrop = 3.dp

private fun dotsUnder(layout: TextLayoutResult, mark: IntRange, step: Float, drop: Float): List<Offset> {
    // A recomposed text draws once with the layout of the words before it.
    val end = minOf(mark.last + 1, layout.layoutInput.text.length)
    if (mark.first >= end || layout.lineCount == 0) return emptyList()
    val first = layout.getLineForOffset(mark.first)
    val last = minOf(layout.getLineForOffset(end - 1), layout.lineCount - 1)
    return (first..last).flatMap { line ->
        val from = if (line == first) {
            layout.getHorizontalPosition(mark.first, usePrimaryDirection = true)
        } else {
            layout.getLineLeft(line)
        }
        val to = if (end < layout.getLineEnd(line, visibleEnd = true)) {
            layout.getHorizontalPosition(end, usePrimaryDirection = true)
        } else {
            layout.getLineRight(line)
        }
        val y = layout.getLineBaseline(line) + drop
        generateSequence(minOf(from, to)) { it + step }
            .takeWhile { it <= maxOf(from, to) }
            .map { Offset(it, y) }
            .toList()
    }
}
