package sh.amux.words

import java.time.Instant
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.time.format.FormatStyle
import java.util.Locale
import kotlin.math.ceil
import kotlin.math.floor
import kotlin.math.log10
import kotlin.math.pow
import sh.amux.appcore.ActivityRange
import sh.amux.appcore.ActivitySummary
import sh.amux.appcore.ProviderPart

/**
 * The Usage page's chart of tokens laid out for any size: what each bar's
 * parts come to against the axis, and what the axis and the bars say. A
 * renderer only scales it.
 */
data class UsageChart(
    val bars: List<Bar>,
    val ticks: List<Tick>,
    /**
     * Each provider in it, in the order their parts are stacked, with its
     * tokens over the whole range.
     */
    val legend: List<Part>,
) {
    data class Part(
        val provider: String,
        val name: String,
        /** sRGB `0xRRGGBB`. */
        val colour: UInt,
        /** How much of the axis it takes, 0 to 1. */
        val share: Float,
        val tokens: String,
    )

    data class Bar(
        /** Bottom first. */
        val parts: List<Part>,
        /** Under the bar; null where there is no room for every bar's. */
        val label: String?,
        val title: String,
        val tokens: String,
    )

    data class Tick(val share: Float, val label: String)

    companion object {
        fun of(
            activity: ActivitySummary,
            range: ActivityRange,
            zone: ZoneId = ZoneId.systemDefault(),
            locale: Locale = Locale.getDefault(),
        ): UsageChart {
            val totals = activity.bars.map { bar -> bar.parts.sumOf { it.used.tokens } }
            val tallest = (totals.maxOrNull() ?: 0uL).toDouble()
            val step = step(tallest)
            val count = if (tallest > 0) ceil(tallest / step - 1e-9).toInt() else 0
            val top = step * count.coerceAtLeast(1)
            fun part(part: ProviderPart) = Part(
                provider = part.provider,
                name = part.providerName,
                colour = part.colour,
                share = (part.used.tokens.toDouble() / top).toFloat(),
                tokens = UsageWords.tokens(part.used.tokens, locale),
            )
            return UsageChart(
                bars = activity.bars.mapIndexed { index, bar ->
                    val starts = Instant.ofEpochMilli(bar.startsAtMs).atZone(zone)
                    fun said(pattern: String) = DateTimeFormatter.ofPattern(pattern, locale).format(starts)
                    val clock = DateTimeFormatter.ofLocalizedTime(FormatStyle.SHORT).withLocale(locale).format(starts)
                    Bar(
                        parts = bar.parts.filter { it.used.tokens > 0uL }.map(::part),
                        label = when (range) {
                            ActivityRange.TODAY -> clock.takeIf { index % 6 == 0 }
                            ActivityRange.WEEK -> said("EEE d")
                            // Counted back from today, so the last bar always has its date.
                            ActivityRange.MONTH -> said("d MMM").takeIf { (activity.bars.size - 1 - index) % 7 == 0 }
                        },
                        title = if (range == ActivityRange.TODAY) clock else said("EEE d MMM"),
                        tokens = UsageWords.tokens(totals[index], locale),
                    )
                },
                ticks = (0..count).map { at ->
                    Tick(share = (step * at / top).toFloat(), label = UsageWords.short(step * at, locale))
                },
                legend = activity.providers.filter { it.used.tokens > 0uL }.map(::part),
            )
        }

        /** A round step that puts the tallest bar about four steps up. */
        internal fun step(tallest: Double): Double {
            if (tallest <= 0) return 1.0
            val rough = tallest / 4
            val magnitude = 10.0.pow(floor(log10(rough)))
            return magnitude * (listOf(1.0, 2.0, 2.5, 5.0).firstOrNull { it * magnitude >= rough } ?: 10.0)
        }
    }
}
