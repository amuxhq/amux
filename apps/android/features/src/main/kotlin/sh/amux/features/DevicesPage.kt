package sh.amux.features

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import sh.amux.appcore.DeviceRow
import sh.amux.appcore.DevicesProblem
import sh.amux.appcore.DevicesView
import sh.amux.appcore.NotTaken
import sh.amux.appcore.Offer
import sh.amux.appcore.PairingStage
import sh.amux.appcore.PairingView
import sh.amux.appcore.UnpairQuestion
import sh.amux.appvalues.PairOthers
import sh.amux.design.AmuxGround
import sh.amux.design.AmuxIcon
import sh.amux.design.AmuxTheme
import sh.amux.design.Space
import sh.amux.uiview.DeviceLine
import sh.amux.uiview.DevicePlace
import sh.amux.words.FilesWords
import sh.amux.words.OthersWords

/**
 * The Devices tab as the core lists it: the paired devices, those ready to
 * pair and the ignored, each with what the core offers to do with it.
 * Pressing a device lists those; [browse] looks through its files.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun DevicesPage(
    devices: DevicesView,
    nowMs: Long,
    press: (Offer) -> Unit,
    browse: ((DeviceRow) -> Unit)?,
    modifier: Modifier = Modifier,
) {
    val colors = AmuxTheme.colors
    val listState = rememberLazyListState()
    var pressed by remember { mutableStateOf<DeviceRow?>(null) }
    val paired = devices.rows.filter { it.place == DevicePlace.PAIRED || it.place == DevicePlace.THIS_DEVICE }
    val ready = devices.rows.filter { it.place == DevicePlace.READY }
    val ignored = devices.rows.filter { it.place == DevicePlace.IGNORED }
    AmuxGround(modifier = modifier.testTag(TestTags.HOSTS_SCREEN)) {
        Scaffold(
            containerColor = Color.Transparent,
            contentColor = colors.ink,
            topBar = {
                val scrolled by remember { derivedStateOf { listState.canScrollBackward } }
                AmuxTopBar(
                    title = stringResource(R.string.hosts_title),
                    large = true,
                    subtitle = devicesSubtitle(paired.filter { it.place == DevicePlace.PAIRED }),
                    subtitleModifier = Modifier.testTag(TestTags.HOSTS_SUBTITLE),
                    scrolled = scrolled,
                )
            },
        ) { innerPadding ->
            if (devices.rows.isEmpty() && !devices.loading) {
                HostsEmptyContent(contentPadding = innerPadding)
            } else {
                DeviceSections(
                    paired = paired,
                    ready = ready,
                    ignored = ignored,
                    nowMs = nowMs,
                    press = press,
                    open = { pressed = it },
                    contentPadding = innerPadding,
                    listState = listState,
                )
            }
        }
    }
    pressed?.let { row ->
        // The row as the list has it now: what it offers moves as it does.
        val now = devices.rows.firstOrNull { it.host == row.host }
        if (now == null) {
            pressed = null
        } else {
            DeviceActionSheet(
                row = now,
                browse = browse?.takeIf { now.line.connected || now.place == DevicePlace.THIS_DEVICE },
                press = press,
                onDismiss = { pressed = null },
            )
        }
    }
    devices.pairing?.let { CorePairingSheet(it, devices.rows, press) }
    devices.unpair?.let { UnpairDialog(it, press) }
    devices.problem?.let { DevicesProblemDialog(it, press) }
}

@Composable
private fun devicesSubtitle(paired: List<DeviceRow>): String? {
    if (paired.isEmpty()) return null
    // A device still being dialled as the app comes forward counts as
    // reachable, as it was when the app was put away.
    val reachable = paired.count { it.line.connected || it.line == DeviceLine.Connecting }
    val away = paired.count { it.line == DeviceLine.Away }
    val lost = paired.size - reachable - away
    return buildList {
        if (reachable > 0) add(stringResource(R.string.hosts_subtitle_reachable, reachable))
        if (away == 1) add(stringResource(R.string.hosts_subtitle_away_one))
        if (away > 1) add(stringResource(R.string.hosts_subtitle_away, away))
        if (lost > 0) add(stringResource(R.string.hosts_subtitle_offline, lost))
    }.joinToString(" · ")
}

@Composable
private fun DeviceSections(
    paired: List<DeviceRow>,
    ready: List<DeviceRow>,
    ignored: List<DeviceRow>,
    nowMs: Long,
    press: (Offer) -> Unit,
    open: (DeviceRow) -> Unit,
    contentPadding: PaddingValues,
    listState: androidx.compose.foundation.lazy.LazyListState,
) {
    var unfolded by rememberSaveable { mutableStateOf(false) }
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
        if (paired.isNotEmpty()) {
            item(key = "hosts-paired") {
                AmuxRowCard(modifier = card) {
                    CoreDeviceRows(paired) { row ->
                        DeviceRow(row = row, nowMs = nowMs, end = DeviceRowEnd.Opens(new = row.new), onOpen = { open(row) })
                    }
                }
            }
        }
        if (ready.isNotEmpty()) {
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
                        CoreDeviceRows(ready) { row ->
                            SwipeToIgnore(onIgnore = { press(row.ignore) }) { ignore ->
                                DeviceRow(
                                    row = row,
                                    nowMs = nowMs,
                                    end = DeviceRowEnd.Button(stringResource(R.string.device_pair), TestTags.hostsPair(row.host)) {
                                        press(row.pair)
                                    },
                                    onOpen = { open(row) },
                                    otherActions = listOf(ignore),
                                )
                            }
                        }
                    }
                }
            }
        }
        if (ignored.isNotEmpty()) {
            item(key = "hosts-ignored") {
                AmuxRowCard(modifier = card) {
                    IgnoredRow(count = ignored.size, unfolded = unfolded, onClick = { unfolded = !unfolded })
                    if (unfolded) {
                        AmuxInsetHairline(leadingInset = DeviceRowTextInset)
                        CoreDeviceRows(ignored) { row ->
                            DeviceRow(
                                row = row,
                                nowMs = nowMs,
                                end = DeviceRowEnd.Button(stringResource(R.string.device_restore), TestTags.hostsRestore(row.host)) {
                                    press(row.restore)
                                },
                                onOpen = { open(row) },
                            )
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun CoreDeviceRows(rows: List<DeviceRow>, row: @Composable (DeviceRow) -> Unit) {
    rows.forEachIndexed { index, it ->
        key(it.host) {
            row(it)
            if (index < rows.lastIndex) AmuxInsetHairline(leadingInset = DeviceRowTextInset)
        }
    }
}

/** What can be done with a device pressed on the list. */
@Composable
private fun DeviceActionSheet(row: DeviceRow, browse: ((DeviceRow) -> Unit)?, press: (Offer) -> Unit, onDismiss: () -> Unit) {
    val then = { offer: Offer ->
        onDismiss()
        press(offer)
    }
    AmuxSheet(onDismissRequest = onDismiss) {
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .padding(bottom = Space.xl),
        ) {
            AmuxSheetHeader(title = row.name)
            if (browse != null) {
                AmuxActionRow(icon = AmuxIcon.Folder, label = FilesWords.BROWSE, onClick = {
                    onDismiss()
                    browse(row)
                })
            }
            if (row.pair.shown) AmuxActionRow(AmuxIcon.Link, stringResource(R.string.device_pair), { then(row.pair) })
            if (row.restore.shown) AmuxActionRow(AmuxIcon.ArchiveRestore, stringResource(R.string.device_restore), { then(row.restore) })
            if (row.ignore.shown) AmuxActionRow(AmuxIcon.Ban, stringResource(R.string.device_ignore), { then(row.ignore) })
            if (row.unpair.shown) {
                AmuxActionRow(AmuxIcon.UserMinus, stringResource(R.string.host_page_revoke), { then(row.unpair) }, destructive = true)
            }
            if (row.remove.shown) {
                AmuxActionRow(AmuxIcon.Trash2, stringResource(R.string.host_page_remove), { then(row.remove) }, destructive = true)
            }
        }
    }
}

