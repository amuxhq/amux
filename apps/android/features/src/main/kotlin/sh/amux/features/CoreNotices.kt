package sh.amux.features

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextOverflow
import sh.amux.appcore.AccountChange
import sh.amux.appcore.AccountView
import sh.amux.appcore.Change
import sh.amux.appcore.CrashesView
import sh.amux.appcore.Gone
import sh.amux.appcore.NotMade
import sh.amux.appcore.Offer
import sh.amux.appcore.OfferFailure
import sh.amux.appcore.OfferView
import sh.amux.appcore.SignInEnd
import sh.amux.appcore.SignInOfferView
import sh.amux.appcore.TroubleView
import sh.amux.appcore.Why
import sh.amux.appcore.WhyNot
import sh.amux.design.AmuxIcon
import sh.amux.design.AmuxPanel
import sh.amux.design.AmuxTheme
import sh.amux.design.Icon
import sh.amux.design.IconSize
import sh.amux.design.Space

object NoticeTags {
    const val DIALOG: String = "notice"
    const val TITLE: String = "notice.title"
    const val BODY: String = "notice.body"
    const val NOT_MADE: String = "notice.not-made"
    const val NOT_MADE_OPEN: String = "notice.not-made.open"
}

@Immutable
class NoticeButton(val label: String, val onClick: () -> Unit, val emphasis: Boolean = false)

/**
 * Something said over everything that waits to be read: a title, what there
 * is to say of it, and its buttons, the first the way out. Putting it away
 * without a button does what [putAway] does.
 */
@Immutable
class Notice(val title: String, val body: String?, val putAway: () -> Unit, val buttons: List<NoticeButton>)

/**
 * The first of what the core has to say wherever the person is, the most
 * pressing first: the app's last crashes, how a sign-in ended, an account
 * change that was not done, an offer that was not made, then a change to an
 * agent that did not take. One at a time, so each is read.
 */
@Composable
fun coreNotice(crashes: CrashesView?, account: AccountView?, trouble: TroubleView?, press: (Offer) -> Unit): Notice? {
    val ok = stringResource(R.string.action_ok)
    crashes?.let { crashes ->
        return when (crashes) {
            is CrashesView.MaySend -> Notice(
                title = stringResource(R.string.notice_crash_title),
                body = stringResource(R.string.notice_crash_detail),
                putAway = { press(crashes.dontSend) },
                buttons = listOf(
                    NoticeButton(stringResource(R.string.notice_crash_dont_send), { press(crashes.dontSend) }),
                    NoticeButton(stringResource(R.string.notice_crash_always_send), { press(crashes.alwaysSend) }),
                    NoticeButton(stringResource(R.string.notice_crash_send), { press(crashes.send) }, emphasis = true),
                ),
            )
            is CrashesView.NotSent -> Notice(
                title = stringResource(R.string.notice_crash_not_sent),
                body = notTaken(crashes.why),
                putAway = { press(crashes.dontSend) },
                buttons = listOf(
                    NoticeButton(stringResource(R.string.action_cancel), { press(crashes.dontSend) }),
                    NoticeButton(stringResource(R.string.action_try_again), { press(crashes.tryAgain) }, emphasis = true),
                ),
            )
        }
    }
    account?.end?.let { end ->
        return when (end) {
            is SignInEnd.Failed -> Notice(
                title = stringResource(R.string.account_sheet_failed_title),
                body = notTaken(end.why),
                putAway = { press(end.putAway) },
                buttons = listOfNotNull(
                    NoticeButton(ok, { press(end.putAway) }),
                    end.tryAgain.takeIf { it.shown }?.let {
                        NoticeButton(stringResource(R.string.action_try_again), { press(it) }, emphasis = true)
                    },
                ),
            )
            is SignInEnd.SomebodyElse -> Notice(
                title = stringResource(R.string.notice_somebody_else_title, end.came),
                body = stringResource(R.string.notice_somebody_else_detail, end.wanted, end.came),
                putAway = { press(end.letGo) },
                buttons = listOf(
                    NoticeButton(stringResource(R.string.notice_let_go), { press(end.letGo) }),
                    NoticeButton(stringResource(R.string.notice_keep, end.came), { press(end.keep) }, emphasis = true),
                ),
            )
        }
    }
    account?.problem?.let { problem ->
        val email = problem.email.ifEmpty { stringResource(R.string.notice_the_account) }
        val title = when (problem.what) {
            AccountChange.SIGN_OUT -> stringResource(R.string.notice_not_signed_out, email)
            AccountChange.REMOVE -> stringResource(R.string.notice_not_removed, email)
            AccountChange.OPEN_PAGE -> stringResource(R.string.notice_page_not_opened)
        }
        return said(title, notTaken(problem.why), ok) { press(problem.putAway) }
    }
    account?.offerNotMade?.let { notMade ->
        val title = stringResource(R.string.notice_not_offered, notMade.deviceName)
        return said(title, notTaken(notMade.why), ok) { press(notMade.putAway) }
    }
    trouble?.let { trouble ->
        val title = when (trouble.what) {
            Change.PIN -> R.string.notice_not_pinned
            Change.UNPIN -> R.string.notice_not_unpinned
            Change.SETTLE -> R.string.notice_not_settled
            Change.PUT_BACK -> R.string.notice_not_put_back
            Change.RENAME -> R.string.notice_not_renamed
            Change.DELETE -> R.string.notice_not_deleted
        }
        val why = notDone(trouble.why)
        val body = if (trouble.device.isEmpty()) why else stringResource(R.string.notice_on_device, why, trouble.device)
        return said(stringResource(title, trouble.name), body, ok) { press(trouble.putAway) }
    }
    return null
}

