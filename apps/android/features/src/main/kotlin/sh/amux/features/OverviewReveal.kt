package sh.amux.features

import android.content.SharedPreferences
import android.view.accessibility.AccessibilityManager
import androidx.activity.compose.BackHandler
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.FiniteAnimationSpec
import androidx.compose.animation.core.LinearOutSlowInEasing
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.spring
import androidx.compose.animation.core.tween
import androidx.compose.animation.slideInHorizontally
import androidx.compose.animation.slideOutHorizontally
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.Orientation
import androidx.compose.foundation.gestures.draggable
import androidx.compose.foundation.gestures.rememberDraggableState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.systemGestureExclusion
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.State
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.clipPath
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.layout
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.hideFromAccessibility
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import androidx.compose.ui.util.lerp
import kotlin.math.roundToInt
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import sh.amux.design.AmuxIcon
import sh.amux.design.AmuxTheme
import sh.amux.design.Icon
import sh.amux.design.IconSize
import sh.amux.design.LocalAmuxPhotographed
import sh.amux.design.Motion
import sh.amux.design.Space
import sh.amux.design.ThumbTarget
import sh.amux.uistate.AgentKey
import sh.amux.words.LiveWork

/**
 * How far the overview has come in over the chat from the right, as a share
 * of the way it has to go: none while the chat is all there is, all of it
 * once it is open, and between while a finger drags it or it leans in to show
 * it is there. Read in layout and drawing only, so a drag moves the card
 * without composing the chat again.
 */
@Stable
class OverviewReveal internal constructor(private val scope: CoroutineScope) {
    internal val shown = Animatable(0f)
    private var leaning: Job? = null

    /** The way the card has to go, in pixels: its width and its margin. */
    internal var wayPx: Float by mutableFloatStateOf(1f)
    internal var density: Density = Density(1f)
    internal var reducedMotion: Boolean = false

    /** A finger holds the card, by its tab or by itself. */
    var dragging: Boolean by mutableStateOf(false)
        private set

    /** Whether it is open, or settling open. */
    var open: Boolean by mutableStateOf(false)
        private set

    /** Whether any of the card shows: the one thing composition reads. */
    val showing: Boolean by derivedStateOf { shown.value > 0f }

    fun open() = settle(true)

    fun close() = settle(false)

    private fun settle(open: Boolean) {
        leaning?.cancel()
        this.open = open
        dragging = false
        scope.launch { shown.animateTo(if (open) 1f else 0f, Motion.standardSpec(reducedMotion)) }
    }

    internal fun drag(deltaPx: Float) {
        leaning?.cancel()
        dragging = true
        scope.launch { shown.snapTo((shown.value - deltaPx / wayPx).coerceIn(0f, 1f)) }
    }

    /** The finger lifted, moving at [velocityPx] a second (negative inward). */
    internal fun release(velocityPx: Float) =
        settle(settles(shown.value, wasOpen = open, inward = -velocityPx / density.density))

    /**
     * Leans in with its tab and springs back, then again by less, until a
     * finger takes it, from wherever it is, or it is opened.
     */
    internal fun leanIn() {
        if (open || dragging) return
        leaning = scope.launch {
            for ((far, hold) in listOf(92.dp to 200L, 40.dp to 0L)) {
                val share = with(density) { far.toPx() } / wayPx
                shown.animateTo(share, tween(durationMillis = 420, easing = LinearOutSlowInEasing))
                delay(hold)
                shown.animateTo(0f, spring(dampingRatio = 0.85f, stiffness = 220f))
                delay(200L)
            }
        }
    }

    companion object {
        /**
         * Where a drag ends, given the share of the card that shows, whether
         * it was open when the finger took it, and the finger's speed
         * [inward] in dp a second: flung far enough either way, else by how
         * far it got.
         */
        fun settles(shown: Float, wasOpen: Boolean, inward: Float): Boolean = when {
            inward > 350f -> true
            inward < -350f -> false
            else -> shown > if (wasOpen) 0.62f else 0.38f
        }
    }
}

@Composable
fun rememberOverviewReveal(): OverviewReveal {
    val scope = rememberCoroutineScope()
    val density = LocalDensity.current
    val reducedMotion = Motion.isReducedMotion()
    val reveal = remember(scope) { OverviewReveal(scope) }
    SideEffect {
        reveal.density = density
        reveal.reducedMotion = reducedMotion
    }
    return reveal
}

/**
 * When the overview leans in on its own to show it is there. It is a lesson,
 * taught where there is something to see: the first time the tab appears in a
 * chat, in no more than three chats, and never again once the person has
 * opened the overview by any way in.
 */
