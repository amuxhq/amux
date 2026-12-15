package sh.amux.features

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.fromHtml
import androidx.compose.ui.unit.dp
import sh.amux.appcore.AccountView

import sh.amux.appcore.DeviceRow
import sh.amux.appcore.NetworkView
import sh.amux.appcore.NotificationsView
import sh.amux.appcore.Offer
import sh.amux.appcore.Sight
import sh.amux.design.AmuxIcon
import sh.amux.design.AmuxTheme
import sh.amux.design.Space
import sh.amux.design.ThumbTarget
import sh.amux.design.spillTarget
import sh.amux.design.thumbTarget
import sh.amux.appcore.DevicePlace
import sh.amux.appcore.RowState

/**
 * What the phone sees of the network it looks for devices on: that it is
 * looking, what stops it with the one thing that puts it right, and once it
 * has found nothing for a while, how to pair without being found.
 */
@Composable
fun CoreNetwork(network: NetworkView, press: (Offer) -> Unit, modifier: Modifier = Modifier) {
    Column(modifier = modifier, verticalArrangement = Arrangement.spacedBy(Space.l)) {
        when (val sight = network.sight) {
            is Sight.Unexplained -> Unseen(
                title = stringResource(R.string.network_unexplained_title),
                detail = stringResource(R.string.network_unexplained_detail),
                button = stringResource(R.string.network_look),
                offer = sight.look,
                press = press,
            )
            Sight.Looking -> Looking(stringResource(R.string.first_run_looking))
            is Sight.Refused -> Unseen(
                title = stringResource(R.string.network_unseen_title),
                detail = stringResource(R.string.network_refused),
                button = stringResource(R.string.network_open_settings),
                offer = sight.openSettings,
                press = press,
            )
            is Sight.NoNetwork -> Unseen(
                title = stringResource(R.string.network_unseen_no_wifi_title),
                detail = stringResource(R.string.network_unseen_no_wifi),
                button = stringResource(R.string.network_unseen_open_wifi),
                offer = sight.openSettings,
                press = press,
            )
            is Sight.Failed -> Unseen(
                title = stringResource(R.string.network_unseen_title),
                detail = stringResource(R.string.network_unseen_refused),
                button = stringResource(R.string.action_try_again),
                offer = sight.lookAgain,
                press = press,
            )
        }
        if (network.foundNothing) OtherWays(sendLink = { press(network.sendLink) })
    }
}

/**
 * The agents' place before any device is paired: the devices found to pair
 * with, what the phone sees of its network, and a way to sign in to an
 * account that already has devices.
 */
@Composable
fun CoreFirstRun(
    devices: List<DeviceRow>,
    network: NetworkView?,
    account: AccountView?,
    nowMs: Long,
    press: (Offer) -> Unit,
    contentPadding: PaddingValues,
) {
    val colors = AmuxTheme.colors
    val ready = devices.filter { it.place == DevicePlace.READY }
    LazyColumn(
        modifier = Modifier.fillMaxSize().testTag(TestTags.HOME_LIST),
        contentPadding = PaddingValues(
            start = Space.margin,
            end = Space.margin,
            top = contentPadding.calculateTopPadding() + Space.xl,
            bottom = contentPadding.calculateBottomPadding() + Space.xxl,
        ),
        verticalArrangement = Arrangement.spacedBy(Space.xl),
    ) {
        item(key = "first-run-header") {
            Column(verticalArrangement = Arrangement.spacedBy(Space.s)) {
                Text(
                    text = stringResource(R.string.first_run_title),
                    style = AmuxTheme.typography.screenTitle,
                    color = colors.ink,
                    modifier = Modifier.testTag(TestTags.HOME_EMPTY_FIRST_RUN),
                )
                Text(text = stringResource(R.string.first_run_explain), style = AmuxTheme.typography.detail, color = colors.inkMuted)
            }
        }
        if (ready.isNotEmpty()) {
            item(key = "first-run-ready") {
                Column(verticalArrangement = Arrangement.spacedBy(Space.l)) {
                    AmuxRowCard {
                        ready.forEach { row ->
                            DeviceRow(
                                row = row,
                                nowMs = nowMs,
                                end = DeviceRowEnd.Button(stringResource(R.string.device_pair), TestTags.homePair(row.host)) { press(row.pair) },
                                onOpen = { press(row.open) },
                                onHome = true,
                            )
                        }
                    }
                    if (network?.sight == Sight.Looking) {
                        Looking(stringResource(R.string.first_run_looking_more))
                    }
                }
            }
        } else {
            network?.let { network -> item(key = "first-run-network") { CoreNetwork(network, press) } }
        }
        val line = account?.account
        if (line != null && line.signIn.shown) {
            item(key = "first-run-account") {
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.xs)) {
                    Text(text = stringResource(R.string.first_run_have_account), style = AmuxTheme.typography.detail, color = colors.inkMuted)
                    if (account.signingIn != null) {
                        Row(
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(Space.s),
                            modifier = Modifier.thumbTarget().testTag(TestTags.HOME_EMPTY_SIGN_IN),
                        ) {
                            AmuxStateMark(state = RowState.Working, size = 8.dp)
                            Text(text = stringResource(R.string.callout_signing_in), style = AmuxTheme.typography.detail, color = colors.inkMuted)
                        }
                    } else {
                        Box(
                            modifier = Modifier
                                .spillTarget()
                                .clip(CircleShape)
                                .clickable(role = Role.Button) { press(line.signIn) }
                                .padding(horizontal = Space.s)
                                .testTag(TestTags.HOME_EMPTY_SIGN_IN),
                            contentAlignment = Alignment.Center,
                        ) {
                            Text(
                                text = stringResource(R.string.callout_sign_in),
                                style = AmuxTheme.typography.detail.copy(fontWeight = FontWeight.SemiBold),
                                color = colors.accent,
                            )
                        }
                    }
                }
            }
        }
    }
}

