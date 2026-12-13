package sh.amux.features

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import sh.amux.design.AmuxIcon
import sh.amux.design.AmuxTheme
import sh.amux.design.Icon
import sh.amux.design.Space
import sh.amux.design.backdrop
import sh.amux.design.thumbTarget
import sh.amux.uiview.PairEnd
import sh.amux.uiview.RowState
import sh.amux.wire.Platform
import sh.amux.words.OthersWords

/**
 * Pairing with one device, from pressing Pair or scanning its code until the
 * two trust each other.
 *
 * Both devices show one number, and a person at each says it is the same: a
 * machine in the middle would make the two differ. A scanned code already
 * proved which device showed it, so then there is no number and nobody to
 * wait for, only the question whether to pair.
 */
@Composable
fun PairingModalSheet(
    state: PairingSheetState,
    onAction: (PairingAction) -> Unit,
) {
    AmuxSheet(onDismissRequest = { onAction(PairingAction.Close) }) {
        PairingSheetContent(state = state, onAction = onAction)
    }
}

/**
 * Pure Compose body of the pairing sheet. Exposed directly so headless
 * Storybook and Robolectric tests can render every pairing phase cleanly.
 */
@Composable
fun PairingSheetContent(
    state: PairingSheetState,
    onAction: (PairingAction) -> Unit,
    modifier: Modifier = Modifier,
) {
    val needsAccount = state.phase as? PairingPhaseUi.NeedsAccount
    Column(
        modifier = modifier
            .fillMaxWidth()
            .background(AmuxTheme.backdrop)
            .padding(bottom = Space.xl)
            .semantics { reportedValue = state.phase.reading }
            .testTag(if (needsAccount != null) TestTags.PAIR_NEEDS_ACCOUNT_SHEET else TestTags.PAIR_SHEET),
    ) {
        // The heading below names the device; this one is the way out.
        AmuxSheetHeader(
            title = if (needsAccount != null) stringResource(R.string.pairing_title_generic) else "",
            subtitle = null,
            onClose = { onAction(PairingAction.Close) },
            closeModifier = Modifier.testTag(TestTags.PAIRING_CLOSE),
        )
        // Scrolls, so at the largest text or in landscape the buttons that
        // decide the pairing stay reachable under the number above them.
        Box(
            modifier = Modifier
                .fillMaxWidth()
                .verticalScroll(rememberScrollState())
                .padding(horizontal = Space.margin, vertical = Space.l),
        ) {
            if (needsAccount != null) {
                NeedsAccountContent(
                    signingIn = needsAccount.signingIn,
                    onSignIn = { onAction(PairingAction.SignIn) },
                    onCancel = { onAction(PairingAction.Close) },
                )
            } else {
                PairContent(state, onAction)
            }
        }
    }
}

/** The phase as the phones' journeys read it. */
private val PairingPhaseUi.reading: String
    get() = when (this) {
        PairingPhaseUi.Connecting -> "connecting"
        is PairingPhaseUi.Comparing -> "comparing"
        is PairingPhaseUi.Waiting -> "waiting"
        is PairingPhaseUi.Paired -> "paired"
        is PairingPhaseUi.Ended -> "ended"
        is PairingPhaseUi.NeedsAccount -> ""
    }