/** The agent whose pages closed because it is no longer there, by [name] where that was known. */
@Composable
fun goneNotice(name: String?, why: Gone, putAway: () -> Unit): Notice {
    val title = when (why) {
        Gone.DELETED -> name?.let { stringResource(R.string.notice_deleted, it) } ?: stringResource(R.string.notice_deleted_unnamed)
        Gone.UNLINKED -> stringResource(R.string.notice_unlinked)
    }
    return said(title, null, stringResource(R.string.action_ok), putAway)
}

/** A notice with nothing to do but read it. */
fun said(title: String, body: String?, ok: String, putAway: () -> Unit): Notice =
    Notice(title, body, putAway, listOf(NoticeButton(ok, putAway, emphasis = true)))

@Composable
fun NoticeDialog(notice: Notice) {
    AgentDialog(onDismiss = notice.putAway) {
        AgentDialogCard(
            title = notice.title,
            modifier = Modifier.testTag(NoticeTags.DIALOG),
            buttons = {
                for (button in notice.buttons) {
                    DialogTextButton(label = button.label, onClick = button.onClick, emphasis = button.emphasis)
                }
            },
        ) {
            notice.body?.let { body ->
                Text(
                    text = body,
                    style = AmuxTheme.typography.detail,
                    color = AmuxTheme.colors.inkMuted,
                    modifier = Modifier.testTag(NoticeTags.BODY),
                )
            }
        }
    }
}

/**
 * The account a paired device offers this phone, or this phone's to offer
 * one it just paired, in the sheet signing in across devices has always
 * had. Each button presses the core's offer; one being pressed shows as
 * working until the core has its answer.
 */
@Composable
fun CoreSignInOfferSheet(offer: SignInOfferView, press: (Offer) -> Unit) {
    val (prompt, yes, no) = when (offer) {
        is SignInOfferView.Received -> Triple(SignInOfferPromptUi.Offered(offer.deviceName, offer.email), offer.accept, offer.decline)
        is SignInOfferView.MayMake -> Triple(SignInOfferPromptUi.Offering(offer.deviceName, offer.email), offer.make, offer.notNow)
    }
    val failure = (offer as? SignInOfferView.Received)?.failed?.let { failed ->
        when (failed) {
            OfferFailure.OutOfReach -> SignInOfferFailureUi.Unreachable(offer.deviceName)
            is OfferFailure.Other -> SignInOfferFailureUi.Refused(notTaken(failed.v1))
        }
    }
    val working = (yes as? OfferView.Disabled)?.v1 == Why.Working
    SignInOfferSheet(
        state = SignInOfferSheetState(prompt = prompt, working = working, failure = failure),
        onAction = { action ->
            when (action) {
                SignInOfferAction.Accept -> press(yes)
                SignInOfferAction.Decline -> press(no)
            }
        },
    )
}

/**
 * An agent that was not started while the person was busy elsewhere: how
 * its message begins, why, and the way back to New Agent where what was
 * written waits.
 */
@Composable
fun NotMadeBanner(notMade: NotMade, open: (() -> Unit)?, modifier: Modifier = Modifier) {
    val colors = AmuxTheme.colors
    AmuxPanel(modifier = modifier.fillMaxWidth().testTag(NoticeTags.NOT_MADE)) {
        Row(
            modifier = Modifier.fillMaxWidth().padding(horizontal = Space.m, vertical = Space.s),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(Space.s),
        ) {
            Icon(
                icon = AmuxIcon.TriangleAlert,
                contentDescription = null,
                tint = colors.removed,
                modifier = Modifier.size(IconSize.Inline),
            )
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(Space.xxs)) {
                Text(
                    text = stringResource(R.string.notice_not_started, notMade.begins),
                    style = AmuxTheme.typography.bodyEmphasis,
                    color = colors.ink,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
                Text(text = notStarted(notMade.why), style = AmuxTheme.typography.detail, color = colors.inkMuted)
            }
            if (notMade.onPage && open != null) {
                AmuxActionButton(
                    label = stringResource(R.string.notice_open_new_agent),
                    kind = ActionButtonKind.Outline,
                    onClick = open,
                    modifier = Modifier.testTag(NoticeTags.NOT_MADE_OPEN),
                )
            }
        }
    }
}

@Composable
private fun notStarted(why: WhyNot): String = when (why) {
    is WhyNot.Refused -> stringResource(R.string.notice_not_started_refused, why.v1)
    is WhyNot.OutOfReach -> stringResource(
        R.string.notice_not_started_out_of_reach,
        why.v1 ?: stringResource(R.string.notice_its_device),
    )
    WhyNot.Lost -> stringResource(R.string.notice_not_started_lost)
    WhyNot.NotKnown -> stringResource(R.string.notice_not_started_not_known)
}
