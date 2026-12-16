package sh.amux.features

import sh.amux.words.FilesWords
import sh.amux.design.AmuxIcon
import sh.amux.design.Icon
import sh.amux.wire.ByteKey

import sh.amux.design.ThumbTarget
import androidx.compose.foundation.layout.heightIn
import sh.amux.design.IconSize
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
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
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import sh.amux.design.AmuxGround
import sh.amux.design.AmuxTheme
import sh.amux.design.Space
import sh.amux.appvalues.HostView
import sh.amux.appcore.DeviceLine
import sh.amux.appcore.DevicePlace
import sh.amux.words.DeviceWords
import sh.amux.words.OthersWords
import sh.amux.words.PlaceNames
import sh.amux.words.driverName
import sh.amux.words.label
import sh.amux.words.online
import sh.amux.words.unpaired

/** Semantic test tags for [HostPage]. */
object HostPageTags {
    const val SCREEN: String = "host"
    const val BACK: String = "host.back"
    const val GONE: String = "host.gone"
    const val REACH: String = "host.reach"
    const val MEANING: String = "host.meaning"
    const val STATUS_SECTION: String = "host.status"
    const val FACT_PAIRED: String = "host.fact.paired"
    const val FACT_LAST_SEEN: String = "host.fact.last-seen"
    const val FACT_PLATFORM: String = "host.fact.platform"
    const val FACT_VERSION: String = "host.fact.version"
    const val FACT_LAST_TRY: String = "host.fact.last-error"
    const val FACT_ACCOUNT: String = "host.fact.account"
    const val NEW_AGENT: String = "host.new-agent"
    const val PROVIDERS_SECTION: String = "host.providers"
    const val ADDRESSES_SECTION: String = "host.addresses"
    const val FINGERPRINT_SECTION: String = "host.fingerprint"
    const val FINGERPRINT_ROW: String = "host.fingerprint.row"
    const val COPIED_BADGE: String = "host.copied"
    const val BROWSE: String = "host.files"
    const val SUBSCRIBE: String = "host.subscribe"
    const val OFFER_SIGN_IN: String = "host.offer-sign-in"
    const val PAIR: String = "host.pair"
    const val IGNORE: String = "host.ignore"
    const val RESTORE: String = "host.restore"
    const val PAIR_AGAIN: String = "host.pair-again"
    const val REVOKE: String = "host.revoke"
    const val REVOKE_DIALOG: String = "host.revoke.dialog"
    const val REVOKE_OTHERS: String = "host.revoke.others"
    const val REVOKE_CONFIRM: String = "host.revoke.confirm"
    const val REVOKE_CANCEL: String = "host.revoke.cancel"
    const val REVOKE_FAILED: String = "host.revoke.failed"

    fun providerRow(id: String): String = "host.provider.$id"
    fun addressRow(index: Int): String = "host.address.$index"
}

/** Pure immutable UI state rendered by [HostPage]. */
@Immutable
data class HostPageState(
    val host: HostView? = null,
    val fingerprint: String? = null,
    /** Why unpairing it did not work, until the person has read it. */
    val unpairFailure: String? = null,
    val nowMs: Long = 0L,
    val canOfferSignIn: Boolean = false,
    val offeringSignIn: Boolean = false,
    val accountPro: Boolean? = null,
)

/** Pure actions emitted by [HostPage]. */
sealed interface HostPageAction {
    data object Back : HostPageAction
    /** Pair with it: for the first time, or again with one that no longer trusts this phone. */
    data class Pair(val hostId: ByteKey) : HostPageAction
    /** Keep a device nobody paired out of what is offered, or offer it again. */
    data class Ignore(val hostId: ByteKey, val ignored: Boolean) : HostPageAction
    data class Revoke(val hostId: ByteKey, val othersToo: Boolean = false) : HostPageAction
    /** Looks through its files, from its home folder. */
    data class BrowseFiles(val hostId: ByteKey) : HostPageAction
    data object DismissFailure : HostPageAction
    data object Subscribe : HostPageAction
    data class OfferSignIn(val hostId: ByteKey) : HostPageAction
    data class CopyAddress(val address: String) : HostPageAction
    data class CopyFingerprint(val fingerprint: String) : HostPageAction
}