@Composable
private fun PairContent(state: PairingSheetState, onAction: (PairingAction) -> Unit) {
    val colors = AmuxTheme.colors
    val typography = AmuxTheme.typography
    val phase = state.phase
    val name = state.name ?: stringResource(R.string.pairing_device_fallback)
    val paired = phase is PairingPhaseUi.Paired
    val digits = (phase as? PairingPhaseUi.Comparing)?.digits ?: (phase as? PairingPhaseUi.Waiting)?.digits
    Column(
        modifier = Modifier.fillMaxWidth(),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(Space.m),
    ) {
        Box(
            modifier = Modifier
                .size(68.dp)
                .clip(RoundedCornerShape(20.dp))
                .background(colors.sunken),
            contentAlignment = Alignment.Center,
        ) {
            Icon(
                icon = if (paired) AmuxIcon.Check else deviceIcon(state.machine?.platform),
                contentDescription = null,
                tint = if (paired) colors.added else colors.ink,
                modifier = Modifier.size(30.dp),
            )
        }
        Text(
            text = pairingTitle(phase, name),
            style = typography.screenTitle,
            color = colors.ink,
            textAlign = TextAlign.Center,
            modifier = Modifier
                .semantics { reportedValue = name }
                .testTag(TestTags.PAIR_NAME),
        )
        if (digits != null) PairingNumber(digits)
        pairingDetail(state, name)?.let { detail ->
            Text(
                text = detail,
                style = typography.body,
                color = colors.inkMuted,
                textAlign = TextAlign.Center,
                modifier = Modifier
                    .semantics { reportedValue = detail }
                    .testTag(TestTags.PAIR_DETAIL),
            )
        }
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .padding(top = Space.l),
            horizontalAlignment = Alignment.CenterHorizontally,
            verticalArrangement = Arrangement.spacedBy(Space.m),
        ) {
            PairFoot(state, name, onAction)
        }
    }
}

private fun deviceIcon(platform: Platform?): AmuxIcon = when (platform) {
    Platform.LINUX -> AmuxIcon.Server
    Platform.IOS, Platform.ANDROID -> AmuxIcon.Phone
    Platform.WINDOWS, Platform.MACOS, Platform.UNSPECIFIED, null -> AmuxIcon.Desktop
}

@Composable
private fun pairingTitle(phase: PairingPhaseUi, name: String): String = stringResource(
    when (phase) {
        is PairingPhaseUi.Paired -> R.string.pairing_title_paired
        is PairingPhaseUi.Comparing ->
            if (phase.digits == null) R.string.pairing_title_scanned else R.string.pairing_title_pairing
        is PairingPhaseUi.Ended -> R.string.pairing_title_ended
        else -> R.string.pairing_title_pairing
    },
    name,
)

@Composable
private fun pairingDetail(state: PairingSheetState, name: String): String? = when (val phase = state.phase) {
    is PairingPhaseUi.Comparing ->
        if (phase.digits == null) {
            stringResource(R.string.pairing_scanned_detail)
        } else {
            stringResource(R.string.pairing_compare, name)
        }
    is PairingPhaseUi.Waiting -> phase.digits?.let { stringResource(R.string.pairing_compare, name) }
    is PairingPhaseUi.Paired -> listOfNotNull(
        stringResource(R.string.pairing_paired_detail),
        phase.introducing.takeIf { it.isNotEmpty() }?.let(OthersWords.Pair::will),
    ).joinToString(" ")
    is PairingPhaseUi.Ended ->
        // The likely causes in one breath, and the way round them.
        if (phase.end == PairEnd.Unreachable && state.scanned) {
            stringResource(R.string.pairing_ended_unreachable_scanned, name)
        } else {
            pairingEnded(phase.end, name)
        }
    PairingPhaseUi.Connecting, is PairingPhaseUi.NeedsAccount -> null
}

/**
 * Why a pairing this phone started came to nothing.
 *
 * A person who said not now and one who ignores this phone read the same, so
 * being ignored is never given away.
 */
