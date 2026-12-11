package sh.amux.testsupport

import java.time.Instant
import java.time.ZoneId
import sh.amux.uistate.AgentKey
import sh.amux.uiview.AccountActivity
import sh.amux.uiview.AccountOn
import sh.amux.uiview.ActivityBar
import sh.amux.uiview.ActivityRange
import sh.amux.uiview.ActivitySummary
import sh.amux.uiview.ActivityView
import sh.amux.uiview.AgentUse
import sh.amux.uiview.LimitStanding
import sh.amux.uiview.LimitView
import sh.amux.uiview.ModelUse
import sh.amux.uiview.PaceView
import sh.amux.uiview.ProviderPart
import sh.amux.uiview.Repository
import sh.amux.uiview.RepositoryUse
import sh.amux.uiview.ResetView
import sh.amux.uiview.UsageAccount
import sh.amux.uiview.UsageRing
import sh.amux.uiview.UsageView
import sh.amux.uiview.UsedView
import sh.amux.wire.ByteKey
import sh.amux.words.UsagePage

/**
 * Accounts and activity for the screens that draw usage: the Apple
 * catalogues' own (`UsageFixtures.swift`), value for value, so the pictures
 * compare one to one.
 */
object UsageFixtures {
    const val NOW_MS: Long = CatalogFixtures.NOW_MS

    val CLAUDE = key(1)
    val CODEX = key(2)
    val ANTIGRAVITY = key(3)
    val API_KEY = key(4)
    val BEDROCK = key(5)
    private val desk = ByteKey(ByteArray(16) { 1 })

    private fun key(id: Int) = ByteKey(byteArrayOf(id.toByte()))
    private fun after(minutes: Long): Long = NOW_MS + minutes * 60_000L

    // Accounts

    private val claude = account(
        CLAUDE, "claude", "Claude", plan = "Max",
        limits = listOf(
            limit(300, left = 71, resets = 96, even = 32),
            limit(10_080, left = 46, resets = 3_240, even = 32),
            limit(10_080, scope = "Opus", left = 58, resets = 3_240, even = 32),
        ),
        tightest = 1, tokens = 212_000_000,
    )

    private val codex = account(
        CODEX, "codex", "Codex", plan = "Pro",
        limits = listOf(
            limit(300, left = 34, resets = 110, even = 37, empties = 62),
            limit(10_080, left = 9, standing = LimitStanding.NEARLY_OUT, resets = 2_410, even = 24, empties = 780),
        ),
        tightest = 1, tokens = 96_000_000,
        resets = listOf(
            ResetView(id = "first", kind = "Full reset (Weekly + 5 hr)", expiresAtMs = after(12 * 1_440)),
            ResetView(id = "second", kind = "Full reset (Weekly + 5 hr)", expiresAtMs = after(26 * 1_440)),
        ),
    )

    private val antigravity = account(
        ANTIGRAVITY, "antigravity", "Antigravity", plan = "Google AI Pro",
        limits = listOf(limit(300, left = 100), limit(10_080, left = 88, resets = 7_900, even = 78)),
        tightest = 1, tokens = 4_000_000,
    )

    private val apiKey = account(
        API_KEY, "claude", "Claude", plan = "API key", on = AccountOn.Device("build-box"), tokens = 31_000_000,
    )

    private val bedrock = account(
        BEDROCK, "codex", "Codex", plan = "Amazon Bedrock", on = AccountOn.ThisDevice, tokens = 9_000_000,
    )

    /** Codex's week nearly out, with two resets to redeem. */
    val nearlyOut = UsageView(
        ring = UsageRing(account = 1u, leftPercent = 9u, nextLeftPercent = 34u, standing = LimitStanding.NEARLY_OUT),
        accounts = listOf(claude, codex, antigravity, apiKey),
        activityMark = 1uL,
    )

    /** Claude's five hours used up, so it refuses work until they reset. */
    val blocked = UsageView(
        ring = UsageRing(account = 0u, leftPercent = 0u, nextLeftPercent = 46u, standing = LimitStanding.BLOCKED),
        accounts = listOf(
            claude.copy(
                limits = listOf(limit(300, left = 0, standing = LimitStanding.BLOCKED, resets = 47)) + claude.limits.drop(1),
                tightest = 0u,
            ),
            antigravity,
        ),
        activityMark = 1uL,
    )