@Stable
class OverviewLesson(private val prefs: SharedPreferences) {
    /**
     * Whether to lean in now, in the chat of [agent]; a yes counts as one of
     * the times it has.
     */
    fun begins(agent: AgentKey?): Boolean {
        if (agent == null || prefs.getBoolean(LEARNED, false)) return false
        val chats = prefs.getStringSet(CHATS, null).orEmpty()
        if (chats.size >= MOST || agent.toString() in chats) return false
        prefs.edit().putStringSet(CHATS, chats + agent.toString()).apply()
        return true
    }

    fun learned() {
        if (!prefs.getBoolean(LEARNED, false)) prefs.edit().putBoolean(LEARNED, true).remove(CHATS).apply()
    }

    private companion object {
        const val MOST = 3
        const val LEARNED = "overview.learned"
        const val CHATS = "overview.lessons"
    }
}

/**
 * The overview's card and its tab over the chat, with the chat dimmed under
 * them. The card is not composed at all while none of it shows.
 *
 * Under gesture navigation the screen's right edge is the system's back, so
 * the tab alone is kept from it, and a swipe anywhere else on that edge still
 * goes back. Back with the card open puts the card away.
 *
 * [insets] is what the system and the top bar keep of the screen, and
 * [dock] how tall what stands under the transcript is, asked as the tab is placed. [live] is what the tab
 * says; with nothing live there is no tab, unless a finger holds it.
 */
@Composable
fun OverviewLayer(
    reveal: OverviewReveal,
    live: LiveWork?,
    agent: AgentKey?,
    insets: PaddingValues,
    dock: () -> Dp,
    onOpen: () -> Unit,
    lesson: OverviewLesson? = null,
    card: @Composable (room: Dp) -> Unit,
) {
    LaunchedEffect(reveal.open) { if (reveal.open) lesson?.learned() }
    OverviewLayer(reveal, live, speaks(live, reveal, agent, lesson), insets, dock, onOpen, card)
}

/** The layer as above, with [speaks] said by whoever knows when the tab speaks. */
@Composable
fun OverviewLayer(
    reveal: OverviewReveal,
    live: LiveWork?,
    speaks: Boolean,
    insets: PaddingValues,
    dock: () -> Dp,
    onOpen: () -> Unit,
    card: @Composable (room: Dp) -> Unit,
) {
    BackHandler(enabled = reveal.open) { reveal.close() }
    var cardPx by remember { mutableIntStateOf(0) }
    BoxWithConstraints(modifier = Modifier.fillMaxSize()) {
        // The reply box's width less a glimpse of the chat, and all of it
        // once the text is large.
        val widest = if (LocalDensity.current.fontScale >= 1.35f) 380.dp else 346.dp
        val width = minOf(widest, maxWidth - CardInset * 2)
        val density = LocalDensity.current
        SideEffect { reveal.wayPx = with(density) { (width + CardInset).toPx() } }
        val swipe = rememberDraggableState { reveal.drag(it) }

        if (reveal.showing || reveal.open) {
            val open = reveal.open
            Box(
                modifier = Modifier
                    .fillMaxSize()
                    .then(
                        // While it only leans in, or is on its way out, the
                        // chat answers: a drag that is merely off would still
                        // keep every touch from it.
                        if (!open) Modifier else Modifier.draggable(
                            state = swipe,
                            orientation = Orientation.Horizontal,
                            onDragStopped = { reveal.release(it) },
                        ),
                    ),
            ) {
                Box(
                    modifier = Modifier
                        .fillMaxSize()
                        .graphicsLayer { alpha = reveal.shown.value.coerceIn(0f, 1f) }
                        .background(Color.Black.copy(alpha = AmuxTheme.metrics.scrimAlpha))
                        .clearAndSetSemantics {}
                        .then(
                            if (!open) Modifier else Modifier.clickable(
                                interactionSource = null,
                                indication = null,
                            ) { reveal.close() },
                        ),
                )
                Box(
                    modifier = Modifier
                        .align(Alignment.BottomEnd)
                        .padding(insets)
                        .padding(end = CardInset, bottom = CardFoot)
                        .width(width)
                        .offset { IntOffset(((1f - reveal.shown.value) * reveal.wayPx).roundToInt(), 0) }
                        .onSizeChanged { cardPx = it.height },
                ) {
                    card(
                        this@BoxWithConstraints.maxHeight - insets.calculateTopPadding() -
                            insets.calculateBottomPadding() - CardFoot - Space.s,
                    )
                    // A card on its way in or out is not one to press.
                    if (!open) Box(Modifier.matchParentSize().pointerInput(Unit) {})
                }
            }
        }

        // What the tab says last, for it to leave with once nothing is live.
        var said by remember { mutableStateOf(live) }
        if (live != null && live != said) said = live
        // A finger that took it by its tab keeps the tab until it lets go.
        val taken = remember(reveal.dragging) { reveal.dragging && live != null }
        AnimatedVisibility(
            visible = (live != null && !reveal.open) || taken,
            enter = slideInHorizontally(Motion.standardAnimationSpec()) { it },
            exit = slideOutHorizontally(Motion.quickAnimationSpec()) { it },
            modifier = Modifier
                .align(Alignment.BottomEnd)
                .padding(bottom = insets.calculateBottomPadding())
                .offset {
                    val x = reveal.shown.value * reveal.wayPx
                    val rest = (dock() + TabLift).toPx()
                    // On the card's straight edge even beside a card shorter
                    // than what stands at the chat's foot.
                    val most = (CardFoot - TabHeight - CardRound).toPx() + cardPx
                    val foot = if (cardPx == 0 || most >= rest) rest
                    else lerp(rest, maxOf(CardFoot.toPx(), most), (x / 60.dp.toPx()).coerceIn(0f, 1f))
                    // Half a dp over the card's edge, so the two outlines
                    // meet as one.
                    val margin = Space.s.toPx()
                    IntOffset(-maxOf(0f, x - 0.5.dp.toPx()).roundToInt(), (margin - foot).roundToInt())
                }
                // It comes and goes from behind the edge it stands on, never
                // across the card.
                .clipToBounds(),
        ) {
            said?.let { work ->
                val say = stringResource(R.string.overview_title)
                Box(
                    modifier = Modifier
                        .systemGestureExclusion()
                        .draggable(
                            state = swipe,
                            orientation = Orientation.Horizontal,
                            onDragStopped = { reveal.release(it) },
                        )
                        .clickable(
                            interactionSource = null,
                            indication = null,
                            role = Role.Button,
                            onClick = onOpen,
                        )
                        .semantics(mergeDescendants = true) {
                            contentDescription = say
                            stateDescription = work.words
                            reportedLabel = say
                            reportedValue = work.words
                        }
                        .testTag(ChatScreenTags.TAB)
                        // The finger's target reaches into the margin around
                        // a tab too slight to press on its own.
                        .padding(start = ThumbTarget.MinSize - TabHandle, top = Space.l, bottom = Space.s),
                ) {
                    OverviewTab(work = work, speaks = speaks && !reveal.dragging, riding = reveal.showing)
                }
            }
        }
    }
}

