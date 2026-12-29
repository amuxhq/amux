package sh.amux.features

import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.heading
import sh.amux.design.Backdrop
import sh.amux.design.ProvideAmuxBackdrop
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.material3.AlertDialogDefaults
import androidx.compose.material3.BasicAlertDialog
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.window.DialogProperties
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import sh.amux.design.AmuxTheme
import sh.amux.design.Space
import sh.amux.appcore.SandboxGoes
import sh.amux.uistate.DeleteWarning

/** Asks before an agent in the middle of something is settled. */
@Composable
internal fun SettleAgentCard(
    agentName: String,
    cuts: String?,
    endsForGood: String?,
    onDismiss: () -> Unit,
    onConfirm: () -> Unit,
) {
    val colors = AmuxTheme.colors
    AgentDialogCard(
        title = stringResource(R.string.agent_settle_title, agentName),
        buttons = {
            DialogTextButton(label = stringResource(R.string.action_cancel), onClick = onDismiss)
            DialogTextButton(
                label = stringResource(R.string.agent_settle_confirm),
                emphasis = true,
                destructive = true,
                onClick = onConfirm,
            )
        },
    ) {
        if (cuts != null) {
            Text(text = cuts, style = AmuxTheme.typography.detail, color = colors.ink)
        }
        ConsequenceRow(kept = false, text = stringResource(R.string.agent_settle_stops_now))
        if (endsForGood != null) {
            ConsequenceRow(kept = false, text = stringResource(R.string.agent_settle_ends, endsForGood))
        }
        val keeps = if (endsForGood != null) R.string.agent_settle_keeps_chat else R.string.agent_settle_keeps
        ConsequenceRow(kept = true, text = stringResource(keeps))
    }
}

/** Asks before an agent is deleted, and says what goes with it. */
@Composable
internal fun DeleteAgentCard(
    agentName: String,
    onDismiss: () -> Unit,
    onConfirm: (discardingChanges: Boolean) -> Unit,
    descendants: Int = 0,
    warning: DeleteWarning? = null,
    copies: String? = null,
    sandbox: SandboxGoes? = null,
) {
    val lines = DeleteWords.lines(warning)
    AgentDialogCard(
        title = stringResource(R.string.agent_delete_title, agentName),
        buttons = {
            DialogTextButton(label = stringResource(R.string.action_cancel), onClick = onDismiss)
            DialogTextButton(
                label = stringResource(R.string.agent_delete_confirm),
                emphasis = true,
                destructive = true,
                enabled = !DeleteWords.awaitsAnswer(warning) && sandbox?.checking != true,
                onClick = { onConfirm(DeleteWords.discards(warning)) },
            )
        },
    ) {
        if (lines == null && sandbox == null) {
            ConsequenceRow(kept = true, text = stringResource(R.string.agent_delete_edits_stay))
        }
        ConsequenceRow(kept = false, text = stringResource(R.string.agent_delete_chat_goes))
        when {
            descendants == 1 -> ConsequenceRow(
                kept = false,
                text = stringResource(R.string.agent_delete_subagent_goes),
            )
            descendants > 1 -> ConsequenceRow(
                kept = false,
                text = stringResource(R.string.agent_delete_subagents_go, descendants),
            )
        }
        // The sandbox is the last agent's, and goes with it.
        sandbox?.let { goes ->
            ConsequenceRow(kept = false, pending = goes.checking, text = goes.words)
            goes.unpushed.forEach { ConsequenceRow(kept = false, text = it) }
        }
        if (lines != null) {
            // Until the host answers, nothing is said to go but what certainly
            // does, so the workspace line is not yet marked as a loss.
            ConsequenceRow(kept = false, pending = !lines.settled, text = lines.workspace)
            lines.branch?.let { branch ->
                ConsequenceRow(kept = lines.branchKept, text = branch)
            }
            copies?.let { ConsequenceRow(kept = false, text = it) }
        }
    }
}

/**
 * The window an agent dialog's card sits in. The card sets its own width
 * (280 to 560 dp, inset from the screen's edges) rather than the platform's
 * default dialog width: a window sized to its content while the content is
 * sized to the window measures again on every pass and never settles.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun AgentDialog(onDismiss: () -> Unit, content: @Composable () -> Unit) {
    BasicAlertDialog(
        onDismissRequest = onDismiss,
        modifier = Modifier.padding(horizontal = Space.xl),
        properties = DialogProperties(usePlatformDefaultWidth = false),
        content = content,
    )
}

@Composable
internal fun AgentDialogCard(
    title: String,
    modifier: Modifier = Modifier,
    buttons: @Composable () -> Unit,
    body: @Composable ColumnScope.() -> Unit,
) {
    val colors = AmuxTheme.colors
    Surface(
        shape = AlertDialogDefaults.shape,
        color = colors.raised,
        contentColor = colors.ink,
        tonalElevation = AlertDialogDefaults.TonalElevation,
        modifier = modifier.widthIn(min = 280.dp, max = 560.dp),
    ) {
        ProvideAmuxBackdrop(Backdrop.Raised) {
        Column(modifier = Modifier.padding(Space.xl)) {
            // The title heads the dialog's window, so TalkBack's heading
            // navigation lands on it first.
            Text(
                text = title,
                style = AmuxTheme.typography.identifier,
                color = colors.ink,
                modifier = Modifier.semantics { heading() },
            )
            Spacer(modifier = Modifier.height(Space.l))
            Column(verticalArrangement = Arrangement.spacedBy(Space.s), content = body)
            Spacer(modifier = Modifier.height(Space.xl))
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.spacedBy(Space.s, Alignment.End),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                buttons()
            }
        }
        }
    }
}

@Composable
internal fun DialogTextButton(
    label: String,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    emphasis: Boolean = false,
    destructive: Boolean = false,
    enabled: Boolean = true,
) {
    val colors = AmuxTheme.colors
    TextButton(
        onClick = onClick,
        enabled = enabled,
        modifier = modifier,
    ) {
        Text(
            text = label,
            style = if (emphasis) AmuxTheme.typography.bodyEmphasis else AmuxTheme.typography.body,
            color = when {
                !enabled -> colors.inkFaint
                destructive -> colors.removed
                emphasis -> colors.ink
                else -> colors.inkMuted
            },
        )
    }
}