/**
 * One device, opened from its row: how this phone stands with it, and what
 * there is to do about that.
 *
 * A paired one says when it was paired and last seen, what it runs, and its
 * addresses and key to copy, and can be unpaired: the last row, which asks
 * first. One nobody paired says why to pair it, with Ignore in plain sight.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun HostPage(
    state: HostPageState,
    onAction: (HostPageAction) -> Unit,
    modifier: Modifier = Modifier,
) {
    val colors = AmuxTheme.colors
    val isLargeText = LocalDensity.current.fontScale >= 1.3f
    val host = state.host
    val offered = host != null && host.unpaired
    var confirmingRevoke by remember { mutableStateOf(false) }
    var copiedKey by remember { mutableStateOf<String?>(null) }
    val scroll = rememberScrollState()

    AmuxGround(
        modifier = modifier.testTag(HostPageTags.SCREEN),
    ) {
        Scaffold(
            containerColor = Color.Transparent,
            contentColor = colors.ink,
            topBar = {
                AmuxTopBar(
                    title = when {
                        offered -> ""
                        else -> host?.name ?: stringResource(R.string.host_page_title_fallback)
                    },
                    subtitle = host?.takeUnless { offered }?.let { DeviceWords.status(it, state.nowMs) },
                    subtitleModifier = Modifier
                        .semantics { host?.let { stateDescription = it.line.driverName } }
                        .testTag(HostPageTags.REACH),
                    scrolled = scroll.canScrollBackward,
                    onNavigate = { onAction(HostPageAction.Back) },
                    navigationModifier = Modifier.testTag(HostPageTags.BACK),
                )
            },
        ) { innerPadding ->
            if (host == null) {
                Column(
                    modifier = Modifier
                        .fillMaxSize()
                        .padding(innerPadding)
                        .padding(horizontal = Space.margin, vertical = Space.xl),
                ) {
                    Text(
                        text = stringResource(R.string.host_page_gone),
                        style = AmuxTheme.typography.detail,
                        color = colors.inkMuted,
                        modifier = Modifier.testTag(HostPageTags.GONE),
                    )
                }
            } else if (offered) {
                OfferedDevice(
                    host = host,
                    nowMs = state.nowMs,
                    onAction = onAction,
                    modifier = Modifier.padding(innerPadding),
                )
            } else {
                Column(
                    modifier = Modifier
                        .fillMaxSize()
                        .padding(innerPadding)
                        .verticalScroll(scroll)
                        .padding(top = Space.m, bottom = Space.xxl),
                    verticalArrangement = Arrangement.spacedBy(Space.l),
                ) {
                    val meaning = DeviceWords.meaning(host)
                    if (meaning != null) {
                        Text(
                            text = meaning,
                            style = AmuxTheme.typography.detail,
                            color = colors.inkMuted,
                            modifier = Modifier
                                .padding(horizontal = Space.margin)
                                .testTag(HostPageTags.MEANING),
                        )
                    }

                    // The way back for a computer that unpaired this phone,
                    // and so the first thing offered; a healthy computer has
                    // nothing to pair again.
                    if (host.line == DeviceLine.Unpaired) {
                        val pairAgainSpoken = stringResource(R.string.host_page_pair_again_spoken, host.name)
                        AmuxActionButton(
                            label = stringResource(R.string.host_page_pair_again),
                            kind = ActionButtonKind.Primary,
                            fillWidth = true,
                            onClick = { onAction(HostPageAction.Pair(host.hostId)) },
                            modifier = Modifier
                                .padding(horizontal = Space.margin)
                                .semantics { contentDescription = pairAgainSpoken }
                                .testTag(HostPageTags.PAIR_AGAIN),
                        )
                    }

                    if (host.line == DeviceLine.Away) {
                        val subscribeSpoken = stringResource(R.string.host_page_subscribe_spoken, host.name)
                        AmuxActionButton(
                            label = stringResource(R.string.host_page_subscribe),
                            kind = ActionButtonKind.Primary,
                            fillWidth = true,
                            onClick = { onAction(HostPageAction.Subscribe) },
                            modifier = Modifier
                                .padding(horizontal = Space.margin)
                                .semantics { contentDescription = subscribeSpoken }
                                .testTag(HostPageTags.SUBSCRIBE),
                        )
                    }

                    // First on a device that can answer: what is on it.
                    if (host.online) {
                        AmuxRowCard(modifier = Modifier.padding(horizontal = Space.margin)) {
                            Row(
                                modifier = Modifier
                                    .fillMaxWidth()
                                    .clickable(role = Role.Button) { onAction(HostPageAction.BrowseFiles(host.hostId)) }
                                    .heightIn(min = ThumbTarget.MinSize)
                                    .padding(horizontal = Space.l, vertical = Space.m)
                                    .testTag(HostPageTags.BROWSE),
                                verticalAlignment = Alignment.CenterVertically,
                                horizontalArrangement = Arrangement.spacedBy(Space.m),
                            ) {
                                Icon(
                                    icon = AmuxIcon.Folder,
                                    contentDescription = null,
                                    tint = colors.inkMuted,
                                    modifier = Modifier.size(IconSize.Row),
                                )
                                Text(
                                    text = FilesWords.BROWSE,
                                    style = AmuxTheme.typography.body,
                                    color = colors.ink,
                                    modifier = Modifier.weight(1f),
                                )
                                AmuxDisclosureChevron()
                            }
                        }
                    }

                    // Everything known about it, in one surface: what it is,
                    // what it runs, where it is, and the key to compare.
                    AmuxRowCard(
                        modifier = Modifier
                            .padding(horizontal = Space.margin)
                            .testTag(HostPageTags.STATUS_SECTION),
                    ) {
                        var first = true
                        @Composable
                        fun rule() {
                            if (!first) AmuxInsetHairline(leadingInset = Space.l)
                            first = false
                        }
                        DeviceWords.paired(host, state.nowMs)?.let { paired ->
                            rule()
                            HostFactRow(
                                label = stringResource(R.string.host_page_fact_paired),
                                value = paired,
                                monoValue = false,
                                isLargeText = isLargeText,
                                modifier = Modifier.testTag(HostPageTags.FACT_PAIRED),
                            )
                        }
                        DeviceWords.lastSeen(host, state.nowMs)?.let { seen ->
                            rule()
                            HostFactRow(
                                label = stringResource(R.string.host_page_fact_last_seen),
                                value = seen,
                                monoValue = false,
                                isLargeText = isLargeText,
                                modifier = Modifier.testTag(HostPageTags.FACT_LAST_SEEN),
                            )
                        }
                        val platform = host.platform?.label
                        if (platform != null) {
                            rule()
                            HostFactRow(
                                label = stringResource(R.string.host_page_fact_platform),
                                value = platform,
                                monoValue = false,
                                isLargeText = isLargeText,
                                modifier = Modifier.testTag(HostPageTags.FACT_PLATFORM),
                            )
                        }
                        val version = host.version
                        if (!version.isNullOrEmpty()) {
                            rule()
                            HostFactRow(
                                label = stringResource(R.string.host_page_fact_version),
                                value = version,
                                monoValue = true,
                                isLargeText = isLargeText,
                                modifier = Modifier.testTag(HostPageTags.FACT_VERSION),
                            )
                        }
                        // Keyed by the provider's id, which no two rows
                        // share; the name is only the label, and a person's
                        // own agents may share one. Only an agent the host
                        // has asked says whether it is signed in.
                        for (offered in host.providers.filter { it.provider.isNotEmpty() }) {
                            val signedIn = offered.signedIn ?: continue
                            rule()
                            HostFactRow(
                                label = offered.name,
                                value = stringResource(
                                    if (signedIn) {
                                        R.string.host_page_provider_signed_in
                                    } else {
                                        R.string.host_page_provider_not_signed_in
                                    },
                                ),
                                monoValue = false,
                                isLargeText = isLargeText,
                                modifier = Modifier.testTag(HostPageTags.providerRow(offered.provider)),
                            )
                        }
                        if (!host.online &&
                            host.line != DeviceLine.Unpaired &&
                            !host.lastDialError.isNullOrEmpty()
                        ) {
                            rule()
                            HostFactRow(
                                label = stringResource(R.string.host_page_fact_last_try),
                                value = stringResource(R.string.host_page_fact_could_not_connect),
                                monoValue = false,
                                isLargeText = isLargeText,
                                modifier = Modifier.testTag(HostPageTags.FACT_LAST_TRY),
                            )
                        }
                        if (host.addrs.isNotEmpty()) {
                            rule()
                            StackedLabel(
                                text = stringResource(R.string.host_page_section_addresses),
                                modifier = Modifier.testTag(HostPageTags.ADDRESSES_SECTION),
                            )
                            host.addrs.forEachIndexed { index, addr ->
                                val key = "addr:$index:$addr"
                                CopyableMonoRow(
                                    value = addr,
                                    copied = copiedKey == key,
                                    spokenDescription = stringResource(R.string.host_page_copy_address_spoken, addr),
                                    onClick = {
                                        copiedKey = key
                                        onAction(HostPageAction.CopyAddress(addr))
                                    },
                                    modifier = Modifier.testTag(HostPageTags.addressRow(index)),
                                )
                            }
                        }
                        val fingerprint = state.fingerprint?.takeIf { it.isNotBlank() }
                        if (fingerprint != null) {
                            rule()
                            StackedLabel(
                                text = stringResource(R.string.host_page_section_fingerprint),
                                modifier = Modifier.testTag(HostPageTags.FINGERPRINT_SECTION),
                            )
                            CopyableMonoRow(
                                value = FingerprintFormat.grouped(fingerprint),
                                copied = copiedKey == "fingerprint",
                                spokenDescription = stringResource(R.string.host_page_copy_fingerprint_spoken),
                                onClick = {
                                    copiedKey = "fingerprint"
                                    onAction(HostPageAction.CopyFingerprint(fingerprint))
                                },
                                modifier = Modifier.testTag(HostPageTags.FINGERPRINT_ROW),
                            )
                        }
                    }

                    if (state.canOfferSignIn) {
                        val offerLabel = if (state.offeringSignIn) {
                            stringResource(R.string.host_page_offering_sign_in)
                        } else {
                            stringResource(R.string.host_page_offer_sign_in)
                        }
                        val offerSpoken = stringResource(R.string.host_page_offer_sign_in_spoken, host.name)
                        AmuxActionButton(
                            label = offerLabel,
                            kind = ActionButtonKind.Outline,
                            fillWidth = true,
                            enabled = !state.offeringSignIn,
                            onClick = { onAction(HostPageAction.OfferSignIn(host.hostId)) },
                            modifier = Modifier
                                .padding(horizontal = Space.margin)
                                .semantics { if (!state.offeringSignIn) contentDescription = offerSpoken }
                                .testTag(HostPageTags.OFFER_SIGN_IN),
                        )
                    }

                    // Last on the page, its words in the colour kept for what
                    // cannot be undone, and no slab of colour around them.
                    // One that already unpaired this phone is taken off the
                    // list with nothing to ask: nothing more is lost.
                    AmuxRowCard(modifier = Modifier.padding(horizontal = Space.margin)) {
                        val gone = host.line == DeviceLine.Unpaired
                        val revokeSpoken = stringResource(
                            if (gone) R.string.host_page_remove_spoken else R.string.host_page_revoke_spoken, host.name,
                        )
                        Row(
                            modifier = Modifier
                                .fillMaxWidth()
                                .heightIn(min = ThumbTarget.MinSize)
                                .clickable(role = Role.Button) {
                                    if (gone) onAction(HostPageAction.Revoke(host.hostId)) else confirmingRevoke = true
                                }
                                .semantics { contentDescription = revokeSpoken }
                                .padding(horizontal = Space.l, vertical = Space.m)
                                .testTag(HostPageTags.REVOKE),
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            Text(
                                text = stringResource(if (gone) R.string.host_page_remove else R.string.host_page_revoke),
                                style = AmuxTheme.typography.body,
                                color = colors.removed,
                            )
                        }
                    }
                }
            }
        }
    }

    if (confirmingRevoke && host != null) {
        var othersToo by remember { mutableStateOf(host.unpairOthers.isNotEmpty()) }
        AlertDialog(
            onDismissRequest = { confirmingRevoke = false },
            containerColor = colors.raised,
            titleContentColor = colors.ink,
            textContentColor = colors.inkMuted,
            modifier = Modifier.testTag(HostPageTags.REVOKE_DIALOG),
            title = {
                Text(
                    text = stringResource(R.string.host_page_revoke_title, host.name),
                    style = AmuxTheme.typography.identifier,
                )
            },
            text = {
                Column(verticalArrangement = Arrangement.spacedBy(Space.m)) {
                    Text(
                        text = DeviceWords.unpairing(host, state.nowMs),
                        style = AmuxTheme.typography.detail,
                        color = colors.inkMuted,
                    )
                    OthersTick(
                        what = OthersWords.Unpair,
                        names = host.unpairOthers,
                        on = othersToo,
                        onChange = { othersToo = it },
                        modifier = Modifier.testTag(HostPageTags.REVOKE_OTHERS),
                    )
                }
            },
            confirmButton = {
                TextButton(
                    onClick = {
                        confirmingRevoke = false
                        onAction(HostPageAction.Revoke(host.hostId, othersToo))
                    },
                    modifier = Modifier.testTag(HostPageTags.REVOKE_CONFIRM),
                ) {
                    Text(
                        text = stringResource(R.string.host_page_revoke_confirm),
                        style = AmuxTheme.typography.bodyEmphasis,
                        color = colors.removed,
                    )
                }
            },
            dismissButton = {
                TextButton(
                    onClick = { confirmingRevoke = false },
                    modifier = Modifier.testTag(HostPageTags.REVOKE_CANCEL),
                ) {
                    Text(
                        text = stringResource(R.string.action_cancel),
                        style = AmuxTheme.typography.body,
                        color = colors.inkMuted,
                    )
                }
            },
        )
    }

    state.unpairFailure?.let { why ->
        AlertDialog(
            onDismissRequest = { onAction(HostPageAction.DismissFailure) },
            containerColor = colors.raised,
            titleContentColor = colors.ink,
            textContentColor = colors.inkMuted,
            modifier = Modifier.testTag(HostPageTags.REVOKE_FAILED),
            title = {
                Text(
                    text = stringResource(R.string.host_page_revoke_failed_title),
                    style = AmuxTheme.typography.identifier,
                )
            },
            text = {
                Text(
                    text = stringResource(R.string.host_page_revoke_failed_detail, why),
                    style = AmuxTheme.typography.detail,
                    color = colors.inkMuted,
                )
            },
            confirmButton = {
                TextButton(onClick = { onAction(HostPageAction.DismissFailure) }) {
                    Text(
                        text = stringResource(R.string.action_ok),
                        style = AmuxTheme.typography.bodyEmphasis,
                        color = colors.ink,
                    )
                }
            },
        )
    }
}

/**
 * A device nobody paired: what it is, what pairing gives, and the two things
 * to do with it.
 */
