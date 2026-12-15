package sh.amux.features

import sh.amux.design.AmuxIcon
import sh.amux.design.Icon
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.layout.AlignmentLine
import androidx.compose.ui.layout.FirstBaseline
import androidx.compose.ui.layout.HorizontalAlignmentLine
import androidx.compose.ui.layout.layout
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.dp
import kotlin.math.min
import kotlin.math.roundToInt
import kotlinx.coroutines.delay
import sh.amux.design.AmuxFonts
import sh.amux.design.AmuxTheme
import sh.amux.design.IconSize
import sh.amux.design.LocalAmuxPhotographed
import sh.amux.design.rememberBreath
import sh.amux.design.Space
import sh.amux.uistate.Activity
import sh.amux.appcore.ActivityNotice
import sh.amux.appcore.GroupState
import sh.amux.words.ChatWords.ActivityParts
import sh.amux.words.ChatWords

/**
 * When the step running now began, provided to the row that is it: the
 * row's own line draws the working dot for its glyph, its subject in full
 * ink and its time counting up where its facts were. Null everywhere else.
 */
internal val LocalLiveStep = compositionLocalOf<Long?> { null }

/**
 * The step a row's line breathes on with no time counting: the agent is
 * between steps, and the dot waits on the newest one, where the next will
 * come. False everywhere else.
 */
internal val LocalPulsingStep = staticCompositionLocalOf { false }

/**
 * The dot that says something is running: an ink dot whose opacity eases
 * between full and a third on the shared [rememberBreath]. It fades and does
 * not move, so it goes on under Remove animations and for a reader who asked
 * for less motion: a still dot would say nothing is happening. Drawn still
 * only in front of a camera. The Mac and the iPhone draw the same.
 */
@Composable
internal fun WorkingDot(modifier: Modifier = Modifier, ink: Color = AmuxTheme.colors.inkMuted) {
    // The breath is read only in the draw layer, so a pulse redraws the dot
    // and recomposes nothing around it.
    val breath = rememberBreath()
    Canvas(
        modifier = modifier
            .size(WorkingDotSide)
            .graphicsLayer { alpha = breath?.let { 0.35f + 0.65f * it.value } ?: 1f },
    ) {
        drawCircle(color = ink)
    }
}

/**
 * The middle of a line's lowercase letters, from the top of what carries it:
 * where a dot or a glyph beside the line sits, at any text size. The topmost
 * line marked wins, which is a row's first.
 */
internal val LowercaseMiddle = HorizontalAlignmentLine(::min)

/**
 * Marks [LowercaseMiddle] on text set in [style]: its first baseline, less
 * half its face's lowercase height. Both grow with the reader's text size,
 * so a mark aligned by it stays on the letters' middle where a fixed box
 * would ride up their first line.
 */
internal fun Modifier.marksLowercaseMiddle(style: TextStyle): Modifier = layout { measurable, constraints ->
    val placeable = measurable.measure(constraints)
    val baseline = placeable[FirstBaseline]
    val lines = if (baseline == AlignmentLine.Unspecified || !style.fontSize.isSp) {
        emptyMap()
    } else {
        val share = if (style.fontFamily == AmuxFonts.Mono) AmuxFonts.MonoXHeight else AmuxFonts.SansXHeight
        mapOf<AlignmentLine, Int>(LowercaseMiddle to baseline - (style.fontSize.toPx() * share / 2f).roundToInt())
    }
    layout(placeable.width, placeable.height, lines) { placeable.place(0, 0) }
}

/** In a row, sits this mark's middle on the [LowercaseMiddle] its text marks. */
internal fun Modifier.onLowercaseMiddle(row: RowScope): Modifier =
    with(row) { alignBy { it.measuredHeight / 2 } }

private val WorkingDotSide = 6.dp

/**
 * The clock the chat screen counts its times on, which ticks while the
 * agent is at work and stands at a story's own moment in front of a
 * camera; null outside a chat screen.
 */
internal val LocalElapsedClock = staticCompositionLocalOf<ElapsedClock?> { null }