@Composable
private fun pairingEnded(end: PairEnd, name: String): String = when (end) {
    PairEnd.SaidNo -> stringResource(R.string.pairing_ended_said_no, name)
    PairEnd.Busy -> stringResource(R.string.pairing_ended_busy, name)
    PairEnd.Unanswered -> stringResource(R.string.pairing_ended_unanswered, name)
    PairEnd.Unreachable -> stringResource(R.string.pairing_ended_unreachable, name)
    PairEnd.TooOld -> stringResource(R.string.pairing_ended_too_old, name)
    PairEnd.NeedsPro -> stringResource(R.string.pairing_ended_needs_pro, name)
    is PairEnd.AlreadyPaired -> end.words
    PairEnd.CodeUsed -> stringResource(R.string.pairing_ended_code_used, name)
    PairEnd.ThisDevice -> stringResource(R.string.pairing_ended_this_device)
    PairEnd.Withdrawn -> stringResource(R.string.pairing_ended_withdrawn)
    is PairEnd.Failed ->
        if (end.words.isEmpty()) {
            stringResource(R.string.pairing_ended_failed, name)
        } else {
            stringResource(R.string.pairing_ended_failed_words, name, end.words)
        }
}

/** Asking the same device again can come out differently. */
private val PairEnd.worthAnother: Boolean
    get() = when (this) {
        PairEnd.SaidNo, PairEnd.Busy, PairEnd.Unanswered, PairEnd.Unreachable, PairEnd.Withdrawn, is PairEnd.Failed -> true
        PairEnd.TooOld, PairEnd.NeedsPro, is PairEnd.AlreadyPaired, PairEnd.CodeUsed, PairEnd.ThisDevice -> false
    }

/** The number both devices show, in two groups of three as people read it. */
@Composable
private fun PairingNumber(digits: String) {
    val label = stringResource(R.string.pairing_number_label)
    // Said digit by digit, not as hundreds of thousands.
    val spoken = stringResource(
        R.string.pairing_number_spoken,
        digits.filter(Char::isDigit).toCharArray().joinToString(" "),
    )
    Text(
        text = digits,
        style = AmuxTheme.typography.screenTitle.copy(
            fontSize = 44.sp,
            lineHeight = 52.sp,
            fontWeight = FontWeight.SemiBold,
            fontFeatureSettings = "tnum",
        ),
        color = AmuxTheme.colors.ink,
        maxLines = 1,
        modifier = Modifier
            .semantics {
                contentDescription = spoken
                reportedLabel = label
                reportedValue = digits.filter(Char::isDigit)
            }
            .testTag(TestTags.PAIR_NUMBER),
    )
}

@Composable
private fun PairFoot(state: PairingSheetState, name: String, onAction: (PairingAction) -> Unit) {
    when (val phase = state.phase) {
        PairingPhaseUi.Connecting -> {
            WaitingLine(stringResource(R.string.pairing_connecting), TestTags.PAIR_CONNECTING)
            PairButton(R.string.action_cancel, TestTags.PAIR_CANCEL, ActionButtonKind.Outline) {
                onAction(PairingAction.Close)
            }
        }
        is PairingPhaseUi.Comparing -> {
            val words = if (phase.digits == null) R.string.pairing_button_pair else R.string.pairing_button_match
            var introduce by remember(phase.others) { mutableStateOf(phase.others.on) }
            OthersTick(
                what = OthersWords.Pair,
                names = phase.others.names,
                on = introduce,
                onChange = { introduce = it },
                modifier = Modifier.testTag(TestTags.PAIR_OTHERS),
            )
            PairButton(words, TestTags.PAIR_MATCH) { onAction(PairingAction.Agree(introduce)) }
            if (phase.digits != null) NothingThere(name)
        }
        is PairingPhaseUi.Waiting -> {
            WaitingLine(stringResource(R.string.pairing_waiting, name), TestTags.PAIR_WAITING)
            NothingThere(name)
        }
        is PairingPhaseUi.Paired ->
            PairButton(R.string.action_done, TestTags.PAIR_DONE) { onAction(PairingAction.Close) }
        is PairingPhaseUi.Ended -> when {
            phase.end == PairEnd.NeedsPro -> {
                PairButton(R.string.pairing_button_get_pro, TestTags.PAIR_SUBSCRIBE) { onAction(PairingAction.Subscribe) }
                PairButton(R.string.pairing_button_not_now, TestTags.PAIR_BACK, ActionButtonKind.Outline) {
                    onAction(PairingAction.Close)
                }
            }
            phase.end == PairEnd.Unreachable && state.scanned -> {
                PairButton(R.string.pairing_button_through_account, TestTags.PAIR_THROUGH_ACCOUNT) {
                    onAction(PairingAction.PairThroughAccount)
                }
                PairButton(R.string.action_try_again, TestTags.PAIR_AGAIN, ActionButtonKind.Outline) {
                    onAction(PairingAction.Again)
                }
            }
            else -> {
                if (phase.end.worthAnother) {
                    PairButton(R.string.action_try_again, TestTags.PAIR_AGAIN) { onAction(PairingAction.Again) }
                }
                PairButton(R.string.action_close, TestTags.PAIR_BACK, ActionButtonKind.Outline) {
                    onAction(PairingAction.Close)
                }
            }
        }
        is PairingPhaseUi.NeedsAccount -> Unit
    }
}