@Composable
private fun OfferedDevice(
    host: HostView,
    nowMs: Long,
    onAction: (HostPageAction) -> Unit,
    modifier: Modifier = Modifier,
) {
    val colors = AmuxTheme.colors
    val needsPro = host.line == DeviceLine.NeedsPro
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
                Icon(
                    icon = deviceGlyph(host.platform),
                    contentDescription = null,
                    tint = colors.ink,
                    modifier = Modifier.size(30.dp),
                )
            }
            Text(
                text = PlaceNames.host(host.name),
                style = AmuxTheme.typography.screenTitle,
                color = colors.ink,
                textAlign = TextAlign.Center,
            )
            Text(
                text = listOfNotNull(host.platform?.label, DeviceWords.line(host, nowMs)).joinToString(" · "),
                style = AmuxTheme.typography.detail,
                color = colors.inkMuted,
                modifier = Modifier
                    .semantics { stateDescription = host.line.driverName }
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
            if (host.place == DevicePlace.IGNORED) {
                AmuxActionButton(
                    label = stringResource(R.string.device_restore),
                    fillWidth = true,
                    onClick = { onAction(HostPageAction.Ignore(host.hostId, ignored = false)) },
                    modifier = Modifier.testTag(HostPageTags.RESTORE),
                )
            } else {
                AmuxActionButton(
                    label = stringResource(if (needsPro) R.string.device_get_pro else R.string.device_pair),
                    fillWidth = true,
                    onClick = {
                        onAction(if (needsPro) HostPageAction.Subscribe else HostPageAction.Pair(host.hostId))
                    },
                    modifier = Modifier.testTag(if (needsPro) HostPageTags.SUBSCRIBE else HostPageTags.PAIR),
                )
                AmuxActionButton(
                    label = stringResource(R.string.device_ignore),
                    kind = ActionButtonKind.Outline,
                    fillWidth = true,
                    onClick = { onAction(HostPageAction.Ignore(host.hostId, ignored = true)) },
                    modifier = Modifier.testTag(HostPageTags.IGNORE),
                )
            }
        }
    }
}

