package sh.amux.words

import sh.amux.uiview.ActivityBar
import sh.amux.uiview.ActivityRange
import sh.amux.uiview.ActivitySummary
import sh.amux.uiview.ActivityView
import sh.amux.uiview.UsageAccount
import sh.amux.uiview.UsageView
import sh.amux.uiview.UsedView
import sh.amux.wire.ByteKey

/**
 * What the glyph and the Usage screen draw: the accounts as they stand, and
 * the activity last answered for the range chosen.
 */
data class UsagePage(
    val usage: UsageView? = null,
    val range: ActivityRange = ActivityRange.WEEK,
    /** Null until the first answer. */
    val activity: ActivityView? = null,
    /** A reset is being redeemed. */
    val redeeming: Boolean = false,
    val nowMs: Long = 0L,
) {
    /** The accounts some device is signed in to, whose limits stand now. */
    val current: List<UsageAccount>
        get() = usage?.accounts.orEmpty().filter { it.signedIn }

    fun account(key: ByteKey?): UsageAccount? =
        key?.let { usage?.accounts.orEmpty().firstOrNull { account -> account.key == it } }

    /**
     * What was used on one account, or by every agent for null; null until
     * the first answer.
     */
    fun summary(key: ByteKey?): ActivitySummary? {
        val activity = activity ?: return null
        if (key == null) return activity.all
        // An account nothing was used on is left out of the answer. Its chart
        // keeps the range's bars, empty.
        return activity.accounts.firstOrNull { it.key == key }?.activity
            ?: ActivitySummary(
                used = UsedView(tokens = 0uL, outputTokens = 0uL, unpriced = false, workMs = 0uL),
                bars = activity.all.bars.map { ActivityBar(startsAtMs = it.startsAtMs, parts = emptyList()) },
                providers = emptyList(),
                models = emptyList(),
                repositories = emptyList(),
                agents = emptyList(),
            )
    }
}
