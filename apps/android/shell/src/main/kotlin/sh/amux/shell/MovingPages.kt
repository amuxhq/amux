package sh.amux.shell

import androidx.activity.BackEventCompat
import androidx.activity.compose.PredictiveBackHandler
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.FiniteAnimationSpec
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.GraphicsLayerScope
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.PointerInputScope
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.unit.dp
import kotlin.coroutines.cancellation.CancellationException
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.delay
import kotlinx.coroutines.withContext
import sh.amux.appphone.PhonePlace
import sh.amux.design.Motion

/** Where the person is: a page of a tab's stack, or what the stack stands on, which has no [id]. */
internal data class At(val name: String, val place: PhonePlace, val depth: Int, val id: ULong?)

/**
 * One page coming in over another, or going off it. The core says at once
 * where the person is; this keeps the other of the two until it is out of
 * sight.
 */
@Stable
internal class PageMoves(first: At) {
    /** Where the person is. */
    var on by mutableStateOf(first)
        private set

    /** Which of two is over the other, and which under it, while there are two. */
    private var two by mutableStateOf<Pair<At, At>?>(null)

    /** How far the one over has come in. */
    private val come = Animatable(1f)

    /** It has not begun to: the first frame can be drawn before it does. */
    private var fresh by mutableStateOf(false)

    /** Nothing is to be pulled while the two move by themselves. */
    private var runs = false

    /** How far a finger has pulled it back from the edge, and from which. */
    private val pulled = Animatable(0f)
    private var side by mutableFloatStateOf(1f)

    /** From the bottom up. */
    val shown: List<At>
        get() = two?.let { (over, under) -> listOf(under, over).map { if (it.name == on.name) on else it } } ?: listOf(on)

    /** The core has the person here now. [moves] is false where the change is just seen. */
    fun goes(to: At, moves: Boolean) {
        val was = on
        on = to
        if (was.name == to.name) return
        val deeper = to.depth > was.depth || (to.depth == was.depth && (to.id ?: 0u) > (was.id ?: 0u))
        two = when {
            !moves || (to.id == null && was.id == null) -> null
            deeper -> to to was
            else -> was to to
        }
        fresh = two?.first == to
    }

    /** Moves the two of them until there is one again. */
    suspend fun runs(spec: FiniteAnimationSpec<Float>) {
        runs = two != null
        if (fresh) {
            pulled.snapTo(0f)
            come.snapTo(0f)
            fresh = false
            come.animateTo(1f, spec)
        } else if (runs) {
            come.animateTo(0f, spec)
        }
        two = null
        runs = false
        come.snapTo(1f)
        pulled.snapTo(0f)
    }

    /** A finger pulls the page back, to show what it would go back to. */
    suspend fun pull(under: At, event: BackEventCompat) {
        if (runs) return
        two = on to under
        side = if (event.swipeEdge == BackEventCompat.EDGE_RIGHT) -1f else 1f
        pulled.snapTo(event.progress)
    }

    /** It is not left after all. */
    suspend fun stays(on: At, spec: FiniteAnimationSpec<Float>) {
        if (runs || this.on.name != on.name) return
        pulled.animateTo(0f, spec)
        if (!runs) two = null
    }

    /**
     * Material's shared axis: what goes is out of sight before what comes is
     * seen, so that no words stand in one another's, and both move the same
     * short way. What a finger pulled aside goes from there, off the page
     * that it uncovered, which stands where it will.
     */
    fun draws(at: At, scope: GraphicsLayerScope) = with(scope) {
        val (over, _) = two ?: return
        val top = at.name == over.name
        val back = pulled.value
        val come = if (fresh) 0f else come.value
        if (back == 0f) {
            val done = if (over.name == on.name) come else 1f - come
            alpha = if (at.name == on.name) (done - GONE) / (1f - GONE) else 1f - done / GONE
            alpha = alpha.coerceIn(0f, 1f)
            translationX = if (top) (1f - come) * SLIDES.toPx() else -come * SLIDES.toPx()
            return
        }
        if (!top) return
        translationX = side * ((1f - come) * PULLED_OFF.toPx() + back * size.width * PULLED)
        alpha = come
        scaleX = 1f - SHRINKS * back
        scaleY = scaleX
        shape = RoundedCornerShape(ROUND * (back * 4f).coerceAtMost(1f))
        clip = true
        shadowElevation = LIFT.toPx() * come
    }

    private companion object {
        /** How far a page moves to its side, and one that was pulled off. */
        val SLIDES = 30.dp
        val PULLED_OFF = 96.dp

        /** By when what goes is out of sight, of the way. */
        const val GONE = 0.35f

        /** At the end of a pull: how much smaller it is, and how far aside of its width. */
        const val SHRINKS = 0.1f
        const val PULLED = 0.03f

        /** How round it is by a quarter of the pull, about as a screen's corners are. */
        val ROUND = 28.dp
        val LIFT = 6.dp
    }
}

/** The page there is, and while one comes or goes the other. Only the one the person is on answers. */
@Composable
internal fun MovingPages(moves: PageMoves, page: @Composable (At, live: Boolean) -> Unit) {
    val spec = Motion.standardAnimationSpec<Float>()
    LaunchedEffect(moves.on.name) { moves.runs(spec) }
    Box(Modifier.fillMaxSize()) {
        for (at in moves.shown) {
            key(at.name) {
                val live = at.name == moves.on.name
                Box(
                    Modifier
                        .fillMaxSize()
                        .graphicsLayer { moves.draws(at, this) }
                        .then(if (live) Modifier else Modifier.clearAndSetSemantics {}),
                ) {
                    page(at, live)
                    if (!live) Box(Modifier.matchParentSize().pointerInput(Unit) { takesAll() })
                }
            }
        }
    }
}

private suspend fun PointerInputScope.takesAll() = awaitPointerEventScope {
    while (true) awaitPointerEvent(PointerEventPass.Initial).changes.forEach { it.consume() }
}

/**
 * The system's Back. Where it leaves the page on top, a finger at the edge
 * pulls that page aside first and shows [under]; elsewhere it has nothing
 * to show, and is pressed as it ends.
 */
@Composable
internal fun BackPulls(moves: PageMoves, enabled: Boolean, under: At?, back: () -> Unit) {
    val to by rememberUpdatedState(under)
    val goes by rememberUpdatedState(back)
    val spec = Motion.standardAnimationSpec<Float>()
    PredictiveBackHandler(enabled = enabled) { events ->
        val on = moves.on
        try {
            events.collect { event -> to?.let { moves.pull(it, event) } }
            goes()
            // The core can ask first, and leave the person where they are.
            delay(ASKS)
        } catch (stopped: CancellationException) {
            withContext(NonCancellable) { moves.stays(on, spec) }
            throw stopped
        }
        moves.stays(on, spec)
    }
}

/** By when the core has answered a Back. */
private const val ASKS = 100L