@Composable
private fun PairButton(
    words: Int,
    tag: String,
    kind: ActionButtonKind = ActionButtonKind.Primary,
    onClick: () -> Unit,
) {
    AmuxActionButton(
        label = stringResource(words),
        kind = kind,
        fillWidth = true,
        onClick = onClick,
        modifier = Modifier.testTag(tag),
    )
}

@Composable
private fun NothingThere(name: String) {
    Text(
        text = stringResource(R.string.pairing_nothing_there, name),
        style = AmuxTheme.typography.detail,
        color = AmuxTheme.colors.inkFaint,
        textAlign = TextAlign.Center,
    )
}

/** Something under way that the sheet waits on. */
@Composable
private fun WaitingLine(words: String, tag: String) {
    Row(
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(Space.s),
        modifier = Modifier
            .thumbTarget()
            .testTag(tag),
    ) {
        AmuxStateMark(state = RowState.Working, size = 10.dp)
        Text(text = words, style = AmuxTheme.typography.bodyEmphasis, color = AmuxTheme.colors.inkMuted)
    }
}

@Composable
private fun NeedsAccountContent(
    signingIn: Boolean,
    onSignIn: () -> Unit,
    onCancel: () -> Unit,
) {
    val colors = AmuxTheme.colors
    Column(
        modifier = Modifier.fillMaxWidth(),
        verticalArrangement = Arrangement.spacedBy(Space.m),
    ) {
        Column(verticalArrangement = Arrangement.spacedBy(Space.xs)) {
            Text(
                text = stringResource(R.string.pairing_needs_account_title),
                style = AmuxTheme.typography.screenTitle,
                color = colors.ink,
            )
            Text(
                text = stringResource(R.string.pairing_needs_account_detail),
                style = AmuxTheme.typography.body,
                color = colors.inkMuted,
            )
        }
        Column(verticalArrangement = Arrangement.spacedBy(Space.m)) {
            if (signingIn) {
                WaitingLine(stringResource(R.string.callout_signing_in), TestTags.PAIR_NEEDS_ACCOUNT_SIGN_IN)
            } else {
                AmuxActionButton(
                    label = stringResource(R.string.callout_sign_in),
                    kind = ActionButtonKind.Accent,
                    fillWidth = true,
                    onClick = onSignIn,
                    modifier = Modifier.testTag(TestTags.PAIR_NEEDS_ACCOUNT_SIGN_IN),
                )
            }
            AmuxActionButton(
                label = stringResource(R.string.pairing_button_not_now),
                kind = ActionButtonKind.Outline,
                fillWidth = true,
                onClick = onCancel,
                modifier = Modifier.testTag(TestTags.PAIR_NEEDS_ACCOUNT_CANCEL),
            )
            Text(
                text = stringResource(R.string.pairing_needs_account_kept),
                style = AmuxTheme.typography.detail,
                color = colors.inkMuted,
            )
        }
    }
}
