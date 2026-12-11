package sh.amux.features

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.size
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import sh.amux.design.AmuxIcon
import sh.amux.design.AmuxTheme
import sh.amux.design.Icon
import sh.amux.design.Ramp
import sh.amux.design.Space
import sh.amux.uiview.LimitStanding
import sh.amux.uiview.LimitView
import sh.amux.uiview.UsageRing
import sh.amux.words.UsageWords

/**
 * The colours a limit takes as it runs out. They are the one use of yellow: a
 * limit nearly out is worth a look and nothing is waiting on the person yet,
 * which is what the accent would say.
 */
internal object LimitInk {
    /**
     * Yellow light enough to read as yellow is too light for words on a light
     * ground, so the words take a darker one.
     */
    private val words = Ramp(light = 0x9A6700, dark = 0xF5B83D)
    private val fill = Ramp(light = 0xE0A20B, dark = 0xF5B83D)

    @Composable
    fun level(standing: LimitStanding): Color = when (standing) {
        LimitStanding.FINE -> AmuxTheme.colors.inkMuted
        LimitStanding.NEARLY_OUT -> fill.color(AmuxTheme.appearance)
        LimitStanding.BLOCKED -> AmuxTheme.colors.removed
    }

    @Composable
    fun words(standing: LimitStanding): Color = when (standing) {
        LimitStanding.FINE -> AmuxTheme.colors.ink
        LimitStanding.NEARLY_OUT -> words.color(AmuxTheme.appearance)
        LimitStanding.BLOCKED -> AmuxTheme.colors.removed
    }
}

/**
 * How much is left of the account nearest its limit, as one ring: the solid
 * arc is its tightest window, the faint one behind it the next tightest. It
 * empties clockwise, as a timer does.
 *
 * With no limits to show, which is as ordinary as having them, it is a plain
 * dial of the same size, which claims no level. Whoever draws it says what it
 * shows to TalkBack.
 */
@Composable
internal fun UsageGlyph(ring: UsageRing?, modifier: Modifier = Modifier, size: Dp = 24.dp) {
    val ink = AmuxTheme.colors.inkMuted
    if (ring == null) {
        Icon(icon = AmuxIcon.Usage, contentDescription = null, tint = ink, modifier = modifier.size(size))
        return
    }
    val level = if (ring.standing == LimitStanding.FINE) ink else LimitInk.level(ring.standing)
    Canvas(modifier.size(size)) {
        val width = this.size.width * 0.14f
        val inset = width / 2 + this.size.width * 0.1f
        fun arc(percent: Float, color: Color) {
            val sweep = 360f * percent.coerceIn(0f, 100f) / 100f
            drawArc(
                color = color,
                startAngle = 270f - sweep,
                sweepAngle = sweep,
                useCenter = false,
                topLeft = Offset(inset, inset),
                size = Size(this.size.width - inset * 2, this.size.height - inset * 2),
                style = Stroke(width),
            )
        }
        if (ring.standing == LimitStanding.BLOCKED) {
            // Nothing is left to draw an arc of, so the empty ring itself
            // says it.
            arc(100f, level)
        } else {
            arc(100f, ink.copy(alpha = 0.22f))
            ring.nextLeftPercent?.let { arc(it.toFloat(), ink.copy(alpha = 0.4f)) }
            arc(ring.leftPercent.toFloat(), level)
        }
    }
}

/**
 * What is left of one window, filled from the left, with a tick where it would
 * stand had it been used evenly since it started: a fill short of the tick is
 * being used faster than it lasts.
 */
@Composable
internal fun LimitMeter(limit: LimitView, modifier: Modifier = Modifier) {
    val colors = AmuxTheme.colors
    val level = LimitInk.level(limit.standing)
    val track = if (limit.standing == LimitStanding.BLOCKED) level.copy(alpha = 0.35f) else colors.ink.copy(alpha = 0.1f)
    Canvas(modifier.fillMaxWidth().height(MeterHeight + TickReach * 2)) {
        val height = MeterHeight.toPx()
        fun bar(width: Float, color: Color) = pill(0f, TickReach.toPx(), width, height, color)
        bar(size.width, track)
        if (limit.leftPercent > 0u) {
            bar(maxOf(height, size.width * limit.leftPercent.toInt() / 100f), level)
        }
        limit.pace?.let { pace ->
            val tick = 2.dp.toPx()
            val at = size.width * pace.evenLeftPercent.toInt() / 100f - tick / 2
            pill(at.coerceIn(0f, size.width - tick), 0f, tick, size.height, colors.ink)
        }
    }
}

private fun DrawScope.pill(x: Float, y: Float, width: Float, height: Float, color: Color) {
    val radius = minOf(width, height) / 2
    drawRoundRect(color, Offset(x, y), Size(width, height), CornerRadius(radius, radius))
}

private val MeterHeight = 6.dp
private val TickReach = 3.dp

/**
 * One window: its name, what is left of it, and when it starts again or runs
 * out first.
 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
internal fun LimitLine(limit: LimitView, nowMs: Long, modifier: Modifier = Modifier) {
    val colors = AmuxTheme.colors
    val type = AmuxTheme.typography
    Column(
        modifier = modifier
            .fillMaxWidth()
            .semantics(mergeDescendants = true) {},
        verticalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        // The reset drops under the name once the reader's text is too large
        // for one line.
        FlowRow(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.SpaceBetween,
            itemVerticalAlignment = Alignment.CenterVertically,
        ) {
            Text(text = UsageWords.window(limit), style = type.body, color = colors.ink, maxLines = 1)
            FlowRow(
                horizontalArrangement = Arrangement.spacedBy(Space.s),
                itemVerticalAlignment = Alignment.CenterVertically,
            ) {
                UsageWords.resets(limit, nowMs)?.let {
                    Text(text = it, style = type.caption, color = colors.inkMuted, maxLines = 1)
                }
                Text(
                    text = UsageWords.left(limit),
                    style = type.body.tabular,
                    color = LimitInk.words(limit.standing),
                    maxLines = 1,
                )
            }
        }
        LimitMeter(limit)
        UsageWords.pace(limit, nowMs)?.let {
            Text(text = it, style = type.caption, color = colors.inkMuted)
        }
    }
}
