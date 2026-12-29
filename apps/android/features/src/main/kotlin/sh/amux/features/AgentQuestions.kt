package sh.amux.features

import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import sh.amux.appcore.Act
import sh.amux.appcore.AgentQuestion
import sh.amux.appcore.Edit
import sh.amux.appcore.FleetAct
import sh.amux.appcore.GivenView
import sh.amux.appcore.NotDone
import sh.amux.appcore.Offer
import sh.amux.design.AmuxTheme

/**
 * What the core asks before it does something to an agent, wherever the
 * person is: settling one in the middle of something, its new name, or
 * deleting it. Every answer presses one of the question's offers; [profile]
 * is the profile the agent is of, for the name as it is typed.
 */
@Composable
fun AgentQuestionDialog(
    question: AgentQuestion,
    profile: sh.amux.wire.ByteKey,
    press: (Offer) -> Unit,
    act: (Act) -> Unit,
) {
    when (question) {
        is AgentQuestion.Settle -> {
            val name = question.card.name.ifEmpty { stringResource(R.string.overview_new_agent) }
            AgentDialog(onDismiss = { press(question.cancel) }) {
                SettleAgentCard(
                    agentName = name,
                    cuts = ChatWords.closeCuts(name, question.warning),
                    // A provider's own subagent takes no messages, so it is not said to lose any.
                    endsForGood = question.card.providerName
                        .takeUnless { question.warning.resumable || question.warning.providerSubagent },
                    onDismiss = { press(question.cancel) },
                    onConfirm = { press(question.settle) },
                )
            }
        }
        is AgentQuestion.Delete -> {
            val name = question.card.name.ifEmpty { stringResource(R.string.overview_new_agent) }
            AgentDialog(onDismiss = { press(question.cancel) }) {
                DeleteAgentCard(
                    agentName = name,
                    descendants = question.card.descendants.toInt(),
                    warning = question.warning,
                    copies = question.copies,
                    sandbox = question.sandbox,
                    onDismiss = { press(question.cancel) },
                    // What is discarded was settled by the question as it was read.
                    onConfirm = { press(question.delete) },
                )
            }
        }
        is AgentQuestion.Rename -> AgentDialog(onDismiss = { press(question.cancel) }) {
            RenameQuestionCard(question, profile, press, act)
        }
    }
}

@Composable
private fun RenameQuestionCard(
    question: AgentQuestion.Rename,
    profile: sh.amux.wire.ByteKey,
    press: (Offer) -> Unit,
    act: (Act) -> Unit,
) {
    val name = question.card.name.ifEmpty { stringResource(R.string.overview_new_agent) }
    NameCard(
        title = stringResource(R.string.agent_rename_title, name),
        given = { question.name },
        typed = { act(Act.Fleet(profile, FleetAct.Name(it))) },
        rename = question.rename,
        cancel = question.cancel,
        press = press,
        problem = question.refused?.let { notDone(it) },
    )
}

/** Asks for a new name for something: what is written goes to the core as it is typed. */
@Composable
internal fun NameCard(
    title: String,
    given: () -> GivenView?,
    typed: (Edit) -> Unit,
    rename: Offer,
    cancel: Offer,
    press: (Offer) -> Unit,
    problem: String? = null,
) {
    val colors = AmuxTheme.colors
    val field = rememberCoreField(given = given, typed = typed)
    val focus = remember { FocusRequester() }
    LaunchedEffect(focus) { focus.requestFocus() }
    AgentDialogCard(
        title = title,
        buttons = {
            DialogTextButton(label = stringResource(R.string.action_cancel), onClick = { press(cancel) })
            DialogTextButton(
                label = stringResource(R.string.agent_rename_confirm),
                emphasis = true,
                enabled = rename.act != null,
                onClick = { press(rename) },
            )
        },
    ) {
        OutlinedTextField(
            value = field.value,
            onValueChange = field::edited,
            singleLine = true,
            label = { Text(text = stringResource(R.string.agent_rename_label)) },
            textStyle = AmuxTheme.typography.mono.copy(color = colors.ink),
            keyboardOptions = KeyboardOptions(
                capitalization = KeyboardCapitalization.None,
                autoCorrectEnabled = false,
                imeAction = ImeAction.Done,
            ),
            keyboardActions = KeyboardActions(onDone = { press(rename) }),
            colors = amuxTextFieldColors(),
            modifier = Modifier
                .fillMaxWidth()
                .focusRequester(focus),
        )
        problem?.let { why ->
            Text(
                text = why,
                style = AmuxTheme.typography.detail,
                color = colors.accent,
            )
        }
    }
}

/** Why something asked of an agent was not done, in a sentence. */
@Composable
fun notDone(why: NotDone): String = when (why) {
    NotDone.Unreachable -> stringResource(R.string.agent_not_done_unreachable)
    NotDone.MayHaveBeen -> stringResource(R.string.agent_not_done_unsure)
    is NotDone.NotCarried -> why.v1
    is NotDone.Unpaired -> why.v1
    is NotDone.Refused -> why.v1
}