    /** Everyone well within their limits. */
    val fine = UsageView(
        ring = UsageRing(account = 0u, leftPercent = 46u, nextLeftPercent = 58u, standing = LimitStanding.FINE),
        accounts = listOf(claude, antigravity),
        activityMark = 1uL,
    )

    /** Paid by use alone, so there is no level to show. */
    val noLimits = UsageView(ring = null, accounts = listOf(apiKey, bedrock), activityMark = 1uL)

    fun page(
        usage: UsageView,
        range: ActivityRange = ActivityRange.WEEK,
        missing: List<String> = emptyList(),
    ): UsagePage =
        UsagePage(usage = usage, range = range, activity = activity(usage, range, missing), nowMs = NOW_MS)

    private fun account(
        key: ByteKey,
        provider: String,
        name: String,
        plan: String,
        on: AccountOn = AccountOn.AnyDevice,
        limits: List<LimitView> = emptyList(),
        tightest: Int? = null,
        resets: List<ResetView> = emptyList(),
        tokens: Long,
    ) = UsageAccount(
        key = key, provider = provider, providerName = name,
        email = if (on == AccountOn.AnyDevice) "ada@example.com" else "",
        plan = plan, on = on, signedIn = true, limits = limits, tightest = tightest?.toUInt(),
        readAtMs = after(-2), resets = resets, redeemOn = desk, tokens7d = tokens.toULong(),
    )

    private fun limit(
        minutes: Int,
        scope: String = "",
        left: Int,
        standing: LimitStanding = LimitStanding.FINE,
        resets: Long? = null,
        even: Int? = null,
        empties: Long? = null,
    ) = LimitView(
        minutes = minutes.toUInt(), scope = scope, leftPercent = left.toUByte(), standing = standing,
        resetsAtMs = resets?.let(::after),
        pace = even?.let { PaceView(evenLeftPercent = it.toUByte(), emptiesAtMs = empties?.let(::after)) },
    )

    // Activity

    /** One agent's work, which every way the page folds it adds up from. */
    private class Work(
        val account: ByteKey,
        val provider: String,
        val model: String,
        val repository: Repository,
        val agent: String,
        val device: String? = null,
        val deleted: Boolean = false,
        /** Dollars a million tokens, all in; null for a model with no price. */
        val price: Double?,
        /** Millions of tokens in each bar, over and over. */
        val shape: List<Int>,
    )

    private fun repository(name: String, mark: String, colour: UInt) =
        Repository(key = "github.com/ada/$name", name = name, mark = mark, tint = 0u, colour = colour)

    private val amux = repository("amux", "am", 0x4F6BD8u)
    private val infra = repository("infra", "in", 0x2E8B74u)
    private val site = repository("site", "si", 0xB4508Cu)

    private val everyone = listOf(
        Work(
            CLAUDE, "claude", "Opus 5.5", amux, "Retry the relay handshake", price = 1.4,
            shape = listOf(21, 34, 12, 4, 41, 38, 26),
        ),
        Work(
            CLAUDE, "claude", "Haiku 5.5", site, "Rewrite the pricing page", price = 0.2,
            shape = listOf(3, 5, 2, 0, 8, 9, 6),
        ),
        Work(
            CODEX, "codex", "GPT-6.2 Sol", amux, "Split the scheduler", price = 1.1,
            shape = listOf(9, 14, 0, 0, 19, 23, 11),
        ),
        Work(
            CODEX, "codex", "GPT Reserve", infra, "Rotate the certificates", device = "build-box", deleted = true,
            price = null, shape = listOf(4, 0, 0, 0, 7, 6, 3),
        ),
        Work(
            ANTIGRAVITY, "antigravity", "Gemini 3.5 Pro", site, "Check the copy", price = 0.8,
            shape = listOf(0, 1, 0, 0, 2, 1, 0),
        ),
        Work(
            API_KEY, "claude", "Sonnet 5.5", infra, "Nightly triage", device = "build-box", price = 0.6,
            shape = listOf(4, 5, 4, 4, 5, 5, 4),
        ),
        Work(
            BEDROCK, "codex", "openai.gpt-6", infra, "Tidy the alerts", price = null,
            shape = listOf(1, 2, 0, 0, 2, 3, 1),
        ),
    )