/** Unpairing a device, which the core asks before it does. */
@Composable
private fun UnpairDialog(question: UnpairQuestion, press: (Offer) -> Unit) {
    val colors = AmuxTheme.colors
    AlertDialog(
        onDismissRequest = { press(question.cancel) },
        containerColor = colors.raised,
        titleContentColor = colors.ink,
        textContentColor = colors.inkMuted,
        modifier = Modifier.testTag(HostPageTags.REVOKE_DIALOG),
        title = { Text(stringResource(R.string.host_page_revoke_title, question.name), style = AmuxTheme.typography.identifier) },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(Space.m)) {
                question.failed?.let { Text(notTaken(it), style = AmuxTheme.typography.detail, color = colors.inkMuted) }
                OthersTick(
                    what = OthersWords.Unpair,
                    names = question.others,
                    on = question.othersToo,
                    onChange = { press(if (it) question.turnOn else question.turnOff) },
                    modifier = Modifier.testTag(HostPageTags.REVOKE_OTHERS),
                )
            }
        },
        confirmButton = {
            TextButton(onClick = { press(question.unpair) }, modifier = Modifier.testTag(HostPageTags.REVOKE_CONFIRM)) {
                Text(
                    text = stringResource(R.string.host_page_revoke_confirm),
                    style = AmuxTheme.typography.bodyEmphasis,
                    color = colors.removed,
                )
            }
        },
        dismissButton = {
            TextButton(onClick = { press(question.cancel) }, modifier = Modifier.testTag(HostPageTags.REVOKE_CANCEL)) {
                Text(stringResource(R.string.action_cancel), style = AmuxTheme.typography.body, color = colors.inkMuted)
            }
        },
    )
}

