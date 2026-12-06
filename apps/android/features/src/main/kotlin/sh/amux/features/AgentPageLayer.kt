package sh.amux.features

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.border
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.lerp
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.animateDpAsState
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.Orientation
import androidx.compose.foundation.gestures.draggable
import androidx.compose.foundation.gestures.rememberDraggableState
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsDraggedAsState
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.systemGestureExclusion
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Stable
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import kotlin.math.roundToInt
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch
import sh.amux.design.AmuxTheme
import sh.amux.design.Motion
import sh.amux.design.ThumbTarget

/**
 * How far the agent's page has come in over the chat from the right, as a
 * share of the screen's width: none while the chat is all there is, all of
 * it once the page is open, and the finger's place between while the grip
 * drags it. It settles open past halfway, or on a quick flick inward, and
 * shut otherwise. Read in layout and drawing only, so a drag moves the page
 * without composing the chat again.
 */
@Stable
class PageReveal internal constructor(private val scope: CoroutineScope) {
    internal val shown = Animatable(0f)

    /** A finger holds the page, through the grip. */
    var dragging: Boolean by mutableStateOf(false)
        private set

    /** Whether any of the page shows: the one thing composition reads. */
    val showing: Boolean by derivedStateOf { shown.value > 0f }

    /** Whether it is open, or settling open. */
    val open: Boolean by derivedStateOf { shown.targetValue == 1f }

    fun open() {
        scope.launch { shown.animateTo(1f, Motion.standardSpec()) }
    }

    fun close() {
        scope.launch { shown.animateTo(0f, Motion.standardSpec()) }
    }

    internal fun drag(deltaPx: Float, widthPx: Float) {
        dragging = true
        scope.launch { shown.snapTo((shown.value - deltaPx / widthPx).coerceIn(0f, 1f)) }
    }

    /** The finger lifted, moving at [velocityPx] a second (negative inward). */
    internal fun settle(velocityPx: Float) {
        dragging = false
        val open = when {
            velocityPx < -FlingPx -> true
            velocityPx > FlingPx -> false
            else -> shown.value > 0.5f
        }
        if (open) open() else close()
    }

    private companion object {
        const val FlingPx = 1200f
    }
}

@Composable
fun rememberPageReveal(): PageReveal {
    val scope = rememberCoroutineScope()
    return remember(scope) { PageReveal(scope) }
}

/**
 * The page over the chat, as far as it has come, with the chat dimmed under
 * it; not composed at all while it is shut. Back, the system's gesture
 * included, takes it away.
 */
@Composable
fun BoxScope.AgentPageLayer(reveal: PageReveal, widthPx: Float, page: @Composable () -> Unit) {
    BackHandler(enabled = reveal.open) { reveal.close() }
    if (!reveal.showing) return
    Box(
        modifier = Modifier
            .fillMaxSize()
            .graphicsLayer { alpha = reveal.shown.value }
            .background(Color.Black.copy(alpha = 0.18f))
            .clearAndSetSemantics {}
            .clickable(interactionSource = null, indication = null, onClickLabel = null) { reveal.close() },
    )
    Box(
        modifier = Modifier
            .fillMaxSize()
            .offset { IntOffset(((1f - reveal.shown.value) * widthPx).roundToInt(), 0) },
    ) {
        page()
    }
}

/**
 * A tab on the chat's right edge that says the agent's page holds something
 * live (work running, or changes), and is its handle: a tap opens the page,
 * a drag brings it in under the finger. It sits against the edge the page
 * comes from, its chevron pointing the way the page moves. One look whatever
 * the page holds: what is at work is no reason on its own to open the page.
 * Under gesture navigation the screen's right edge is the system's back, so
 * the tab alone is kept from it, and a swipe anywhere else on the edge still
 * goes back. Still, never pulsing: it is there to be found, not to call.
 */
@Composable
fun PageGrip(reveal: PageReveal, widthPx: Float, modifier: Modifier = Modifier) {
    val colors = AmuxTheme.colors
    val interaction = remember { MutableInteractionSource() }
    val dragged by interaction.collectIsDraggedAsState()
    val width by animateDpAsState(if (dragged) GripWidth + 4.dp else GripWidth, label = "grip")
    val label = stringResource(R.string.overview_grip)
    val accent = colors.accent
    // Lit from above: the accent a step lighter at the top.
    val fill = Brush.verticalGradient(listOf(lerp(accent, Color.White, 0.22f), accent))
    val chevron = Color.White
    Box(
        modifier = modifier
            .size(GripTargetWidth, GripTargetHeight)
            .systemGestureExclusion()
            .draggable(
                state = rememberDraggableState { reveal.drag(it, widthPx) },
                orientation = Orientation.Horizontal,
                interactionSource = interaction,
                onDragStopped = { reveal.settle(it) },
            )
            .clickable(interactionSource = interaction, indication = null) { reveal.open() }
            .semantics {
                role = Role.Button
                contentDescription = label
                onClick { reveal.open(); true }
            }
            .testTag(ChatScreenTags.GRIP),
        contentAlignment = Alignment.CenterEnd,
    ) {
        Box(
            modifier = Modifier
                .size(width, GripHeight)
                .shadow(
                    elevation = 3.dp,
                    shape = GripShape,
                    ambientColor = accent,
                    spotColor = accent.copy(alpha = 0.6f),
                )
                .background(fill, GripShape)
                // A light along the top edge, so the tab stands a little off
                // the chat rather than printed on it.
                .border(
                    0.75.dp,
                    Brush.verticalGradient(listOf(Color.White.copy(alpha = 0.35f), Color.Transparent)),
                    GripShape,
                ),
            contentAlignment = Alignment.Center,
        ) {
            Canvas(Modifier.size(3.5.dp, 9.dp)) {
                val path = Path().apply {
                    moveTo(size.width, 0f)
                    lineTo(0f, size.height / 2)
                    lineTo(size.width, size.height)
                }
                drawPath(
                    path,
                    chevron,
                    style = Stroke(width = 1.75.dp.toPx(), cap = StrokeCap.Round, join = StrokeJoin.Round),
                )
            }
        }
    }
}

private val GripWidth = 14.dp
private val GripHeight = 44.dp
private val GripShape = RoundedCornerShape(topStart = 8.dp, bottomStart = 8.dp)
// The target is a thumb's width from the screen's edge, as every control's
// is; the tab is drawn at its outer end, against the edge, so it never sits
// over words.
private val GripTargetWidth = ThumbTarget.MinSize
private val GripTargetHeight = 76.dp
