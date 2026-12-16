package sh.amux.features

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SwipeToDismissBox
import androidx.compose.material3.SwipeToDismissBoxValue
import androidx.compose.material3.Text
import androidx.compose.material3.rememberSwipeToDismissBoxState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import sh.amux.appvalues.HostView
import sh.amux.design.AmuxGround
import sh.amux.design.AmuxIcon
import sh.amux.design.AmuxTheme
import sh.amux.design.Icon
import sh.amux.design.IconSize
import sh.amux.design.Space
import sh.amux.appcore.DeviceLine
import sh.amux.words.online

/**
 * The devices agents run on, as the shared list places them: the paired
 * ones, the ones ready to pair, and one row for the ones put out of sight.
 *
 * Each row says what the device is and how this phone is reaching it,
 * because that explains latency a person would otherwise blame on the app.
 * One that cannot be reached says since when, or why.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun HostsTab(
    state: HostsTabState,
    onAction: (HostsAction) -> Unit,
    modifier: Modifier = Modifier,
    showsIgnored: Boolean = false,
) {
    val colors = AmuxTheme.colors
    val listState = rememberLazyListState()

    AmuxGround(
        modifier = modifier.testTag(TestTags.HOSTS_SCREEN),
    ) {
        Scaffold(
            containerColor = Color.Transparent,
            contentColor = colors.ink,
            topBar = {
                val scrolled by remember { derivedStateOf { listState.canScrollBackward } }
                AmuxTopBar(
                    title = stringResource(R.string.hosts_title),
                    large = true,
                    subtitle = hostsSubtitle(state),
                    subtitleModifier = Modifier.testTag(TestTags.HOSTS_SUBTITLE),
                    scrolled = scrolled,
                )
            },
        ) { innerPadding ->
            if (state.hosts.isEmpty() && state.ready.isEmpty() && state.ignored.isEmpty()) {
                HostsEmptyContent(contentPadding = innerPadding)
            } else {
                HostsListContent(
                    state = state,
                    onAction = onAction,
                    contentPadding = innerPadding,
                    listState = listState,
                    showsIgnored = showsIgnored,
                )
            }
        }
    }
}

/**
 * "2 reachable · 1 needs Pro · 2 offline", and only the parts that are true.
 * One that needs Pro is counted apart: it is not reachable, and calling it
 * offline would claim it is not there.
 */
@Composable
private fun hostsSubtitle(state: HostsTabState): String? {
    if (state.hosts.isEmpty()) return null
    // A computer still being dialled as the app comes forward counts as
    // reachable, as it was when the app was put away, rather than dropping
    // to offline for the moment the dial takes.
    val reachable = state.hosts.count { it.online || it.line == DeviceLine.Connecting }
    val away = state.hosts.count { it.line == DeviceLine.Away }
    val lost = state.hosts.size - reachable - away
    return buildList {
        if (reachable > 0) add(stringResource(R.string.hosts_subtitle_reachable, reachable))
        if (away == 1) add(stringResource(R.string.hosts_subtitle_away_one))
        if (away > 1) add(stringResource(R.string.hosts_subtitle_away, away))
        if (lost > 0) add(stringResource(R.string.hosts_subtitle_offline, lost))
    }.joinToString(" · ")
}