/**
 * Milliseconds since the epoch, once a second while it is drawn: the chat
 * screen's clock where there is one; otherwise this device's, and zero in
 * front of a camera, where a time would differ from shot to shot.
 */
@Composable
internal fun tickingNowMs(): Long {
    LocalElapsedClock.current?.let { return it.nowMs() }
    val still = LocalAmuxPhotographed.current
    val now by produceState(initialValue = if (still) 0L else System.currentTimeMillis(), still) {
        if (still) return@produceState
        while (true) {
            value = System.currentTimeMillis()
            delay(1_000L)
        }
    }
    return now
}

/** How long the step that began at [sinceMs] has run, a second at a time. */
@Composable
internal fun liveTime(sinceMs: Long): String {
    val now = tickingNowMs()
    if (now <= 0L || sinceMs <= 0L) return ""
    return ChatWords.duration(((now - sinceMs).coerceAtLeast(0L) / 1_000L) * 1_000L)
}

/**
 * The feed's last word on the agent itself. While it works and is not
 * running a step of its own: "Thinking", "Working  12s", "2 background jobs
 * running", beside the working dot in the glyph column the rows above keep
 * (a running step pulses on its own row instead). Once it failed: why,
 * beside a failure mark, since the composer under a stopped agent is the
 * ordinary one and says nothing of it.
 */
@Composable
internal fun FeedEndLine(activity: Activity?, ended: String?, subagents: GroupState) {
    val now = tickingNowMs()
    val parts = activity?.let { remember(it, now, subagents) { ChatWords.activityRow(it, now, subagents) } }
    FeedEndLine(parts, ended)
}

/** The same, for what the core says the agent does. */
@Composable
internal fun FeedEndLine(notice: ActivityNotice?, ended: String?) {
    val now = tickingNowMs()
    FeedEndLine(notice?.let { remember(it, now) { ChatWords.activityNotice(it, now) } }, ended)
}

@Composable
private fun FeedEndLine(parts: ActivityParts?, ended: String?) {
    val colors = AmuxTheme.colors
    val typography = AmuxTheme.typography
    if (parts != null) {
        val spoken = listOfNotNull(parts.words, parts.subject, parts.time).joinToString(", ")
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .padding(bottom = Space.s)
                .semantics(mergeDescendants = true) { contentDescription = spoken }
                .testTag(ChatComposerTags.ACTIVITY),
            horizontalArrangement = Arrangement.spacedBy(RowGridMetrics.GlyphGap),
        ) {
            Box(
                modifier = Modifier.size(RowGridMetrics.GlyphCell).onLowercaseMiddle(this),
                contentAlignment = Alignment.Center,
            ) {
                WorkingDot()
            }
            Text(
                text = buildAnnotatedString {
                    append(parts.words)
                    parts.subject?.let {
                        withStyle(typography.monoSmall.toSpanStyle()) { append("  $it") }
                    }
                    parts.time?.let {
                        withStyle(typography.caption.toSpanStyle().copy(color = colors.inkFaint)) { append("  $it") }
                    }
                },
                style = typography.detail,
                color = colors.inkMuted,
                modifier = Modifier.marksLowercaseMiddle(typography.detail).alignBy(LowercaseMiddle),
            )
        }
    } else if (ended != null) {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .padding(bottom = Space.s)
                .semantics(mergeDescendants = true) { contentDescription = ended }
                .testTag(ChatComposerTags.EXITED_HEAD),
            horizontalArrangement = Arrangement.spacedBy(RowGridMetrics.GlyphGap),
        ) {
            Box(
                modifier = Modifier.size(RowGridMetrics.GlyphCell).onLowercaseMiddle(this),
                contentAlignment = Alignment.Center,
            ) {
                Icon(
                    icon = AmuxIcon.CircleAlert,
                    contentDescription = null,
                    tint = colors.removed,
                    modifier = Modifier.size(IconSize.Small),
                )
            }
            Text(
                text = ended,
                style = typography.detail,
                color = colors.inkMuted,
                modifier = Modifier.marksLowercaseMiddle(typography.detail).alignBy(LowercaseMiddle),
            )
        }
    }
}
