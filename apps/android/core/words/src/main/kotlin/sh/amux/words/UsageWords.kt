package sh.amux.words

import java.text.NumberFormat
import java.time.Instant
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.time.format.FormatStyle
import java.util.Locale
import kotlin.math.roundToLong
import sh.amux.uiview.AccountOn
import sh.amux.uiview.ActivityRange
import sh.amux.uiview.ActivityView
import sh.amux.uiview.AgentUse
import sh.amux.uiview.LimitStanding
import sh.amux.uiview.LimitView
import sh.amux.uiview.ResetRedeemed
import sh.amux.uiview.ResetView
import sh.amux.uiview.UsageAccount
import sh.amux.uiview.UsageView
import sh.amux.uiview.UsedView

/** The window with least left. */
val UsageAccount.tightestLimit: LimitView?
    get() = tightest?.let { limits.getOrNull(it.toInt()) }

/**
 * How the app words what is left of a provider's subscription and what the
 * agents used: the same words as the other apps.
 */
object UsageWords {
    private const val MINUTE = 60_000L
    private const val HOUR = 60 * MINUTE
    private const val DAY = 24 * HOUR

    // Limits

    /** `"5-hour"`, `"Weekly"`, `"Opus weekly"`. */
    fun window(limit: LimitView): String {
        val length = length(limit.minutes.toInt())
        return when {
            limit.scope.isEmpty() -> length
            limit.minutes == 0u -> limit.scope
            else -> "${limit.scope} ${length.lowercase()}"
        }
    }

    private fun length(minutes: Int): String = when {
        minutes == 0 -> "Limit"
        minutes == 1_440 -> "Daily"
        minutes == 10_080 -> "Weekly"
        minutes % 1_440 == 0 -> "${minutes / 1_440}-day"
        minutes % 60 == 0 -> "${minutes / 60}-hour"
        else -> "$minutes-minute"
    }

    /** `"29% left"`, or `"Used up"` while the provider refuses work. */
    fun left(limit: LimitView): String =
        if (limit.standing == LimitStanding.BLOCKED) "Used up" else "${limit.leftPercent}% left"

    /** `"Resets Sat 15:00"`; null for a window that has not started. */
    fun resets(
        limit: LimitView,
        nowMs: Long,
        zone: ZoneId = ZoneId.systemDefault(),
        locale: Locale = Locale.getDefault(),
    ): String? = limit.resetsAtMs?.let { "Resets ${moment(it, nowMs, zone, locale)}" }

    /**
     * `"Empty around 16:10 at this pace, 50 min before it resets"`; null when
     * it lasts until then.
     */
    fun pace(
        limit: LimitView,
        nowMs: Long,
        zone: ZoneId = ZoneId.systemDefault(),
        locale: Locale = Locale.getDefault(),
    ): String? {
        val empties = limit.pace?.emptiesAtMs ?: return null
        val resets = limit.resetsAtMs ?: return null
        val at = moment(empties, nowMs, zone, locale)
        return "Empty around $at at this pace, ${span(resets - empties)} before it resets"
    }

    /**
     * The clock within half a day, which leaves no doubt which day's; the
     * weekday with it this week, the date later on.
     */
    fun moment(
        atMs: Long,
        nowMs: Long,
        zone: ZoneId = ZoneId.systemDefault(),
        locale: Locale = Locale.getDefault(),
    ): String {
        val at = Instant.ofEpochMilli(atMs).atZone(zone)
        val now = Instant.ofEpochMilli(nowMs).atZone(zone)
        val clock = DateTimeFormatter.ofLocalizedTime(FormatStyle.SHORT).withLocale(locale).format(at)
        return when {
            atMs - nowMs < 12 * HOUR || at.toLocalDate() == now.toLocalDate() -> clock
            atMs - nowMs < 7 * DAY -> "${DateTimeFormatter.ofPattern("EEE", locale).format(at)} $clock"
            else -> DateTimeFormatter.ofPattern("d MMM", locale).format(at)
        }
    }

