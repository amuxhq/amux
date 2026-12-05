package sh.amux.features

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import sh.amux.design.AmuxTheme
import sh.amux.design.Space
import sh.amux.uiview.AskBody
import sh.amux.uiview.AskCard
import sh.amux.uiview.AskDraft
import sh.amux.uiview.AskEvent
import sh.amux.uiview.AskMode
import sh.amux.uiview.AskViewState
import sh.amux.words.ChatWords
import sh.amux.words.OpenableLink

@Composable
internal fun LinkAskSection(
    card: AskCard,
    link: AskBody.Link,
    draft: AskDraft,
    view: AskViewState,
    dispatch: (AskEvent) -> Unit,
    onOpenUrl: (String) -> Unit,
    modifier: Modifier = Modifier,
) {
    if (view.mode == AskMode.DENY_NOTE && view.denyNote != null) {
        NoteStepSection(
            card = card,
            denyView = view.denyNote!!,
            note = draft.note,
            dispatch = dispatch,
        )
        return
    }
    val controls = view.link ?: return
    val openable = remember(link.url) { OpenableLink.parse(link.url) }

    Column(
        modifier = modifier,
        verticalArrangement = Arrangement.spacedBy(Space.m),
    ) {
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .weight(1f, fill = false)
                .verticalScroll(rememberScrollState()),
            verticalArrangement = Arrangement.spacedBy(Space.m),
        ) {
            if (link.message.isNotEmpty()) {
                AskWhyText(text = link.message)
            }
            AskSubjectBox(text = link.url, maxLines = 3)
            if (link.localPage) {
                AskWhyText(text = stringResource(R.string.ask_link_local_page))
            }
        }

        if (controls.showOpen && !controls.opened && openable != null) {
            AmuxActionButton(
                label = stringResource(R.string.ask_link_open),
                kind = ActionButtonKind.Primary,
                fillWidth = true,
                onClick = {
                    dispatch(AskEvent.MarkLinkOpened)
                    onOpenUrl(openable.url)
                },
                modifier = Modifier.testTag(AskReviewTags.ASK_LINK_OPEN),
            )
        }

        AskButtonPair(
            primary = controls.done?.let { idx ->
                {
                    AmuxActionButton(
                        label = ChatWords.choice(card.choices[idx.toInt()]),
                        kind = if (controls.opened) ActionButtonKind.Primary else ActionButtonKind.Outline,
                        fillWidth = true,
                        onClick = { dispatch(AskEvent.Choose(idx)) },
                        modifier = Modifier.testTag(AskReviewTags.askChoice(idx.toInt())),
                    )
                }
            },
            secondary = controls.declines.firstOrNull()?.let { idx ->
                {
                    AmuxActionButton(
                        label = ChatWords.choice(card.choices[idx.toInt()]),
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

@Composable
internal fun AccessAskSection(
    card: AskCard,
    access: AskBody.Access,
    draft: AskDraft,
    view: AskViewState,
    dispatch: (AskEvent) -> Unit,
    modifier: Modifier = Modifier,
) {
    val colors = AmuxTheme.colors
    val controls = view.access ?: return
    val howLong = stringResource(R.string.ask_access_how_long)

    Column(
        modifier = modifier,
        verticalArrangement = Arrangement.spacedBy(Space.m),
    ) {
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .weight(1f, fill = false)
                .verticalScroll(rememberScrollState()),
            verticalArrangement = Arrangement.spacedBy(Space.m),
        ) {
            if (access.reason.isNotEmpty()) {
                AskWhyText(text = access.reason)
            }
            val hasFacts = access.write.isNotEmpty() || access.read.isNotEmpty() || access.network
            if (hasFacts) {
                Column(
                    modifier = Modifier
                        .fillMaxWidth()
                        .clip(RoundedCornerShape(AmuxTheme.metrics.controlRadius))
                        .background(colors.sunken)
                        .padding(horizontal = Space.m, vertical = Space.s),
                    verticalArrangement = Arrangement.spacedBy(Space.s),
                ) {
                    access.write.forEach { path ->
                        AccessFactRow(label = stringResource(R.string.ask_access_write_to), value = path)
                    }
                    access.read.forEach { path ->
                        AccessFactRow(label = stringResource(R.string.ask_access_read), value = path)
                    }
                    if (access.network) {
                        val hostText = if (access.hosts.isEmpty()) {
                            stringResource(R.string.ask_access_any_host)
                        } else {
                            access.hosts.joinToString(", ")
                        }
                        AccessFactRow(
                            label = stringResource(R.string.ask_access_network),
                            value = hostText,
                        )
                    }
                }
            }
        }

        // How long a grant lasts, when the agent offers both, then one
        // Grant for the length chosen beside the ways to refuse.
        if (controls.showDuration) {
            AmuxSegmentedChoice(
                options = listOf(false, true),
                selected = draft.grantForSession,
                label = { session ->
                    stringResource(if (session) R.string.ask_access_this_session else R.string.ask_access_this_turn)
                },
                onSelect = { dispatch(AskEvent.SetGrantForSession(it)) },
                tag = { session -> if (session) AskReviewTags.ASK_GRANT_SESSION else AskReviewTags.ASK_GRANT_TURN },
                modifier = Modifier.semantics {
                    contentDescription = howLong
                },
            )
        }
        AskButtonPair(
            buttons = buildList {
                if (controls.activeGrant != null) {
                    add {
                        AmuxActionButton(
                            label = stringResource(R.string.ask_access_grant),
                            kind = ActionButtonKind.Primary,
                            fillWidth = true,
                            onClick = { dispatch(AskEvent.GrantAccess) },
                            modifier = Modifier.testTag(AskReviewTags.ASK_GRANT),
                        )
                    }
                }
                controls.denies.forEach { idx ->
                    add {
                        AmuxActionButton(
                            label = ChatWords.choice(card.choices[idx.toInt()]),
                            kind = ActionButtonKind.Outline,
                            fillWidth = true,
                            onClick = { dispatch(AskEvent.Choose(idx)) },
                            modifier = Modifier.testTag(AskReviewTags.askChoice(idx.toInt())),
                        )
                    }
                }
            },
        )
    }
}

@Composable
private fun AccessFactRow(
    label: String,
    value: String,
) {
    val colors = AmuxTheme.colors
    Row(
        modifier = Modifier.fillMaxWidth(),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(Space.s),
    ) {
        Text(
            text = label,
            style = AmuxTheme.typography.body,
            color = colors.ink,
        )
        Spacer(modifier = Modifier.weight(1f))
        Text(
            text = value,
            style = AmuxTheme.typography.monoSmall,
            color = colors.inkMuted,
            maxLines = 2,
            overflow = TextOverflow.Ellipsis,
            textAlign = TextAlign.End,
        )
    }
}
