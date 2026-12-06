package sh.amux.features

import androidx.compose.animation.core.FastOutSlowInEasing
import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.ErrorOutline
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
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.delay
import sh.amux.design.AmuxTheme
import sh.amux.design.IconSize
import sh.amux.design.LocalAmuxPhotographed
import sh.amux.design.Motion
import sh.amux.design.Space
import sh.amux.uistate.Activity
import sh.amux.uiview.GroupState
import sh.amux.words.ChatWords

/**
 * The step running now, provided to the row that is it: the row's own line
 * draws the working dot for its glyph, its subject in full ink and its time
 * counting up where its facts were. Null everywhere else.
 */
internal val LocalLiveStep = compositionLocalOf<Activity?> { null }

/**
 * The dot that says something is running: an ink dot whose opacity eases
 * between full and a third. Drawn still in front of a camera and for a
 * reader who asked for less motion. The Mac and the iPhone draw the same.
 */
@Composable
internal fun WorkingDot(modifier: Modifier = Modifier, ink: Color = AmuxTheme.colors.inkMuted) {
    val still = Motion.isReducedMotion()
    // The animated value is read only in the draw layer, so a pulse redraws
    // the dot and recomposes nothing around it.
    val alpha = if (still) {
        null
    } else {
        rememberInfiniteTransition(label = "workingDot").animateFloat(
            initialValue = 1f,
            targetValue = 0.35f,
            animationSpec = infiniteRepeatable(
                animation = tween(durationMillis = 850, easing = FastOutSlowInEasing),
                repeatMode = RepeatMode.Reverse,
            ),
            label = "workingDotAlpha",
        )
    }
    Canvas(
        modifier = modifier
            .size(WorkingDotSide)
            .graphicsLayer { this.alpha = alpha?.value ?: 1f },
    ) {
        drawCircle(color = ink)
    }
}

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

/** How long [live] has run, a second at a time. */
@Composable
internal fun liveTime(live: Activity): String {
    val now = tickingNowMs()
    if (now <= 0L || live.sinceMs <= 0L) return ""
    return ChatWords.duration(((now - live.sinceMs).coerceAtLeast(0L) / 1_000L) * 1_000L)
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
    val colors = AmuxTheme.colors
    val typography = AmuxTheme.typography
    if (activity != null) {
        val now = tickingNowMs()
        val parts = remember(activity, now, subagents) { ChatWords.activityRow(activity, now, subagents) }
        val spoken = listOfNotNull(parts.words, parts.subject, parts.time).joinToString(", ")
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .padding(bottom = Space.s)
                .semantics(mergeDescendants = true) { contentDescription = spoken }
                .testTag(ChatComposerTags.ACTIVITY),
            horizontalArrangement = Arrangement.spacedBy(RowGridMetrics.GlyphGap),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Box(modifier = Modifier.size(RowGridMetrics.GlyphCell), contentAlignment = Alignment.Center) {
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
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Box(modifier = Modifier.size(RowGridMetrics.GlyphCell), contentAlignment = Alignment.Center) {
                Icon(
                    imageVector = Icons.Outlined.ErrorOutline,
                    contentDescription = null,
                    tint = colors.removed,
                    modifier = Modifier.size(IconSize.Small),
                )
            }
            Text(text = ended, style = typography.detail, color = colors.inkMuted)
        }
    }
}