    /** `"50 min"`, `"3 hours"`, `"2 days"`: the nearest of the largest unit that fits. */
    internal fun span(ms: Long): String {
        fun nearest(unit: Long) = (ms.toDouble() / unit).roundToLong()
        return when {
            ms < 90 * MINUTE -> "${nearest(MINUTE).coerceAtLeast(1)} min"
            ms < 36 * HOUR -> "${nearest(HOUR)} hours"
            else -> "${nearest(DAY)} days"
        }
    }

    /** `"Updated 2 min ago"`. */
    fun updated(account: UsageAccount, nowMs: Long): String? = account.readAtMs?.let { read ->
        if (nowMs - read < MINUTE) "Updated just now" else "Updated ${span(nowMs - read)} ago"
    }

    // Accounts

    /**
     * Who the account is: its email, with its workspace where another has the
     * same one; else the device it is on.
     */
    fun who(account: UsageAccount): String = when (val on = account.on) {
        AccountOn.AnyDevice -> listOfNotNull(account.email, account.workspace).joinToString(" · ")
        AccountOn.ThisDevice -> "This device"
        is AccountOn.Device -> PlaceNames.host(on.name)
    }

    /** Its plan beside who it is: `"you@example.com · Max"`. */
    fun detail(account: UsageAccount): String = listOfNotNull(
        who(account),
        account.plan.takeIf { it.isNotEmpty() },
        "signed out".takeUnless { account.signedIn },
    ).joinToString(" · ")

    /** Why an account shows no windows: an ordinary way to sign in, not something gone wrong. */
    fun noLimits(account: UsageAccount): String =
        if (account.on == AccountOn.AnyDevice) "No limits reported" else "Paid by use, so no limits"

    /** What a reset resets, in the provider's words. */
    fun reset(reset: ResetView): String = reset.kind.ifEmpty { "Limit reset" }

    /** `"Expires 31 Dec"`; null when it does not. */
    fun expires(
        reset: ResetView,
        nowMs: Long,
        zone: ZoneId = ZoneId.systemDefault(),
        locale: Locale = Locale.getDefault(),
    ): String? = reset.expiresAtMs?.let { "Expires ${moment(it, nowMs, zone, locale)}" }

    /** What redeeming one does, before it is done. */
    fun redeemWarning(account: UsageAccount): String {
        val left = account.tightestLimit?.let {
            " Your ${window(it).lowercase()} limit has ${it.leftPercent}% left."
        }.orEmpty()
        return "${account.providerName} resets your limits now.$left This can’t be undone."
    }

    /** What the glyph says to someone who cannot see it: `"Usage: Codex, 9% left"`. */
    fun glyph(usage: UsageView?): String {
        val account = usage?.ring?.let { usage.accounts.getOrNull(it.account.toInt()) }
        val tightest = account?.tightestLimit ?: return "Usage"
        return "Usage: ${account.providerName}, ${left(tightest)}"
    }

    // Activity

    fun range(range: ActivityRange): String = when (range) {
        ActivityRange.TODAY -> "Today"
        ActivityRange.WEEK -> "7 days"
        ActivityRange.MONTH -> "30 days"
    }

    /** `"308M"`, `"4.1M"`, `"12K"`, `"940"`. */
    fun tokens(count: ULong, locale: Locale = Locale.getDefault()): String = short(count.toDouble(), locale)

    internal fun short(count: Double, locale: Locale = Locale.getDefault()): String {
        for ((unit, letter) in listOf(1e9 to "B", 1e6 to "M", 1e3 to "K")) {
            if (count < unit * 0.9995) continue
            val scaled = count / unit
            return number(scaled, if (scaled < 9.95) 1 else 0, 0, locale) + letter
        }
        return number(count, 0, 0, locale)
    }

    private fun number(value: Double, most: Int, least: Int, locale: Locale): String =
        NumberFormat.getNumberInstance(locale).apply {
            maximumFractionDigits = most
            minimumFractionDigits = least
        }.format(value)