    private fun starts(range: ActivityRange): List<Long> {
        val zone = ZoneId.systemDefault()
        val today = Instant.ofEpochMilli(NOW_MS).atZone(zone).toLocalDate().atStartOfDay(zone)
        val starts = when (range) {
            ActivityRange.TODAY -> (0L..23L).map(today::plusHours)
            ActivityRange.WEEK -> (-6L..0L).map(today::plusDays)
            ActivityRange.MONTH -> (-29L..0L).map(today::plusDays)
        }
        return starts.map { it.toInstant().toEpochMilli() }
    }

    private fun summary(work: List<Work>, range: ActivityRange): ActivitySummary {
        val starts = starts(range)
        fun millions(work: Work, bar: Int): Double = when (range) {
            // Work from eight until the hour it is.
            ActivityRange.TODAY ->
                if (bar < 8 || starts[bar] > NOW_MS) 0.0 else work.shape[bar % work.shape.size] / 7.0
            else -> work.shape[(bar + 35 - starts.size) % work.shape.size].toDouble()
        }
        fun used(work: List<Work>, bars: IntRange): UsedView {
            val each = work.map { it.price to bars.sumOf { bar -> millions(it, bar) } }.filter { it.second > 0 }
            val tokens = each.sumOf { it.second } * 1e6
            val priced = each.filter { it.first != null }
            return UsedView(
                tokens = tokens.toLong().toULong(),
                outputTokens = (tokens * 0.012).toLong().toULong(),
                cachedPercent = if (tokens > 0) 91u else null,
                costMicros = priced.takeIf { it.isNotEmpty() }
                    ?.sumOf { (price, millions) -> price!! * millions * 1e6 }?.toLong()?.toULong(),
                unpriced = priced.size < each.size,
                workMs = (tokens * 0.36).toLong().toULong(),
            )
        }
        fun parts(bars: IntRange) = listOf(
            Triple("claude", "Claude", 0xD97757u),
            Triple("codex", "Codex", 0x338CF0u),
            Triple("antigravity", "Antigravity", 0x00A380u),
        ).map { (id, name, colour) ->
            ProviderPart(
                provider = id, providerName = name, colour = colour,
                used = used(work.filter { it.provider == id }, bars),
            )
        }.filter { it.used.tokens > 0uL }
        val whole = starts.indices
        return ActivitySummary(
            used = used(work, whole),
            bars = starts.mapIndexed { index, start -> ActivityBar(startsAtMs = start, parts = parts(index..index)) },
            providers = parts(whole),
            models = work.map { ModelUse(provider = it.provider, name = it.model, used = used(listOf(it), whole)) }
                .sortedByDescending { it.used.tokens },
            repositories = work.groupBy { it.repository }
                .map { (of, by) -> RepositoryUse(repository = of, agents = by.size.toUInt(), used = used(by, whole)) }
                .sortedByDescending { it.used.tokens },
            agents = work.mapIndexed { index, by ->
                AgentUse(
                    agent = AgentKey(host = desk, agent = ByteKey(byteArrayOf(index.toByte()))),
                    provider = by.provider, name = by.agent, repository = by.repository, device = by.device,
                    deleted = by.deleted, used = used(listOf(by), whole),
                )
            }.sortedByDescending { it.used.tokens },
        )
    }

    fun activity(
        usage: UsageView,
        range: ActivityRange = ActivityRange.WEEK,
        missing: List<String> = emptyList(),
    ): ActivityView {
        val keys = usage.accounts.map { it.key }
        val work = everyone.filter { it.account in keys }
        return ActivityView(
            range = range,
            all = summary(work, range),
            accounts = keys.map { key ->
                AccountActivity(key = key, activity = summary(work.filter { it.account == key }, range))
            },
            devices = 3u,
            missing = missing,
        )
    }
}