/**
 * Whether the tab says what is live in words: for a few seconds as it
 * arrives, and again when the person's turn comes; then it keeps only its
 * handle. The first time, the card leans in with it to show what it is the
 * edge of.
 */
@Composable
private fun speaks(live: LiveWork?, reveal: OverviewReveal, agent: AgentKey?, lesson: OverviewLesson?): Boolean {
    val photographed = LocalAmuxPhotographed.current
    val touchExplored = LocalContext.current.getSystemService(AccessibilityManager::class.java)
        ?.isTouchExplorationEnabled == true
    val teaches = !Motion.isReducedMotion() && !touchExplored
    val turn = live?.needsYou
    var speaks by remember { mutableStateOf(true) }
    var before by remember { mutableStateOf<Boolean?>(null) }
    LaunchedEffect(turn, photographed) {
        val was = before
        before = turn
        if (turn == null) return@LaunchedEffect
        val news = was == null || (turn && !was)
        if (news) speaks = true
        if (photographed) return@LaunchedEffect
        if (news && teaches && !reveal.open && !reveal.dragging && lesson?.begins(agent) == true) {
            delay(600L)
            // Unless the person has had it in hand meanwhile.
            if (speaks) reveal.leanIn()
            delay(2_000L)
        }
        delay(4_000L)
        speaks = false
    }
    val inHand = reveal.open || reveal.dragging
    LaunchedEffect(inHand) { if (inHand) speaks = false }
    return speaks
}

/**
 * The overview's edge, showing while something is live in the chat: a tab on
 * the right edge of the screen, over the reply box, that a finger pulls the
 * card in by. It says what is live as it arrives, then shrinks to a handle in
 * the margin. Made as the card is, because it is the card's: it rides on the
 * card's edge as the card comes in.
 *
 * It takes the accent only when the person's turn has come in one of the
 * agent's subagents, and keeps it at rest.
 */