@Composable
internal fun HostFactRow(
    label: String,
    value: String,
    monoValue: Boolean,
    isLargeText: Boolean,
    modifier: Modifier = Modifier,
) {
    val colors = AmuxTheme.colors
    val valueStyle = if (monoValue) AmuxTheme.typography.monoSmall else AmuxTheme.typography.body
    if (isLargeText) {
        Column(
            modifier = modifier
                .fillMaxWidth()
                .padding(horizontal = Space.l, vertical = Space.m),
            verticalArrangement = Arrangement.spacedBy(Space.xxs),
        ) {
            Text(
                text = label,
                style = AmuxTheme.typography.body,
                color = colors.ink,
            )
            Text(
                text = value,
                style = valueStyle,
                color = colors.inkMuted,
            )
        }
    } else {
        Row(
            modifier = modifier
                .fillMaxWidth()
                .padding(horizontal = Space.l, vertical = Space.m),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(Space.m),
        ) {
            Text(
                text = label,
                style = AmuxTheme.typography.body,
                color = colors.ink,
            )
            Spacer(modifier = Modifier.weight(1f))
            Text(
                text = value,
                style = valueStyle,
                color = colors.inkMuted,
                maxLines = 2,
                overflow = TextOverflow.Ellipsis,
            )
        }
    }
}

