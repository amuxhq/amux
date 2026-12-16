package sh.amux.features

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import sh.amux.appvalues.HostView
import sh.amux.design.AmuxIcon
import sh.amux.design.AmuxTheme
import sh.amux.design.Icon
import sh.amux.design.IconSize
import sh.amux.design.Space
import sh.amux.design.ThumbTarget
import sh.amux.appcore.DeviceLine
import sh.amux.appcore.DevicePlace
import sh.amux.wire.ByteKey
import sh.amux.wire.Platform
import sh.amux.words.DeviceWords
import sh.amux.words.online

/** What stands at the end of a [DeviceRow]. */
internal sealed interface DeviceRowEnd {
    /** The row opens the device's page; [new] marks one nobody has looked at yet. */
    data class Opens(val new: Boolean) : DeviceRowEnd
    data class Button(val label: String, val tag: String, val onClick: () -> Unit) : DeviceRowEnd
}

/** Where a device row's name starts inside its card: past its glyph. */
internal val DeviceRowTextInset = 48.dp

/**
 * One device on a list: what it is, its name, and how it stands with this
 * phone, with the one thing there is to do about it at the end of the row.
 *
 * The Devices tab and the empty home screen draw the same row, so a device
 * found before anything is paired looks as it will once something is.
 */
@Composable
internal fun DeviceRow(
    host: HostView,
    nowMs: Long,
    end: DeviceRowEnd,
    onOpen: () -> Unit,
    modifier: Modifier = Modifier,
    onHome: Boolean = false,
    otherActions: List<CustomAccessibilityAction> = emptyList(),
) = DeviceRow(
    id = host.hostId,
    name = host.name,
    platform = host.platform,
    line = DeviceWords.line(host, nowMs),
    present = present(host.place, host.line, host.online),
    end = end,
    onOpen = onOpen,
    modifier = modifier,
    onHome = onHome,
    otherActions = otherActions,
)

/** The same row, for a device on the core's list. */
@Composable
internal fun DeviceRow(
    row: sh.amux.appcore.DeviceRow,
    nowMs: Long,
    end: DeviceRowEnd,
    onOpen: () -> Unit,
    modifier: Modifier = Modifier,
    otherActions: List<CustomAccessibilityAction> = emptyList(),
    onHome: Boolean = false,
) = DeviceRow(
    id = row.host,
    name = row.name,
    platform = row.platform,
    line = DeviceWords.line(row, nowMs),
    present = present(row.place, row.line, row.line.connected),
    end = end,
    onOpen = onOpen,
    modifier = modifier,
    otherActions = otherActions,
    onHome = onHome,
)

/** A link stands to it now, over a route the line names. */
internal val DeviceLine.connected: Boolean
    get() = when (this) {
        DeviceLine.Local, DeviceLine.Direct, DeviceLine.Ssh, DeviceLine.Relayed, DeviceLine.Online -> true
        else -> false
    }

/**
 * Something can be done with it now, or is about to be possible: it answers,
 * or it is there to pair with. Anything else reads quieter.
 */
private fun present(place: DevicePlace, line: DeviceLine, online: Boolean): Boolean = when (place) {
    DevicePlace.THIS_DEVICE, DevicePlace.READY -> true
    DevicePlace.PAIRED -> online || line == DeviceLine.Connecting
    DevicePlace.IGNORED -> false
}

@Composable
private fun DeviceRow(
    id: ByteKey,
    name: String,
    platform: Platform?,
    line: String,
    present: Boolean,
    end: DeviceRowEnd,
    onOpen: () -> Unit,
    modifier: Modifier,
    onHome: Boolean = false,
    otherActions: List<CustomAccessibilityAction>,
) {
    val colors = AmuxTheme.colors
    val spoken = stringResource(R.string.device_row_spoken, name, line)
    Row(
        modifier = modifier.fillMaxWidth(),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Row(
            modifier = Modifier
                .weight(1f)
                .heightIn(min = 56.dp)
                .clickable(role = Role.Button, onClick = onOpen)
                .semantics(mergeDescendants = true) {
                    contentDescription = spoken
                    if (otherActions.isNotEmpty()) customActions = otherActions
                }
                .padding(start = Space.l, end = if (end is DeviceRowEnd.Opens) Space.l else Space.s)
                .padding(vertical = Space.m)
                .testTag(if (onHome) TestTags.homeDevice(id) else TestTags.hostsRow(id)),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(Space.m),
        ) {
            Icon(
                icon = deviceGlyph(platform),
                contentDescription = null,
                tint = if (present) colors.inkMuted else colors.inkFaint,
                modifier = Modifier.size(IconSize.Row),
            )
            Column(
                modifier = Modifier.weight(1f),
                verticalArrangement = Arrangement.spacedBy(Space.xxs),
            ) {
                Text(
                    text = name,
                    style = AmuxTheme.typography.identifier,
                    color = if (present) colors.ink else colors.inkMuted,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
                Text(
                    text = line,
                    style = AmuxTheme.typography.detail,
                    color = colors.inkMuted,
                )
            }
            if (end is DeviceRowEnd.Opens) {
                if (end.new) AmuxAttentionDot()
                AmuxDisclosureChevron()
            }
        }
        if (end is DeviceRowEnd.Button) DeviceRowButton(end, name)
    }
}

/** A quiet capsule whose touch target is the row's height. */
@Composable
private fun DeviceRowButton(end: DeviceRowEnd.Button, device: String) {
    val colors = AmuxTheme.colors
    val spoken = stringResource(R.string.device_row_button_spoken, end.label, device)
    Box(
        modifier = Modifier
            .heightIn(min = ThumbTarget.MinSize)
            .clickable(role = Role.Button, onClick = end.onClick)
            .semantics { contentDescription = spoken }
            .padding(start = Space.xs, end = Space.l)
            .testTag(end.tag),
        contentAlignment = Alignment.Center,
    ) {
        Text(
            text = end.label,
            style = AmuxTheme.typography.detail.copy(fontWeight = FontWeight.SemiBold),
            color = colors.ink,
            modifier = Modifier
                .clip(CircleShape)
                .background(colors.sunken)
                .padding(horizontal = 14.dp, vertical = Space.s),
        )
    }
}

/**
 * What can be done with a device nobody paired: pair it, or, when only the
 * relay reaches it and the plan does not carry that, subscribe.
 */
@Composable
internal fun deviceOffer(
    host: HostView,
    onPair: () -> Unit,
    onSubscribe: () -> Unit,
    onHome: Boolean = false,
): DeviceRowEnd.Button {
    val id = host.hostId
    return if (host.line == DeviceLine.NeedsPro) {
        val tag = if (onHome) TestTags.homeSubscribe(id) else TestTags.hostsSubscribe(id)
        DeviceRowEnd.Button(stringResource(R.string.device_get_pro), tag, onSubscribe)
    } else {
        val tag = if (onHome) TestTags.homePair(id) else TestTags.hostsPair(id)
        DeviceRowEnd.Button(stringResource(R.string.device_pair), tag, onPair)
    }
}

/** The device drawn as the kind of device it said it was. */
internal fun deviceGlyph(platform: Platform?): AmuxIcon = when (platform) {
    Platform.LINUX -> AmuxIcon.Server
    Platform.IOS, Platform.ANDROID -> AmuxIcon.Phone
    Platform.WINDOWS, Platform.MACOS, Platform.UNSPECIFIED, null -> AmuxIcon.Desktop
}
