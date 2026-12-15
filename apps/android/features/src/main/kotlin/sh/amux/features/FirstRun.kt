package sh.amux.features

import sh.amux.design.spillTarget
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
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
import kotlinx.coroutines.delay
import sh.amux.design.AmuxTheme
import sh.amux.design.LocalAmuxPhotographed
import sh.amux.design.Space
import sh.amux.design.ThumbTarget
import sh.amux.design.thumbTarget
import sh.amux.appcore.RowState

/**
 * First-run Agents screen when no computer has been paired yet.
 *
 * Android asks no permission to look on the network, so discovery starts at
 * once. What it finds leads, in the Devices tab's own rows: there is nothing
 * to type and nothing to sign into. Finding none after a few seconds, the
 * screen says how to pair without being found; a phone that cannot look (no
 * Wi-Fi, or a browse the system refused) says so in place of looking.
 */
@Composable
internal fun FirstRunContent(
    state: AgentsHomeState,
    onAction: (HomeAction) -> Unit,
    contentPadding: PaddingValues,
    modifier: Modifier = Modifier,
) {
    val colors = AmuxTheme.colors
    LazyColumn(
        modifier = modifier
            .fillMaxSize()
            .testTag(TestTags.HOME_LIST),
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
                Text(
                    text = stringResource(R.string.first_run_explain),
                    style = AmuxTheme.typography.detail,
                    color = colors.inkMuted,
                )
            }
        }

        if (state.readyHosts.isNotEmpty()) {
            item(key = "first-run-ready") {
                Column(verticalArrangement = Arrangement.spacedBy(Space.l)) {
                    AmuxRowCard {
                        DeviceRows(state.readyHosts) { host ->
                            val end = deviceOffer(
                                host = host,
                                onPair = { onAction(HomeAction.Pair(host.hostId)) },
                                onSubscribe = { onAction(HomeAction.Subscribe) },
                                onHome = true,
                            )
                            DeviceRow(host = host, nowMs = state.nowMs, end = end, onOpen = end.onClick, onHome = true)
                        }
                    }
                    Looking(stringResource(R.string.first_run_looking_more))
                }
            }
        } else if (state.networkSight != NetworkSight.Looking) {
            item(key = "first-run-unseen") {
                NetworkUnseen(sight = state.networkSight, onAction = onAction)
            }
        } else {
            item(key = "first-run-looking") {
                val photographed = LocalAmuxPhotographed.current
                var foundNothing by remember { mutableStateOf(photographed) }
                LaunchedEffect(Unit) {
                    delay(LookingPatienceMs)
                    foundNothing = true
                }
                Column(verticalArrangement = Arrangement.spacedBy(Space.l)) {
                    Looking(stringResource(R.string.first_run_looking))
                    if (foundNothing) OtherWays(onSendLink = { onAction(HomeAction.SendInstallLink) })
                }
            }
        }

        if (!state.signedIn) {
            item(key = "first-run-account") {
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(Space.xs),
                ) {
                    Text(
                        text = stringResource(R.string.first_run_have_account),
                        style = AmuxTheme.typography.detail,
                        color = colors.inkMuted,
                    )
                    if (state.signingIn) {
                        Row(
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(Space.s),
                            modifier = Modifier
                                .thumbTarget()
                                .testTag(TestTags.HOME_EMPTY_SIGN_IN),
                        ) {
                            AmuxStateMark(state = RowState.Working, size = 8.dp)
                            Text(
                                text = stringResource(R.string.callout_signing_in),
                                style = AmuxTheme.typography.detail,
                                color = colors.inkMuted,
                            )
                        }
                    } else {
                        Box(
                            modifier = Modifier
                                .spillTarget()
                                .clip(CircleShape)
                                .clickable(role = Role.Button) { onAction(HomeAction.SignIn) }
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

/**
 * In place of "Looking on this network…" when the phone cannot look: what
 * stops it, and the one thing that puts it right.
 */
@Composable
private fun NetworkUnseen(sight: NetworkSight, onAction: (HomeAction) -> Unit) {
    val colors = AmuxTheme.colors
    val noNetwork = sight == NetworkSight.NoLocalNetwork
    Column(
        modifier = Modifier.testTag(TestTags.HOME_NETWORK_UNSEEN),
        verticalArrangement = Arrangement.spacedBy(Space.s),
    ) {
        Text(
            text = stringResource(
                if (noNetwork) R.string.network_unseen_no_wifi_title else R.string.network_unseen_title,
            ),
            style = AmuxTheme.typography.bodyEmphasis,
            color = colors.ink,
        )
        Text(
            text = stringResource(
                if (noNetwork) R.string.network_unseen_no_wifi else R.string.network_unseen_refused,
            ),
            style = AmuxTheme.typography.detail,
            color = colors.inkMuted,
        )
        AmuxActionButton(
            label = stringResource(
                if (noNetwork) R.string.network_unseen_open_wifi else R.string.action_try_again,
            ),
            kind = ActionButtonKind.Outline,
            onClick = { onAction(if (noNetwork) HomeAction.OpenWifiSettings else HomeAction.LookAgain) },
            modifier = Modifier
                .padding(top = Space.xs)
                .testTag(TestTags.HOME_NETWORK_UNSEEN_ACTION),
        )
    }
}

/**
 * How long the phone looks before saying it has found nothing: a device on
 * the network answers well inside it.
 */
private const val LookingPatienceMs = 4_000L

/**
 * That the screen is not finished: browsing runs while the app is open, and
 * a device that starts advertising appears here by itself.
 */
@Composable
private fun Looking(words: String) {
    Row(
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(Space.m),
    ) {
        AmuxStateMark(state = RowState.Working, size = 10.dp)
        Text(
            text = words,
            style = AmuxTheme.typography.detail,
            color = AmuxTheme.colors.inkMuted,
            modifier = Modifier.testTag(TestTags.HOME_EMPTY_LOOKING),
        )
    }
}

/**
 * The way in that needs no finding: a network can keep devices apart, and a
 * code carries the address this phone could not hear.
 */
@Composable
private fun OtherWays(onSendLink: () -> Unit) {
    val colors = AmuxTheme.colors
    AmuxRowCard {
        Column(
            modifier = Modifier.padding(start = Space.l, end = Space.l, top = Space.l, bottom = Space.s),
            verticalArrangement = Arrangement.spacedBy(Space.s),
        ) {
            Text(
                text = stringResource(R.string.first_run_nothing_title),
                style = AmuxTheme.typography.bodyEmphasis,
                color = colors.ink,
            )
            Text(
                text = AnnotatedString.fromHtml(stringResource(R.string.first_run_nothing_detail_html)),
                style = AmuxTheme.typography.detail,
                color = colors.inkMuted,
            )
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(
                    text = stringResource(R.string.first_run_no_amux),
                    style = AmuxTheme.typography.detail,
                    color = colors.inkMuted,
                )
                Box(
                    modifier = Modifier
                        .heightIn(min = ThumbTarget.MinSize)
                        .clip(CircleShape)
                        .clickable(role = Role.Button, onClick = onSendLink)
                        .padding(horizontal = Space.s)
                        .testTag(TestTags.HOME_EMPTY_SEND_LINK),
                    contentAlignment = Alignment.Center,
                ) {
                    Text(
                        text = stringResource(R.string.first_run_send_link),
                        style = AmuxTheme.typography.detail.copy(fontWeight = FontWeight.SemiBold),
                        color = colors.accent,
                    )
                }
            }
        }
    }
}

/**
 * Shown when at least one computer is paired, but no agents are running yet.
 */
@Composable
internal fun NoAgentsYetContent(
    state: AgentsHomeState,
    callouts: List<HomeCallout>,
    onAction: (HomeAction) -> Unit,
    contentPadding: PaddingValues,
    modifier: Modifier = Modifier,
) {
    val colors = AmuxTheme.colors
    LazyColumn(
        modifier = modifier
            .fillMaxSize()
            .testTag(TestTags.HOME_LIST),
        contentPadding = PaddingValues(
            start = Space.margin,
            end = Space.margin,
            top = contentPadding.calculateTopPadding() + Space.l,
            bottom = contentPadding.calculateBottomPadding() + 96.dp,
        ),
        verticalArrangement = Arrangement.spacedBy(Space.l),
    ) {
        if (callouts.isNotEmpty()) {
            item(key = "no-agents-callouts") {
                Column(verticalArrangement = Arrangement.spacedBy(Space.s)) {
                    for (callout in callouts) {
                        HomeCalloutView(callout = callout, onAction = onAction)
                    }
                }
            }
        }

        item(key = "no-agents-body") {
            Column(verticalArrangement = Arrangement.spacedBy(Space.l)) {
                Spacer(modifier = Modifier.height(Space.xs))
                Column(verticalArrangement = Arrangement.spacedBy(Space.s)) {
                    Text(
                        text = stringResource(R.string.home_no_agents_title),
                        style = AmuxTheme.typography.screenTitle,
                        color = colors.ink,
                        modifier = Modifier.testTag(TestTags.HOME_EMPTY_NO_AGENTS),
                    )
                    Text(
                        text = stringResource(R.string.home_no_agents_detail),
                        style = AmuxTheme.typography.detail,
                        color = colors.inkMuted,
                    )
                }
                if (state.offersNewAgent) {
                    AmuxActionButton(
                        label = stringResource(R.string.home_new_agent),
                        kind = ActionButtonKind.Primary,
                        fillWidth = true,
                        onClick = { onAction(HomeAction.NewAgent) },
                        modifier = Modifier.testTag(TestTags.HOME_EMPTY_NEW_AGENT),
                    )
                }
            }
        }
    }
}
