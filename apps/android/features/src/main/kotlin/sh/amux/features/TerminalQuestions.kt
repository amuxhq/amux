package sh.amux.features

import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import sh.amux.appcore.Act
import sh.amux.appcore.ChatId
import sh.amux.appcore.Offer
import sh.amux.appcore.TerminalsAct
import sh.amux.appcore.TerminalsView
import sh.amux.design.AmuxTheme

/** What a terminal asks before it is done: several lines pasted, its end while a command runs, a new name. */
@Composable
internal fun TerminalQuestions(terminals: TerminalsView, chat: ChatId, with: DrawnWith) {
    val screen = terminals.screen
    screen?.paste?.let { asked ->
        val lines = asked.lines.toInt()
        TerminalQuestion(
            title = stringResource(R.string.terminal_paste_title),
            detail = pluralStringResource(R.plurals.terminal_paste_detail, lines, lines),
            yes = stringResource(R.string.terminal_paste) to asked.paste,
            no = asked.keep,
            press = with.press,
        )
    }
    screen?.ending?.let { asked ->
        TerminalQuestion(
            title = stringResource(R.string.terminal_end_title),
            detail = stringResource(R.string.terminal_end_detail, asked.command),
            yes = stringResource(R.string.terminal_end) to asked.end,
            no = asked.keep,
            warns = true,
            press = with.press,
        )
    }
    terminals.naming?.let { asked ->
        AgentDialog(onDismiss = { with.press(asked.cancel) }) {
            NameCard(
                title = stringResource(R.string.terminal_rename_title),
                given = { asked.name },
                typed = { with.act(Act.Terminals(chat, TerminalsAct.Name(it))) },
                rename = asked.rename,
                cancel = asked.cancel,
                press = with.press,
                tags = AgentDialogTags.Chat,
            )
        }
    }
}

@Composable
private fun TerminalQuestion(
    title: String,
    detail: String,
    yes: Pair<String, Offer>,
    no: Offer,
    press: (Offer) -> Unit,
    warns: Boolean = false,
) {
    val colors = AmuxTheme.colors
    AlertDialog(
        onDismissRequest = { press(no) },
        containerColor = colors.raised,
        titleContentColor = colors.ink,
        textContentColor = colors.inkMuted,
        title = { Text(text = title, style = AmuxTheme.typography.bodyEmphasis) },
        text = { Text(text = detail, style = AmuxTheme.typography.detail) },
        confirmButton = {
            TextButton(onClick = { press(yes.second) }) {
                val ink = if (warns) colors.removed else colors.ink
                Text(text = yes.first, style = AmuxTheme.typography.bodyEmphasis, color = ink)
            }
        },
        dismissButton = {
            TextButton(onClick = { press(no) }) {
                Text(text = stringResource(R.string.action_cancel), style = AmuxTheme.typography.body, color = colors.inkMuted)
            }
        },
    )
}