/** A change to the list that was not made, until it is put away. */
@Composable
private fun DevicesProblemDialog(problem: DevicesProblem, press: (Offer) -> Unit) {
    val colors = AmuxTheme.colors
    AlertDialog(
        onDismissRequest = { press(problem.putAway) },
        containerColor = colors.raised,
        titleContentColor = colors.ink,
        textContentColor = colors.inkMuted,
        title = { Text(problem.name, style = AmuxTheme.typography.identifier) },
        text = { Text(notTaken(problem.why), style = AmuxTheme.typography.detail, color = colors.inkMuted) },
        confirmButton = {
            TextButton(onClick = { press(problem.putAway) }) {
                Text(stringResource(R.string.action_ok), style = AmuxTheme.typography.bodyEmphasis, color = colors.ink)
            }
        },
    )
}

/** Why the core's device list was not changed as asked. */
@Composable
private fun notTaken(why: NotTaken): String = when (why) {
    NotTaken.NotRunning -> stringResource(R.string.agent_not_done_unreachable)
    NotTaken.Lost -> stringResource(R.string.agent_not_done_unsure)
    is NotTaken.Said -> why.v1
}

/** A pairing this phone began, or a device's ask opened from the list, in the sheet pairing has always had. */
@Composable
private fun CorePairingSheet(pairing: PairingView, rows: List<DeviceRow>, press: (Offer) -> Unit) {
    val stage = pairing.stage
    val asked = (stage as? PairingStage.Asked)?.v1
    val phase = when (stage) {
        PairingStage.Asking -> PairingPhaseUi.Connecting
        is PairingStage.Compare -> PairingPhaseUi.Comparing(stage.number, PairOthers(stage.others.names, stage.others.on))
        is PairingStage.Asked -> if (stage.v1.waiting) {
            PairingPhaseUi.Waiting(stage.v1.number)
        } else {
            PairingPhaseUi.Comparing(stage.v1.number, PairOthers(stage.v1.others.names, stage.v1.others.on))
        }
        PairingStage.Waiting -> PairingPhaseUi.Waiting(null)
        PairingStage.Paired -> PairingPhaseUi.Paired()
        is PairingStage.Ended -> PairingPhaseUi.Ended(stage.why)
    }
    val others = (stage as? PairingStage.Compare)?.others ?: asked?.others
    AmuxSheet(onDismissRequest = { press(pairing.putAway) }) {
        PairingSheetContent(
            state = PairingSheetState(
                phase = phase,
                name = pairing.name,
                platform = asked?.platform ?: rows.firstOrNull { it.name == pairing.name }?.platform,
            ),
            onAction = { action ->
                when (action) {
                    is PairingAction.Agree -> {
                        if (others != null && others.on != action.introduce) {
                            press(if (action.introduce) others.turnOn else others.turnOff)
                        }
                        (stage as? PairingStage.Compare)?.yes?.let(press)
                        asked?.yes?.let(press)
                    }
                    PairingAction.Again -> (stage as? PairingStage.Ended)?.tryAgain?.let(press)
                    PairingAction.Subscribe -> (stage as? PairingStage.Ended)?.getPro?.let(press)
                    PairingAction.Close -> when (stage) {
                        is PairingStage.Compare -> press(stage.no)
                        is PairingStage.Asked -> press(stage.v1.no)
                        else -> press(pairing.putAway)
                    }
                    PairingAction.SignIn, PairingAction.PairThroughAccount -> press(pairing.putAway)
                }
            },
        )
    }
}