@Composable
internal fun HostsEmptyContent(
    contentPadding: PaddingValues,
) {
    val colors = AmuxTheme.colors
    LazyColumn(
        modifier = Modifier
            .fillMaxSize()
            .testTag(TestTags.HOSTS_LIST),
        contentPadding = PaddingValues(
            start = Space.margin,
            end = Space.margin,
            top = contentPadding.calculateTopPadding() + Space.xl,
            bottom = contentPadding.calculateBottomPadding() + Space.xxl,
        ),
        verticalArrangement = Arrangement.spacedBy(Space.l),
    ) {
        item(key = "hosts-empty") {
            Column(verticalArrangement = Arrangement.spacedBy(Space.s)) {
                Text(
                    text = stringResource(R.string.hosts_empty_title),
                    style = AmuxTheme.typography.screenTitle,
                    color = colors.ink,
                    modifier = Modifier.testTag(TestTags.HOSTS_EMPTY),
                )
                Text(
                    text = stringResource(R.string.hosts_empty_detail),
                    style = AmuxTheme.typography.detail,
                    color = colors.inkMuted,
                )
            }
        }
        item(key = "hosts-empty-hint") {
            Text(
                text = stringResource(R.string.hosts_empty_hint),
                style = AmuxTheme.typography.detail,
                color = colors.inkMuted,
            )
        }
    }
}

@Composable
private fun HostsListContent(
    state: HostsTabState,
    onAction: (HostsAction) -> Unit,
    contentPadding: PaddingValues,
    listState: LazyListState,
    showsIgnored: Boolean,
) {
    var unfolded by rememberSaveable { mutableStateOf(showsIgnored) }
    val showAway = state.accountPro == false && state.awayHostName != null
    val card = Modifier.padding(horizontal = Space.margin)

    LazyColumn(
        state = listState,
        modifier = Modifier
            .fillMaxSize()
            .testTag(TestTags.HOSTS_LIST),
        contentPadding = PaddingValues(
            top = contentPadding.calculateTopPadding() + Space.s,
            bottom = contentPadding.calculateBottomPadding() + Space.xxl,
        ),
        verticalArrangement = Arrangement.spacedBy(Space.l),
    ) {
        if (showAway) {
            item(key = "hosts-away") {
                AmuxEmptyCard(
                    title = stringResource(R.string.callout_away_title, state.awayHostName.orEmpty()),
                    detail = stringResource(R.string.callout_away_detail),
                    icon = AmuxIcon.UserX,
                    buttonLabel = stringResource(R.string.callout_subscribe),
                    buttonTestTag = TestTags.HOSTS_SUBSCRIBE,
                    onButtonClick = { onAction(HostsAction.Subscribe) },
                    modifier = card.testTag(TestTags.HOSTS_SUBSCRIBE_CARD),
                )
            }
        }

        if (state.hosts.isNotEmpty()) {
            item(key = "hosts-paired") {
                AmuxRowCard(modifier = card) {
                    DeviceRows(state.hosts) { host ->
                        DeviceRow(
                            host = host,
                            nowMs = state.nowMs,
                            end = DeviceRowEnd.Opens(new = host.fresh),
                            onOpen = { onAction(HostsAction.Open(host.hostId)) },
                        )
                    }
                }
            }
        }

        if (state.ready.isNotEmpty()) {
            item(key = "hosts-ready") {
                Column(verticalArrangement = Arrangement.spacedBy(Space.s)) {
                    Text(
                        text = stringResource(R.string.hosts_ready_header),
                        style = AmuxTheme.typography.detail.copy(fontWeight = FontWeight.SemiBold),
                        color = AmuxTheme.colors.inkMuted,
                        modifier = Modifier
                            .padding(horizontal = Space.margin + Space.l)
                            .semantics { heading() }
                            .testTag(TestTags.HOSTS_READY),
                    )
                    AmuxRowCard(modifier = card) {
                        DeviceRows(state.ready) { host ->
                            SwipeToIgnore(onIgnore = { onAction(HostsAction.Ignore(host.hostId, ignored = true)) }) { ignore ->
                                DeviceRow(
                                    host = host,
                                    nowMs = state.nowMs,
                                    end = deviceOffer(
                                        host = host,
                                        onPair = { onAction(HostsAction.Pair(host.hostId)) },
                                        onSubscribe = { onAction(HostsAction.Subscribe) },
                                    ),
                                    onOpen = { onAction(HostsAction.Open(host.hostId)) },
                                    otherActions = listOf(ignore),
                                )
                            }
                        }
                    }
                }
            }
        }

        if (state.ignored.isNotEmpty()) {
            item(key = "hosts-ignored") {
                AmuxRowCard(modifier = card) {
                    IgnoredRow(count = state.ignored.size, unfolded = unfolded, onClick = { unfolded = !unfolded })
                    if (unfolded) {
                        AmuxInsetHairline(leadingInset = DeviceRowTextInset)
                        DeviceRows(state.ignored) { host ->
                            DeviceRow(
                                host = host,
                                nowMs = state.nowMs,
                                end = DeviceRowEnd.Button(
                                    stringResource(R.string.device_restore), TestTags.hostsRestore(host.hostId),
                                ) { onAction(HostsAction.Ignore(host.hostId, ignored = false)) },
                                onOpen = { onAction(HostsAction.Open(host.hostId)) },
                            )
                        }
                    }
                }
            }
        }
    }
}

