package sh.amux.features

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextOverflow
import sh.amux.design.AmuxTheme
import sh.amux.design.Space
import sh.amux.appcore.AskCard
import sh.amux.appcore.AskDraft
import sh.amux.appcore.AskEvent
import sh.amux.appcore.AskMode
import sh.amux.appcore.AskViewState
import sh.amux.appcore.ChoiceOutcome
import sh.amux.words.ChatWords

@Composable
internal fun PlanAskSection(
    card: AskCard,
    draft: AskDraft,
    view: AskViewState,
    dispatch: (AskEvent) -> Unit,
    modifier: Modifier = Modifier,
) {
    val colors = AmuxTheme.colors
    val controls = view.plan ?: return
    val noting = view.mode == AskMode.DENY_NOTE
    BackHandler(enabled = noting) {
        dispatch(AskEvent.CloseDenyNote)
    }

    Column(
        modifier = modifier,
        verticalArrangement = Arrangement.spacedBy(Space.m),
    ) {
        val denyView = view.denyNote
        if (noting && denyView != null) {
            NoteStepSection(
                card = card,
                denyView = denyView,
                note = draft.note,
                dispatch = dispatch,
            )
        } else {
            val switchedIndex = controls.switched
            if (controls.showSwitch && switchedIndex != null) {
                val switchedChoice = card.choices[switchedIndex.toInt()]
                val switchTitle = ChatWords.planSwitch(switchedChoice)
                // One stop for TalkBack: the switch's words and its state.
                AmuxSwitchRow(
                    checked = draft.planAutoAccept,
                    onCheckedChange = { dispatch(AskEvent.SetPlanAutoAccept(it)) },
                    modifier = Modifier
                        .fillMaxWidth()
                        .testTag(AskReviewTags.ASK_PLAN_SWITCH),
                    contentPadding = PaddingValues(vertical = Space.xs),
                    colors = amuxSwitchColors(),
                    spacing = Space.s,
                ) {
                    Column(modifier = Modifier.weight(1f)) {
                        Text(
                            text = switchTitle,
                            style = AmuxTheme.typography.body,
                            color = colors.ink,
                        )
                        Text(
                            text = stringResource(R.string.ask_plan_as_work_starts),
                            style = AmuxTheme.typography.monoSmall,
                            color = colors.inkMuted,
                        )
                    }
                }
            }

            // The only way to approve also changes the permission mode: no
            // switch to offer, so say what Approve will do in its place.
            if (!controls.showSwitch && switchedIndex != null) {
                val outcome = card.choices[switchedIndex.toInt()].outcome as? ChoiceOutcome.ApprovePlan
                if (outcome != null) {
                    Text(
                        text = stringResource(R.string.ask_plan_switches, outcome.modeName.ifEmpty { outcome.mode }),
                        style = AmuxTheme.typography.detail,
                        color = colors.inkMuted,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                        modifier = Modifier.testTag(AskReviewTags.ASK_PLAN_SWITCHES),
                    )
                }
            }

            val approveLabel = controls.activeApprove?.let { stringResource(R.string.ask_plan_approve) }
            val firstOther = controls.denies.firstOrNull()
            AskButtonPair(
                primary = if (controls.activeApprove != null && approveLabel != null) {
                    {
                        AmuxActionButton(
                            label = approveLabel,
                            kind = ActionButtonKind.Primary,
                            fillWidth = true,
                            onClick = { dispatch(AskEvent.ApprovePlan) },
                            modifier = Modifier.testTag(AskReviewTags.ASK_PLAN_APPROVE),
                        )
                    }
                } else {
                    null
                },
                secondary = firstOther?.let { idx ->
                    {
                        val choice = card.choices[idx.toInt()]
                        AmuxActionButton(
                            label = ChatWords.choice(choice),
                            kind = ActionButtonKind.Outline,
                            fillWidth = true,
                            onClick = { dispatch(AskEvent.Choose(idx)) },
                            modifier = Modifier.testTag(AskReviewTags.askChoice(idx.toInt())),
                        )
                    }
                },
            )
        }
    }
}
