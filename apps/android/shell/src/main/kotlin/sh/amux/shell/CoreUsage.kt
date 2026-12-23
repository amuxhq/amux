package sh.amux.shell

import androidx.compose.runtime.Composable
import sh.amux.appcore.Offer
import sh.amux.appcore.RedeemStanding
import sh.amux.features.UsageAction
import sh.amux.features.UsageScreen
import sh.amux.features.act
import sh.amux.appcore.AccountActivity
import sh.amux.appcore.AccountPage
import sh.amux.appcore.ActivityRange
import sh.amux.appcore.ActivitySummary
import sh.amux.appcore.ActivityView
import sh.amux.appcore.UsageView
import sh.amux.words.UsagePage
import sh.amux.words.UsageWords
import androidx.compose.ui.res.stringResource

/**
 * The Usage page as the core has it: what is left of each account, and what
 * the agents used over the range picked, of every account or of [open], which
 * is a page of its own over the first.
 */
@Composable
internal fun CoreUsage(
    page: sh.amux.appcore.UsagePage,
    press: (Offer) -> Unit,
    back: () -> Unit,
    open: AccountPage? = null,
) {
    val shown = if (open != null) open.activity else page.activity
    val activity = shown?.let { used ->
        val summary = ActivitySummary(
            used = used.used,
            bars = used.bars,
            providers = used.providers,
            models = used.models,
            repositories = used.repositories,
            agents = used.agents.map { it.used },
        )
        ActivityView(
            range = used.range,
            all = summary,
            accounts = open?.let { listOf(AccountActivity(it.account.key, summary)) }.orEmpty(),
            devices = used.devices,
            missing = used.missing,
        )
    }
    UsageScreen(
        page = UsagePage(
            usage = UsageView(nearest = page.nearest, accounts = page.accounts.map { it.account }, activityMark = 0uL),
            range = page.ranges.firstOrNull { it.picked }?.range ?: ActivityRange.WEEK,
            activity = activity,
            redeeming = open?.redeem == RedeemStanding.UnderWay,
            nowMs = System.currentTimeMillis(),
        ),
        account = open?.account?.key,
        opens = { agent -> shown?.agents?.firstOrNull { it.used.agent == agent }?.open?.act != null },
        onRedeem = { reset -> open?.resets?.firstOrNull { it.reset.id == reset.id }?.let { press(it.redeem) } },
        asking = page.question?.account,
        onAnswer = { yes -> page.question?.let { press(if (yes) it.yes else it.no) } },
        outcome = when (val redeem = open?.redeem) {
            is RedeemStanding.Came -> UsageWords.redeemed(redeem.v1)
            RedeemStanding.MayHave -> stringResource(R.string.shell_redeem_may_have)
            is RedeemStanding.Failed -> redeem.v1
            RedeemStanding.UnderWay, null -> null
        },
        onAction = { action ->
            when (action) {
                UsageAction.Back -> back()
                is UsageAction.Range -> page.ranges.firstOrNull { it.range == action.range }?.let { press(it.pick) }
                is UsageAction.OpenAccount -> page.accounts.firstOrNull { it.account.key == action.key }?.let { press(it.open) }
                is UsageAction.OpenAgent ->
                    shown?.agents?.firstOrNull { it.used.agent == action.agent }?.let { press(it.open) }
            }
        },
    )
}