/** The core's offer to turn notifications on, above the agents. */
@Composable
fun NotificationsOffer(notifications: NotificationsView, press: (Offer) -> Unit, modifier: Modifier = Modifier) {
    AmuxEmptyCard(
        title = stringResource(R.string.callout_notifications_title),
        detail = stringResource(R.string.callout_notifications_detail),
        icon = AmuxIcon.Bell,
        buttonLabel = stringResource(R.string.callout_notifications_turn_on),
        buttonTestTag = TestTags.HOME_CALLOUT_NOTIFICATIONS,
        onButtonClick = { press(notifications.turnOn) },
        modifier = modifier.testTag(TestTags.HOME_CALLOUT_NOTIFICATIONS_CARD),
    )
}

@Composable
private fun Unseen(title: String, detail: String, button: String, offer: Offer, press: (Offer) -> Unit) {
    val colors = AmuxTheme.colors
    Column(modifier = Modifier.testTag(TestTags.HOME_NETWORK_UNSEEN), verticalArrangement = Arrangement.spacedBy(Space.s)) {
        Text(text = title, style = AmuxTheme.typography.bodyEmphasis, color = colors.ink)
        Text(text = detail, style = AmuxTheme.typography.detail, color = colors.inkMuted)
        if (offer.shown) {
            AmuxActionButton(
                label = button,
                kind = ActionButtonKind.Outline,
                enabled = offer.act != null,
                onClick = { press(offer) },
                modifier = Modifier.padding(top = Space.xs).testTag(TestTags.HOME_NETWORK_UNSEEN_ACTION),
            )
        }
    }
}

/** That it is not finished: a device that starts to answer shows up by itself. */
@Composable
private fun Looking(words: String) {
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.m)) {
        AmuxStateMark(state = RowState.Working, size = 10.dp)
        Text(
            text = words,
            style = AmuxTheme.typography.detail,
            color = AmuxTheme.colors.inkMuted,
            modifier = Modifier.testTag(TestTags.HOME_EMPTY_LOOKING),
        )
    }
}

/** The way in that needs no finding: a code carries the address this phone could not hear. */
@Composable
private fun OtherWays(sendLink: () -> Unit) {
    val colors = AmuxTheme.colors
    AmuxRowCard {
        Column(
            modifier = Modifier.padding(start = Space.l, end = Space.l, top = Space.l, bottom = Space.s),
            verticalArrangement = Arrangement.spacedBy(Space.s),
        ) {
            Text(text = stringResource(R.string.first_run_nothing_title), style = AmuxTheme.typography.bodyEmphasis, color = colors.ink)
            Text(
                text = AnnotatedString.fromHtml(stringResource(R.string.first_run_nothing_detail_html)),
                style = AmuxTheme.typography.detail,
                color = colors.inkMuted,
            )
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(text = stringResource(R.string.first_run_no_amux), style = AmuxTheme.typography.detail, color = colors.inkMuted)
                TextLink(stringResource(R.string.first_run_send_link), TestTags.HOME_EMPTY_SEND_LINK, sendLink)
            }
        }
    }
}

@Composable
private fun TextLink(label: String, tag: String, onClick: () -> Unit) {
    Box(
        modifier = Modifier
            .heightIn(min = ThumbTarget.MinSize)
            .clip(CircleShape)
            .clickable(role = Role.Button, onClick = onClick)
            .padding(horizontal = Space.s)
            .testTag(tag),
        contentAlignment = Alignment.Center,
    ) {
        Text(
            text = label,
            style = AmuxTheme.typography.detail.copy(fontWeight = FontWeight.SemiBold),
            color = AmuxTheme.colors.accent,
        )
    }
}
