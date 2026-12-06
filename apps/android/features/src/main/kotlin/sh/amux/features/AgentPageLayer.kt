package sh.amux.features

import androidx.activity.compose.BackHandler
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
import androidx.compose.foundation.layout.padding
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
 * A slim pill in the chat's right margin that says the agent's page has
 * something running or changed, and is its handle: a tap opens the page, a
 * drag brings it in under the finger. Under gesture navigation the screen's
 * right edge is the system's back, so the pill alone is kept from it, and a
 * swipe anywhere else on the edge still goes back. Still, never pulsing: it
 * is there to be found, not to call.
 */
@Composable
fun PageGrip(running: Boolean, reveal: PageReveal, widthPx: Float, modifier: Modifier = Modifier) {
    val colors = AmuxTheme.colors
    val interaction = remember { MutableInteractionSource() }
    val dragged by interaction.collectIsDraggedAsState()
    val height by animateDpAsState(if (dragged) GripHeight + 12.dp else GripHeight, label = "grip")
    val label = stringResource(R.string.overview_grip)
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
                .padding(end = GripInset)
                .size(GripWidth, height)
                .background(
                    if (running) colors.accent.copy(alpha = 0.75f) else colors.inkFaint.copy(alpha = 0.6f),
                    RoundedCornerShape(50),
                ),
        )
    }
}

private val GripWidth = 4.dp
private val GripHeight = 36.dp
// The target is a thumb's width from the screen's edge, as every control's
// is; the pill is drawn at its outer end, in the chat's margin, so it never
// sits over words.
private val GripTargetWidth = ThumbTarget.MinSize
private val GripTargetHeight = 72.dp
private val GripInset = 9.dp