    /**
     * `"$412"`, `"$3.20"`, `"Not priced"` where no model in it has a price,
     * and `"—"` where nothing was used.
     */
    fun cost(used: UsedView, locale: Locale = Locale.getDefault()): String {
        val micros = used.costMicros ?: return if (used.unpriced) "Not priced" else "—"
        val amount = micros.toDouble() / 1e6
        if (amount > 0 && amount < 0.01) return "<$0.01"
        val places = if (amount > 0 && amount < 99.995) 2 else 0
        return "$" + number(amount, places, places, locale)
    }

    /** `"31 h 12 m"`, `"31 h"`, `"12 m"`, `"<1 m"`. */
    fun working(ms: ULong): String {
        val minutes = (ms.toDouble() / MINUTE).roundToLong()
        return when {
            ms == 0uL -> "0 m"
            minutes == 0L -> "<1 m"
            minutes < 60 -> "$minutes m"
            minutes % 60 == 0L -> "${minutes / 60} h"
            else -> "${minutes / 60} h ${minutes % 60} m"
        }
    }

    /** `"86% read from cache"`. */
    fun cached(used: UsedView): String? = used.cachedPercent?.let { "$it% read from cache" }

    /** `"Across 27 agents"`. */
    fun across(agents: Int): String = if (agents == 1) "By 1 agent" else "Across $agents agents"

    /** `"27 agents"`, beside a repository's name. */
    fun agents(count: Int): String = if (count == 1) "1 agent" else "$count agents"

    /** Where an agent ran, and that it is gone: `"amux · build-box · Deleted"`. */
    fun place(agent: AgentUse): String = listOfNotNull(
        agent.repository?.name,
        agent.device?.let(PlaceNames::host),
        "Deleted".takeIf { agent.deleted },
    ).joinToString(" · ")

    /** Why there is nothing to show: nothing was used, or nobody could say. */
    fun nothingUsed(activity: ActivityView): String = if (nobodyAnswered(activity)) {
        "None of your devices answered"
    } else {
        nothingUsed(activity.range)
    }

    private fun nobodyAnswered(activity: ActivityView): Boolean =
        activity.devices > 0u && activity.missing.size == activity.devices.toInt()

    private fun nothingUsed(range: ActivityRange): String = when (range) {
        ActivityRange.TODAY -> "Nothing used today"
        ActivityRange.WEEK -> "Nothing used in the last 7 days"
        ActivityRange.MONTH -> "Nothing used in the last 30 days"
    }

    /** A bar's day or hour and all of its tokens: `"Mon 7 Dec: 12M"`. */
    fun total(bar: UsageChart.Bar): String = "${bar.title}: ${bar.tokens}"

    /** A bar, for someone who cannot see it: `"Mon 7 Dec: 12M tokens. Claude 9M, Codex 3M"`. */
    fun bar(bar: UsageChart.Bar): String {
        val total = "${total(bar)} tokens"
        if (bar.parts.size < 2) return total
        return "$total. " + bar.parts.joinToString(", ") { "${it.name} ${it.tokens}" }
    }

    /**
     * What the money stands for: what the same work costs bought by the
     * token, and that some of it has no price; null where none has.
     */
    fun costNote(used: UsedView): String? = when {
        !used.unpriced -> "Not what you pay"
        used.costMicros != null -> "Some isn’t priced"
        else -> null
    }

    /** `"2 of 3 devices, not build-box"`; null when every device answered. */
    fun missing(activity: ActivityView): String? {
        if (activity.missing.isEmpty()) return null
        val devices = "${activity.devices.toInt() - activity.missing.size} of ${activity.devices} devices"
        val only = activity.missing.singleOrNull() ?: return devices
        return "$devices, not ${PlaceNames.host(only)}"
    }

    // Redeeming

    fun redeemed(outcome: ResetRedeemed): String = when (outcome) {
        ResetRedeemed.RESET -> "Your limits were reset."
        ResetRedeemed.NOTHING_TO_RESET -> "Nothing needed resetting, so the reset is kept."
        ResetRedeemed.NO_CREDIT -> "That reset was already used, or has expired."
    }
}
