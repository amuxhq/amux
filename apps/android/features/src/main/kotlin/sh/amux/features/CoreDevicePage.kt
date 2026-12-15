package sh.amux.features

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import sh.amux.appcore.DeviceRow
import sh.amux.appcore.DeviceToolState
import sh.amux.appcore.Offer
import sh.amux.design.AmuxGround
import sh.amux.design.AmuxIcon
import sh.amux.design.AmuxTheme
import sh.amux.design.Icon
import sh.amux.design.IconSize
import sh.amux.design.Space
import sh.amux.design.ThumbTarget
import sh.amux.appcore.DeviceLine
import sh.amux.appcore.DevicePlace
import sh.amux.words.DeviceWords
import sh.amux.words.FilesWords
import sh.amux.words.PlaceNames
import sh.amux.words.driverName
import sh.amux.words.label

/**
 * One device's page, open while the core says it is: how this phone stands
 * with it, what it runs, and what the core offers to do with it. [back]
 * closes it.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun CoreDevicePage(
    row: DeviceRow,
    back: Offer,
    nowMs: Long,
    press: (Offer) -> Unit,
    copy: (String) -> Unit,
    modifier: Modifier = Modifier,
) {
    val colors = AmuxTheme.colors
    val scroll = rememberScrollState()
    val offered = row.place == DevicePlace.READY || row.place == DevicePlace.IGNORED
    BackHandler(enabled = back.act != null) { press(back) }
    AmuxGround(modifier = modifier.testTag(HostPageTags.SCREEN)) {
        Scaffold(
            containerColor = Color.Transparent,
            contentColor = colors.ink,
            topBar = {
                AmuxTopBar(
                    title = if (offered) "" else row.name,
                    subtitle = if (offered) null else DeviceWords.status(row, nowMs),
                    subtitleModifier = Modifier
                        .semantics { stateDescription = row.line.driverName }
                        .testTag(HostPageTags.REACH),
                    scrolled = scroll.canScrollBackward,
                    onNavigate = { press(back) },
                    navigationModifier = Modifier.testTag(HostPageTags.BACK),
                )
            },
        ) { innerPadding ->
            if (offered) {
                OfferedDevice(row, nowMs, press, Modifier.padding(innerPadding))
            } else {
                Column(
                    modifier = Modifier
                        .fillMaxSize()
                        .padding(innerPadding)
                        .verticalScroll(scroll)
                        .padding(top = Space.m, bottom = Space.xxl),
                    verticalArrangement = Arrangement.spacedBy(Space.l),
                ) {
                    PairedDevice(row, nowMs, press, copy)
                }
            }
        }
    }
}

@Composable
private fun PairedDevice(row: DeviceRow, nowMs: Long, press: (Offer) -> Unit, copy: (String) -> Unit) {
    val colors = AmuxTheme.colors
    val isLargeText = LocalDensity.current.fontScale >= 1.3f
    var copied by remember { mutableStateOf<String?>(null) }
    DeviceWords.meaning(row)?.let { meaning ->
        Text(
            text = meaning,
            style = AmuxTheme.typography.detail,
            color = colors.inkMuted,
            modifier = Modifier
                .padding(horizontal = Space.margin)
                .testTag(HostPageTags.MEANING),
        )
    }
    // The way back to one that unpaired this phone, and so first.
    if (row.pair.shown) {
        AmuxActionButton(
            label = stringResource(R.string.host_page_pair_again),
            kind = ActionButtonKind.Primary,
            fillWidth = true,
            enabled = row.pair.act != null,
            onClick = { press(row.pair) },
            modifier = Modifier
                .padding(horizontal = Space.margin)
                .testTag(HostPageTags.PAIR_AGAIN),
        )
    }
    // Stand-in until the core offers a way to Pro from a device only the
    // relay reaches: the page says why it is out of reach and stops there.

    // First on a device that can answer: what is on it.
    if (row.files.shown || row.newAgent.shown) {
        AmuxRowCard(modifier = Modifier.padding(horizontal = Space.margin)) {
            if (row.files.shown) {
                PageAction(AmuxIcon.Folder, FilesWords.BROWSE, row.files, press, Modifier.testTag(HostPageTags.BROWSE))
            }
            if (row.files.shown && row.newAgent.shown) AmuxInsetHairline(leadingInset = Space.l)
            if (row.newAgent.shown) {
                PageAction(AmuxIcon.Plus, FilesWords.NEW_AGENT_HERE, row.newAgent, press, Modifier.testTag(HostPageTags.NEW_AGENT))
            }
        }
    }

    AmuxRowCard(
        modifier = Modifier
            .padding(horizontal = Space.margin)
            .testTag(HostPageTags.STATUS_SECTION),
    ) {
        var first = true

        @Composable
        fun fact(label: String, value: String, mono: Boolean, tag: String) {
            if (!first) AmuxInsetHairline(leadingInset = Space.l)
            first = false
            HostFactRow(label = label, value = value, monoValue = mono, isLargeText = isLargeText, modifier = Modifier.testTag(tag))
        }
        DeviceWords.paired(row, nowMs)?.let { fact(stringResource(R.string.host_page_fact_paired), it, false, HostPageTags.FACT_PAIRED) }
        DeviceWords.lastSeen(row, nowMs)?.let { fact(stringResource(R.string.host_page_fact_last_seen), it, false, HostPageTags.FACT_LAST_SEEN) }
        row.platform.label?.let { fact(stringResource(R.string.host_page_fact_platform), it, false, HostPageTags.FACT_PLATFORM) }
        row.version?.takeIf { it.isNotEmpty() }?.let { fact(stringResource(R.string.host_page_fact_version), it, true, HostPageTags.FACT_VERSION) }
        row.signedIn?.let { signedIn ->
            val said = if (signedIn) R.string.host_page_provider_signed_in else R.string.host_page_provider_not_signed_in
            fact(stringResource(R.string.host_page_fact_account), stringResource(said), false, HostPageTags.FACT_ACCOUNT)
        }
        for (tool in row.tools) {
            val said = when (tool.state) {
                DeviceToolState.SignedIn -> R.string.host_page_provider_signed_in
                is DeviceToolState.SignedOut -> R.string.host_page_provider_not_signed_in
                is DeviceToolState.NotInstalled -> R.string.host_page_provider_not_installed
            }
            fact(tool.name, stringResource(said), false, HostPageTags.providerRow(tool.provider))
        }
        if (row.lastError != null) {
            fact(
                stringResource(R.string.host_page_fact_last_try),
                stringResource(R.string.host_page_fact_could_not_connect),
                false,
                HostPageTags.FACT_LAST_TRY,
            )
        }
        if (row.addresses.isNotEmpty()) {
            if (!first) AmuxInsetHairline(leadingInset = Space.l)
            first = false
            StackedLabel(
                text = stringResource(R.string.host_page_section_addresses),
                modifier = Modifier.testTag(HostPageTags.ADDRESSES_SECTION),
            )
            row.addresses.forEachIndexed { index, address ->
                CopyableMonoRow(
                    value = address,
                    copied = copied == address,
                    spokenDescription = stringResource(R.string.host_page_copy_address_spoken, address),
                    onClick = {
                        copied = address
                        copy(address)
                    },
                    modifier = Modifier.testTag(HostPageTags.addressRow(index)),
                )
            }
        }
    }

    // Last, in the colour kept for what cannot be undone. Unpairing asks
    // first; one that already unpaired this phone is only taken off the list.
    val last = when {
        row.unpair.shown -> row.unpair to R.string.host_page_revoke
        row.remove.shown -> row.remove to R.string.host_page_remove
        else -> null
    }
    last?.let { (offer, words) ->
        AmuxRowCard(modifier = Modifier.padding(horizontal = Space.margin)) {
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .heightIn(min = ThumbTarget.MinSize)
                    .clickable(enabled = offer.act != null, role = Role.Button) { press(offer) }
                    .padding(horizontal = Space.l, vertical = Space.m)
                    .testTag(HostPageTags.REVOKE),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Text(text = stringResource(words), style = AmuxTheme.typography.body, color = colors.removed)
            }
        }
    }
}

@Composable
private fun PageAction(icon: AmuxIcon, label: String, offer: Offer, press: (Offer) -> Unit, modifier: Modifier) {
    val colors = AmuxTheme.colors
    Row(
        modifier = modifier
            .fillMaxWidth()
            .clickable(enabled = offer.act != null, role = Role.Button) { press(offer) }
            .heightIn(min = ThumbTarget.MinSize)
            .padding(horizontal = Space.l, vertical = Space.m),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(Space.m),
    ) {
        Icon(icon = icon, contentDescription = null, tint = colors.inkMuted, modifier = Modifier.size(IconSize.Row))
        Text(text = label, style = AmuxTheme.typography.body, color = colors.ink, modifier = Modifier.weight(1f))
        AmuxDisclosureChevron()
    }
}

/** A device nobody paired: what it is, what pairing gives, and what the core offers to do with it. */
@Composable
private fun OfferedDevice(row: DeviceRow, nowMs: Long, press: (Offer) -> Unit, modifier: Modifier) {
    val colors = AmuxTheme.colors
    val needsPro = row.line == DeviceLine.NeedsPro
    Column(
        modifier = modifier
            .fillMaxSize()
            .padding(horizontal = Space.margin),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        Column(
            modifier = Modifier
                .weight(1f)
                .verticalScroll(rememberScrollState()),
            horizontalAlignment = Alignment.CenterHorizontally,
            verticalArrangement = Arrangement.spacedBy(Space.m, Alignment.CenterVertically),
        ) {
            Box(
                modifier = Modifier
                    .size(68.dp)
                    .clip(RoundedCornerShape(20.dp))
                    .background(colors.sunken),
                contentAlignment = Alignment.Center,
            ) {
                Icon(icon = deviceGlyph(row.platform), contentDescription = null, tint = colors.ink, modifier = Modifier.size(30.dp))
            }
            Text(
                text = PlaceNames.host(row.name),
                style = AmuxTheme.typography.screenTitle,
                color = colors.ink,
                textAlign = TextAlign.Center,
            )
            Text(
                text = listOfNotNull(row.platform.label, DeviceWords.line(row, nowMs)).joinToString(" · "),
                style = AmuxTheme.typography.detail,
                color = colors.inkMuted,
                modifier = Modifier
                    .semantics { stateDescription = row.line.driverName }
                    .testTag(HostPageTags.REACH),
            )
            Text(
                text = stringResource(if (needsPro) R.string.host_page_offer_needs_pro else R.string.host_page_offer),
                style = AmuxTheme.typography.body,
                color = colors.inkMuted,
                textAlign = TextAlign.Center,
                modifier = Modifier.testTag(HostPageTags.MEANING),
            )
        }
        Column(
            modifier = Modifier.padding(vertical = Space.l),
            verticalArrangement = Arrangement.spacedBy(Space.s),
        ) {
            if (row.restore.shown) {
                AmuxActionButton(
                    label = stringResource(R.string.device_restore),
                    fillWidth = true,
                    enabled = row.restore.act != null,
                    onClick = { press(row.restore) },
                    modifier = Modifier.testTag(HostPageTags.RESTORE),
                )
            }
            if (row.pair.shown) {
                AmuxActionButton(
                    label = stringResource(R.string.device_pair),
                    fillWidth = true,
                    enabled = row.pair.act != null,
                    onClick = { press(row.pair) },
                    modifier = Modifier.testTag(HostPageTags.PAIR),
                )
            }
            if (row.ignore.shown) {
                AmuxActionButton(
                    label = stringResource(R.string.device_ignore),
                    kind = ActionButtonKind.Outline,
                    fillWidth = true,
                    enabled = row.ignore.act != null,
                    onClick = { press(row.ignore) },
                    modifier = Modifier.testTag(HostPageTags.IGNORE),
                )
            }
        }
    }
}
