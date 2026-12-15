package sh.amux.words

import java.time.Instant
import java.time.ZoneOffset
import java.util.Locale
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test
import sh.amux.appcore.ActivityBar
import sh.amux.appcore.ActivityRange
import sh.amux.appcore.ActivitySummary
import sh.amux.appcore.ActivityView
import sh.amux.appcore.LimitStanding
import sh.amux.appcore.LimitView
import sh.amux.appcore.PaceView
import sh.amux.appcore.ProviderPart
import sh.amux.appcore.UsedView

class UsageWordsTest {
    /** A Thursday. */
    private val now = Instant.parse("2026-12-10T16:05:00Z").toEpochMilli()
    private val minute = 60_000L

    private fun limit(minutes: Int, scope: String = "", resets: Long? = null, empties: Long? = null) = LimitView(
        minutes = minutes.toUInt(), scope = scope, leftPercent = 29u, standing = LimitStanding.FINE,
        resetsAtMs = resets?.let { now + it * minute },
        pace = empties?.let { PaceView(evenLeftPercent = 37u, emptiesAtMs = now + it * minute) },
    )

    private fun used(tokens: Long, micros: Long? = null, unpriced: Boolean = false) = UsedView(
        tokens = tokens.toULong(), outputTokens = 0uL, costMicros = micros?.toULong(), unpriced = unpriced, workMs = 0uL,
    )

    @Test
    fun aWindowIsNamedByItsLengthAndTheModelsItHolds() {
        assertEquals("5-hour", UsageWords.window(limit(300)))
        assertEquals("Weekly", UsageWords.window(limit(10_080)))
        assertEquals("Opus weekly", UsageWords.window(limit(10_080, scope = "Opus")))
        assertEquals("Opus", UsageWords.window(limit(0, scope = "Opus")))
        assertEquals("30-day", UsageWords.window(limit(43_200)))
    }

    @Test
    fun aResetIsSaidByTheClockThenTheDayThenTheDate() {
        fun resets(minutes: Long) = UsageWords.resets(limit(300, resets = minutes), now, ZoneOffset.UTC, Locale.UK)
        assertEquals("Resets 17:05", resets(60))
        assertEquals("Resets 02:05", resets(600))
        assertEquals("Resets Sat 16:05", resets(2 * 1_440))
        assertEquals("Resets 20 Dec", resets(10 * 1_440))
        assertNull(UsageWords.resets(limit(300), now))
    }

    @Test
    fun paceIsSaidOnlyWhenTheWindowEmptiesBeforeItResets() {
        assertEquals(
            "Empty around 17:05 at this pace, 50 min before it resets",
            UsageWords.pace(limit(300, resets = 110, empties = 60), now, ZoneOffset.UTC, Locale.UK),
        )
        assertNull(UsageWords.pace(limit(300, resets = 110), now))
    }

    @Test
    fun nothingUsedIsSaidOnlyWhenADeviceAnswered() {
        fun said(vararg missing: String) = UsageWords.nothingUsed(
            ActivityView(
                range = ActivityRange.WEEK,
                all = ActivitySummary(used(0), emptyList(), emptyList(), emptyList(), emptyList(), emptyList()),
                accounts = emptyList(),
                devices = 2u,
                missing = missing.toList(),
            ),
        )
        assertEquals("Nothing used in the last 7 days", said("desk"))
        assertEquals("None of your devices answered", said("desk", "studio"))
    }

    @Test
    fun timeWorkedNamesOnlyTheUnitsItHas() {
        assertEquals(
            listOf("0 m", "<1 m", "12 m", "1 h", "31 h 12 m"),
            listOf(0uL, 20_000uL, 720_000uL, 3_600_000uL, 112_320_000uL).map(UsageWords::working),
        )
    }

    @Test
    fun countsAreShort() {
        val counts = listOf(940L, 12_300L, 999_600L, 4_120_000L, 348_000_000L, 1_230_000_000L)
        assertEquals(
            listOf("940", "12K", "1M", "4.1M", "348M", "1.2B"),
            counts.map { UsageWords.tokens(it.toULong(), Locale.UK) },
        )
    }

    @Test
    fun aModelWithNoPriceIsNeverWorthNothing() {
        assertEquals("$3.20", UsageWords.cost(used(1, micros = 3_200_000), Locale.UK))
        assertEquals("$412", UsageWords.cost(used(1, micros = 411_700_000), Locale.UK))
        assertEquals("<$0.01", UsageWords.cost(used(1, micros = 900), Locale.UK))
        assertEquals("Not priced", UsageWords.cost(used(1, unpriced = true), Locale.UK))
        assertEquals("—", UsageWords.cost(used(0), Locale.UK))
        assertEquals("Some isn’t priced", UsageWords.costNote(used(1, micros = 1, unpriced = true)))
        assertNull(UsageWords.costNote(used(1, unpriced = true)))
    }

    @Test
    fun theAxisEndsOnARoundStepAtOrAboveTheTallestBar() {
        fun part(provider: String, millions: Long) =
            ProviderPart(provider = provider, providerName = provider, colour = 0u, used = used(millions * 1_000_000))
        val midnight = Instant.parse("2026-12-10T00:00:00Z").toEpochMilli()
        val summary = ActivitySummary(
            used = used(150_000_000),
            bars = listOf(
                ActivityBar(startsAtMs = midnight - 1_440 * minute, parts = listOf(part("claude", 60), part("codex", 27))),
                ActivityBar(startsAtMs = midnight, parts = listOf(part("claude", 63), part("codex", 0))),
            ),
            providers = listOf(part("claude", 123), part("codex", 27)),
            models = emptyList(), repositories = emptyList(), agents = emptyList(),
        )
        val chart = UsageChart.of(summary, ActivityRange.WEEK, ZoneOffset.UTC, Locale.UK)
        assertEquals(listOf("0", "25M", "50M", "75M", "100M"), chart.ticks.map { it.label })
        assertEquals(listOf("Wed 9", "Thu 10"), chart.bars.map { it.label })
        assertEquals(listOf(0.6f, 0.27f), chart.bars[0].parts.map { it.share })
        assertEquals("a provider with nothing in a bar has no part in it", 1, chart.bars[1].parts.size)
        assertEquals("Wed 9 Dec: 87M tokens. claude 60M, codex 27M", UsageWords.bar(chart.bars[0]))
    }
}
