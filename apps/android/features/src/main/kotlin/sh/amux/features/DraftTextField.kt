package sh.amux.features

import androidx.compose.foundation.ScrollState
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.waitForUpOrCancellation
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.input.OutputTransformation
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.layout.LayoutCoordinates
import androidx.compose.ui.layout.onPlaced
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.TextUnit
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlin.math.roundToInt
import sh.amux.design.AmuxTheme
import sh.amux.wire.BlobRef
import sh.amux.wire.ByteKey
import sh.amux.uiformat.AttachmentView

/**
 * Where each chip of the field is drawn, in the field's text box, and the
 * part of each that takes it out.
 */
private class ChipPlaces {
    var crosses: List<Pair<Rect, Int>> = emptyList()
    var box: LayoutCoordinates? = null
    var outer: LayoutCoordinates? = null
    var layout: (() -> TextLayoutResult?)? = null
}

/**
 * The composer's text field: the draft's words with its attachments as chips
 * among them, growing to [maxLines] lines and scrolling past them, the caret
 * kept in view. A chip's cross takes it out, as does the field's TalkBack
 * action named for it.
 */
@Composable
internal fun DraftTextField(
    field: CoreChipField,
    images: (ByteKey) -> ByteArray?,
    placeholder: String,
    style: TextStyle,
    outputTransformation: OutputTransformation?,
    modifier: Modifier = Modifier,
    maxLines: Int = 8,
    minLines: Int = 1,
    scrollState: ScrollState = rememberScrollState(),
) {
    val colors = AmuxTheme.colors
    val metrics = rememberChipMetrics(style.lineHeight)
    val density = LocalDensity.current
    val places = remember { ChipPlaces() }
    val removeLabel = stringResource(R.string.chat_row_attachment_remove_named)

    // Each chip's character keeps the chip's width clear in its line, drawn
    // in no ink; its own glyph is set tiny so the room is the chip's alone.
    // The room is letter spacing, and from Android 15 a line's first and last
    // characters lose the half of theirs that faces its edge, so a joiner of
    // no width stands on either side of a chip to be at the edge instead. The
    // joiners keep the words' size, which is what gives a line holding only
    // chips its height.
    val marks = field.state.text.filter(field::isMark)
    val widths: Map<Char, TextUnit> = remember(marks.toString(), metrics) {
        marks.associateWith { mark ->
            val view = field.viewAt(mark) ?: return@associateWith 0.sp
            with(density) { (metrics.width(view, removable = true) + ChipGap).toSp() }
        }
    }
    val chipsKept = remember(widths, outputTransformation) {
        OutputTransformation {
            outputTransformation?.let { with(it) { transformOutput() } }
            for (index in length - 1 downTo 0) {
                val mark = charAt(index)
                if (mark in widths) replace(index, index + 1, "${JOINER}$mark${JOINER}")
            }
            for (index in 0 until length) {
                val width = widths[charAt(index)] ?: continue
                addStyle(SpanStyle(color = Color.Transparent, fontSize = 1.sp, letterSpacing = width), index, index + 1)
            }
        }
    }
    BasicTextField(
        state = field.state,
        inputTransformation = field.typing,
        outputTransformation = chipsKept,
        textStyle = style,
        cursorBrush = SolidColor(colors.accent),
        lineLimits = TextFieldLineLimits.MultiLine(minHeightInLines = minLines, maxHeightInLines = maxLines),
        scrollState = scrollState,
        onTextLayout = { result -> places.layout = result },
        modifier = modifier
            .onPlaced { places.outer = it }
            .pointerInput(field) {
                // A tap on a chip's cross takes the chip out; the field never
                // sees it, so the caret does not move there first.
                awaitEachGesture {
                    val down = awaitFirstDown(pass = PointerEventPass.Initial)
                    val box = places.box ?: return@awaitEachGesture
                    val outer = places.outer ?: return@awaitEachGesture
                    val at = box.localPositionOf(outer, down.position)
                    val hit = places.crosses.firstOrNull { (rect, _) -> rect.contains(at) } ?: return@awaitEachGesture
                    down.consume()
                    val up = waitForUpOrCancellation(pass = PointerEventPass.Initial) ?: return@awaitEachGesture
                    up.consume()
                    field.remove(hit.second)
                }
            }
            .semantics {
                customActions = marks.mapNotNull { mark ->
                    val view = field.viewAt(mark) ?: return@mapNotNull null
                    CustomAccessibilityAction(removeLabel.format(ChatWords.chipParts(view).name)) {
                        val index = field.state.text.indexOf(mark)
                        if (index < 0) return@CustomAccessibilityAction false
                        field.remove(index)
                        true
                    }
                }
            },
        decorator = { innerTextField ->
            // The text keeps to the bottom of the field's touch area, which
            // grows up from it.
            Box(modifier = Modifier.fillMaxWidth(), contentAlignment = Alignment.BottomStart) {
                if (field.state.text.isEmpty()) {
                    Text(
                        text = placeholder,
                        style = style,
                        color = colors.inkFaint,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                }
                Box(modifier = Modifier.onPlaced { places.box = it }) {
                    innerTextField()
                    DraftChips(
                        field = field,
                        marks = marks.toString(),
                        images = images,
                        metrics = metrics,
                        places = places,
                        scrollState = scrollState,
                        modifier = Modifier.matchParentSize().clipToBounds(),
                    )
                }
            }
        },
    )
}

/** Stands on either side of a chip's character as drawn, with no width and no ink. */
private const val JOINER: Char = '\u2060'

/** Room left between a chip and the words on either side of it. */
private val ChipGap = 4.dp

/** The cross's target reaches this far around it, a fingertip's width. */
private val CrossReach = 22.dp

/**
 * The chips, each over the room its character keeps in the laid-out text,
 * moved with the field's scrolling. Placed, not composed, from the layout,
 * so typing moves them without composing them again.
 */
@Composable
private fun DraftChips(
    field: CoreChipField,
    marks: String,
    images: (ByteKey) -> ByteArray?,
    metrics: ChipMetrics,
    places: ChipPlaces,
    scrollState: ScrollState,
    modifier: Modifier = Modifier,
) {
    val thumbPx = rememberPx(metrics.glyph)
    Layout(
        modifier = modifier,
        content = {
            for (mark in marks) {
                val view = field.viewAt(mark) ?: continue
                val blob = view.pictured
                val thumbnail = rememberDecodedImage(
                    bytes = blob?.let { images(it.hash) },
                    maxPx = thumbPx,
                    key = blob?.hash,
                    crop = true,
                ).bitmapOrNull
                InlineChip(
                    view = view,
                    metrics = metrics,
                    removable = true,
                    thumbnail = thumbnail,
                    spoken = ChatWords.chip(view),
                )
            }
        },
    ) { measurables, constraints ->
        val chips = measurables.map { it.measure(Constraints()) }
        // Laid over the text, the chips add nothing to the field's size, even
        // asked what it would be without bounds.
        val width = if (constraints.hasBoundedWidth) constraints.maxWidth else 0
        val height = if (constraints.hasBoundedHeight) constraints.maxHeight else 0
        layout(width, height) {
            val result = places.layout?.invoke()
            // The text as laid out, whose joiners set its offsets apart from the
            // field's: the chips are in both in the same order.
            val text = result?.layoutInput?.text?.text.orEmpty()
            val indices = field.state.text.indices.filter { field.isMark(field.state.text[it]) }
            val scroll = scrollState.value
            val crosses = mutableListOf<Pair<Rect, Int>>()
            if (result != null) {
                var chip = 0
                for (index in text.indices) {
                    if (!field.isMark(text[index])) continue
                    val own = indices.getOrNull(chip) ?: break
                    val placeable = chips.getOrNull(chip++) ?: break
                    val line = result.getLineForOffset(index)
                    // From joiner to joiner: the edge between a joiner and the
                    // character beside it is not where the room begins or ends.
                    val before = (index - 1).coerceAtLeast(0)
                    val after = (index + 2).coerceAtMost(text.length)
                    val left = result.getHorizontalPosition(before, usePrimaryDirection = true)
                    val right = result.getHorizontalPosition(after, usePrimaryDirection = true)
                        .takeIf { result.getLineForOffset(after) == line } ?: (left + placeable.width + ChipGap.toPx())
                    val top = result.getLineTop(line)
                    val bottom = result.getLineBottom(line)
                    val x = (minOf(left, right) + (kotlin.math.abs(right - left) - placeable.width) / 2f).roundToInt()
                    val y = (top + (bottom - top - placeable.height) / 2f - scroll).roundToInt()
                    placeable.place(x, y)
                    val reach = CrossReach.toPx()
                    val crossCenter = Offset(
                        x + placeable.width - ChipMetrics.Pad.toPx() - metrics.cross.toPx() / 2f,
                        y + placeable.height / 2f,
                    )
                    crosses += Rect(center = crossCenter, radius = reach) to own
                }
            }
            places.crosses = crosses
        }
    }
}

/** The file drawn as itself where its bytes are here: a picture, or a video by one of its frames. */
private val AttachmentView.pictured: BlobRef?
    get() = when (this) {
        is AttachmentView.Image -> v1
        is AttachmentView.Video -> v1
        else -> null
    }