@Composable
fun OverviewTab(work: LiveWork, speaks: Boolean, riding: Boolean, modifier: Modifier = Modifier) {
    val colors = AmuxTheme.colors
    val hairline = AmuxTheme.metrics.hairline
    val fill = if (work.needsYou) colors.accent else colors.raised
    val ink = if (work.needsYou) colors.onAccent else colors.ink
    val grabber = if (work.needsYou) colors.onAccent.copy(alpha = 0.65f) else colors.inkFaint.copy(alpha = 0.75f)
    val spec: FiniteAnimationSpec<Float> = Motion.standardAnimationSpec()
    val said: State<Float> = animateFloatAsState(if (speaks) 1f else 0f, spec, label = "overviewTab")
    Box(
        modifier = modifier
            .drawBehind {
                val outline = tabOutline(size, 13.dp.toPx(), closed = true)
                // A ring of the ground keeps the tab apart from words it
                // stands over, without a shadow to blur its edge.
                if (!riding) drawPath(outline, colors.ground, style = Stroke(5.dp.toPx()))
                drawPath(outline, fill)
                if (!work.needsYou) {
                    clipPath(outline) {
                        drawPath(
                            tabOutline(size, 13.dp.toPx(), closed = false),
                            colors.hairline,
                            style = Stroke(2 * hairline.toPx()),
                        )
                    }
                }
                val bar = Size(3.dp.toPx(), 16.dp.toPx())
                drawRoundRect(
                    grabber, Offset(6.dp.toPx(), (size.height - bar.height) / 2), bar, CornerRadius(bar.width / 2),
                )
            }
            .clipToBounds()
            // Its words at their own width, however narrow the handle they
            // are drawn in.
            .layout { measurable, _ ->
                val height = TabHeight.roundToPx()
                val words = measurable.measure(
                    Constraints(maxWidth = TabWidest.roundToPx(), minHeight = height, maxHeight = height),
                )
                val width = lerp(TabHandle.toPx(), words.width.toFloat(), said.value).roundToInt()
                layout(width, height) { words.place(0, 0) }
            },
    ) {
        CappedFontScale(maxScale = 1.35f) {
            Row(
                modifier = Modifier
                    .align(Alignment.CenterStart)
                    .graphicsLayer { alpha = said.value }
                    .padding(start = 22.dp, end = 13.dp)
                    // Its own element while it speaks, so a reader can tell
                    // the words from the handle at rest; TalkBack hears them
                    // in the tab's own state.
                    .then(
                        if (!speaks) Modifier.clearAndSetSemantics {} else Modifier
                            .semantics(mergeDescendants = true) {
                                hideFromAccessibility()
                                reportedLabel = work.words
                            }
                            .testTag(ChatScreenTags.TAB_WORDS),
                    ),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(7.dp),
            ) {
                Icon(
                    icon = work.icon,
                    contentDescription = null,
                    tint = if (work.needsYou) colors.onAccent else colors.inkMuted,
                    modifier = Modifier.size(IconSize.Inline),
                )
                Text(
                    text = work.words,
                    style = AmuxTheme.typography.detail.copy(fontWeight = FontWeight.Medium),
                    color = ink,
                    maxLines = 1,
                    // A long name gives way before what it is the name of.
                    overflow = TextOverflow.MiddleEllipsis,
                )
            }
        }
    }
}

private val LiveWork.icon: AmuxIcon
    get() = when (this) {
        is LiveWork.Waiting -> AmuxIcon.NeedsYou
        is LiveWork.Tasks -> AmuxIcon.ListChecks
        is LiveWork.Subagents -> AmuxIcon.Agent
        is LiveWork.Background -> AmuxIcon.Terminal
    }

/**
 * The tab's outline: round on its leading corners, and open at the trailing
 * edge where it joins the card or the screen's side.
 */
private fun tabOutline(size: Size, corner: Float, closed: Boolean): Path = Path().apply {
    val round = 2 * minOf(corner, size.height / 2)
    moveTo(size.width, 0f)
    arcTo(Rect(0f, 0f, round, round), startAngleDegrees = 270f, sweepAngleDegrees = -90f, forceMoveTo = false)
    arcTo(
        Rect(0f, size.height - round, round, size.height),
        startAngleDegrees = 180f, sweepAngleDegrees = -90f, forceMoveTo = false,
    )
    lineTo(size.width, size.height)
    if (closed) close()
}

// The card stands where the reply box does, its corners the reply box's.
private val CardInset = Space.m
private val CardFoot = Space.s + Space.xxs
private val CardRound = 26.dp
/** How far over the reply box the tab rests. */
private val TabLift = Space.s
private val TabHeight = 40.dp
private val TabHandle = 15.dp
private val TabWidest = 250.dp