/** A label over values stacked under it, as the addresses and the fingerprint are. */
@Composable
internal fun StackedLabel(text: String, modifier: Modifier = Modifier) {
    Text(
        text = text,
        style = AmuxTheme.typography.body,
        color = AmuxTheme.colors.ink,
        modifier = modifier
            .fillMaxWidth()
            .padding(start = Space.l, end = Space.l, top = Space.m),
    )
}

@Composable
internal fun CopyableMonoRow(
    value: String,
    copied: Boolean,
    spokenDescription: String,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val colors = AmuxTheme.colors
    val copiedLabel = stringResource(R.string.host_page_copied)
    val effectiveDescription = if (copied) copiedLabel else spokenDescription
    Row(
        modifier = modifier
            .fillMaxWidth()
            .heightIn(min = ThumbTarget.MinSize)
            .clickable(role = Role.Button, onClick = onClick)
            .padding(horizontal = Space.l, vertical = Space.s)
            .semantics { contentDescription = effectiveDescription },
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(Space.m),
    ) {
        Text(
            text = value,
            style = AmuxTheme.typography.monoSmall,
            color = colors.inkMuted,
            modifier = Modifier.weight(1f),
        )
        if (copied) {
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(Space.xs),
                modifier = Modifier.testTag(HostPageTags.COPIED_BADGE),
            ) {
                Icon(
                    icon = AmuxIcon.Check,
                    contentDescription = null,
                    tint = colors.inkMuted,
                    modifier = Modifier.size(IconSize.Inline),
                )
                Text(
                    text = stringResource(R.string.host_page_copied),
                    style = AmuxTheme.typography.caption,
                    color = colors.inkMuted,
                )
            }
        } else {
            Icon(
                icon = AmuxIcon.Copy,
                contentDescription = null,
                tint = colors.inkFaint,
                modifier = Modifier.size(IconSize.Control),
            )
        }
    }
}