/** [hosts] as rows of one card, ruled between. */
@Composable
internal fun DeviceRows(hosts: List<HostView>, row: @Composable (HostView) -> Unit) {
    hosts.forEachIndexed { index, host ->
        key(host.hostId) {
            row(host)
            if (index < hosts.lastIndex) AmuxInsetHairline(leadingInset = DeviceRowTextInset)
        }
    }
}

/** The row under a swipe that ignores it, with the same thing for TalkBack to do. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun SwipeToIgnore(onIgnore: () -> Unit, row: @Composable (CustomAccessibilityAction) -> Unit) {
    val colors = AmuxTheme.colors
    val label = stringResource(R.string.device_ignore)
    val swipe = rememberSwipeToDismissBoxState()
    LaunchedEffect(swipe.currentValue) {
        if (swipe.currentValue == SwipeToDismissBoxValue.EndToStart) onIgnore()
    }
    SwipeToDismissBox(
        state = swipe,
        enableDismissFromStartToEnd = false,
        backgroundContent = {
            Row(
                modifier = Modifier
                    .fillMaxSize()
                    .background(colors.sunken)
                    .padding(horizontal = Space.l),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(Space.s, Alignment.End),
            ) {
                Icon(
                    icon = AmuxIcon.Ban,
                    contentDescription = null,
                    tint = colors.inkMuted,
                    modifier = Modifier.size(IconSize.Control),
                )
                Text(text = label, style = AmuxTheme.typography.detail, color = colors.ink)
            }
        },
    ) {
        Box(modifier = Modifier.background(colors.raised)) {
            row(
                CustomAccessibilityAction(label) {
                    onIgnore()
                    true
                },
            )
        }
    }
}

@Composable
internal fun IgnoredRow(count: Int, unfolded: Boolean, onClick: () -> Unit) {
    val colors = AmuxTheme.colors
    val spoken = stringResource(R.string.hosts_ignored_spoken, count)
    val shown = stringResource(if (unfolded) R.string.hosts_ignored_shown else R.string.hosts_ignored_hidden)
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .heightIn(min = 56.dp)
            .clickable(role = Role.Button, onClick = onClick)
            .semantics(mergeDescendants = true) {
                contentDescription = spoken
                stateDescription = shown
            }
            .padding(horizontal = Space.l, vertical = Space.m)
            .testTag(TestTags.HOSTS_IGNORED),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(Space.m),
    ) {
        Icon(
            icon = AmuxIcon.Ban,
            contentDescription = null,
            tint = colors.inkFaint,
            modifier = Modifier.size(IconSize.Row),
        )
        Text(
            text = stringResource(R.string.hosts_ignored),
            style = AmuxTheme.typography.body,
            color = colors.inkMuted,
            modifier = Modifier.weight(1f),
        )
        Text(text = count.toString(), style = AmuxTheme.typography.body, color = colors.inkMuted)
        AmuxDisclosureChevron(modifier = Modifier.rotate(if (unfolded) 90f else 0f))
    }
}
