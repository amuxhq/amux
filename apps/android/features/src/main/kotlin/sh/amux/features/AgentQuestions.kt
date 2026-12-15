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
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import sh.amux.appcore.Act
import sh.amux.appcore.AgentQuestion
import sh.amux.appcore.FleetAct
import sh.amux.appcore.NotDone
import sh.amux.appcore.Offer
import sh.amux.design.AmuxTheme
import sh.amux.design.LocalAmuxPhotographed
import sh.amux.words.ChatWords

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
    tags: AgentDialogTags = AgentDialogTags.Home,
) {
    when (question) {
        is AgentQuestion.Settle -> {
            val name = question.card.name.ifEmpty { stringResource(R.string.overview_new_agent) }
            AgentDialog(onDismiss = { press(question.cancel) }) {
                SettleAgentCard(
                    agentName = name,
                    cuts = ChatWords.closeCuts(name, question.warning) ?: "",
                    onDismiss = { press(question.cancel) },
                    onConfirm = { press(question.settle) },
                    tags = tags,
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
                    onDismiss = { press(question.cancel) },
                    // What is discarded was settled by the question as it was read.
                    onConfirm = { press(question.delete) },
                    tags = tags,
                )
            }
        }
        is AgentQuestion.Rename -> AgentDialog(onDismiss = { press(question.cancel) }) {
            RenameQuestionCard(question, profile, press, act, tags)
        }
    }
}

@Composable
private fun RenameQuestionCard(
    question: AgentQuestion.Rename,
    profile: sh.amux.wire.ByteKey,
    press: (Offer) -> Unit,
    act: (Act) -> Unit,
    tags: AgentDialogTags,
) {
    val colors = AmuxTheme.colors
    val field = rememberCoreField(given = { question.name }) { words, rev ->
        act(Act.Fleet(profile, FleetAct.Name(words, rev)))
    }
    val focus = remember { FocusRequester() }
    val photographed = LocalAmuxPhotographed.current
    LaunchedEffect(focus) { if (!photographed) focus.requestFocus() }
    val name = question.card.name.ifEmpty { stringResource(R.string.overview_new_agent) }
    AgentDialogCard(
        title = stringResource(R.string.agent_rename_title, name),
        modifier = Modifier.testTag(tags.renameDialog),
        buttons = {
            DialogTextButton(label = stringResource(R.string.action_cancel), onClick = { press(question.cancel) })
            DialogTextButton(
                label = stringResource(R.string.agent_rename_confirm),
                emphasis = true,
                enabled = question.rename.act != null,
                onClick = { press(question.rename) },
                modifier = Modifier.testTag(tags.renameConfirm),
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
            keyboardActions = KeyboardActions(onDone = { press(question.rename) }),
            colors = amuxTextFieldColors(),
            modifier = Modifier
                .fillMaxWidth()
                .focusRequester(focus)
                .testTag(tags.renameField),
        )
        question.refused?.let { why ->
            Text(
                text = notDone(why),
                style = AmuxTheme.typography.detail,
                color = colors.accent,
                modifier = Modifier.testTag(tags.renameProblem),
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
