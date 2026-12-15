package sh.amux.features

import sh.amux.design.AmuxIcon
import sh.amux.design.Icon
import sh.amux.design.IconSize
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.unit.Constraints
import androidx.compose.foundation.clickable
import androidx.compose.ui.semantics.Role
import sh.amux.design.spillTarget
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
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
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import sh.amux.design.AmuxTheme
import sh.amux.design.Space
import sh.amux.appcore.AskBody
import sh.amux.appcore.AskCard
import sh.amux.appcore.CardState
import sh.amux.uistate.Refusal
import sh.amux.words.ChatNotices
import sh.amux.words.ChatWords

@Composable
internal fun AskCardHeader(
    card: AskCard,
    onInterrupt: () -> Unit,
    interrupts: Boolean = true,
) {
    val colors = AmuxTheme.colors
    var menuExpanded by remember(card.key) { mutableStateOf(false) }

    Row(
        modifier = Modifier.fillMaxWidth(),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(Space.s + Space.xxs),
    ) {
        Box(
            modifier = Modifier
                .size(AskMarkSize)
                .clip(CircleShape)
                .background(colors.accentFill),
            contentAlignment = Alignment.Center,
        ) {
            Icon(
                icon = askBodyIcon(card.body),
                contentDescription = null,
                tint = colors.onAccent,
                modifier = Modifier.size(IconSize.Small),
            )
        }
        Text(
            text = ChatWords.headline(card),
            style = AmuxTheme.typography.bodyEmphasis,
            color = colors.ink,
            modifier = Modifier
                .weight(1f)
                .semantics { heading() },
        )
        val position = ChatWords.position(card)
        if (position != null) {
            Text(
                text = position,
                style = AmuxTheme.typography.monoSmall,
                color = colors.inkMuted,
                maxLines = 1,
                modifier = Modifier.testTag(AskReviewTags.ASK_POSITION),
            )
        }
        if (card.stopsTurn && interrupts) {
            Box {
                val moreLabel = stringResource(R.string.action_more)
                // A 28 dp hairline circle on the card's trailing edge, its
                // 48 dp target spilling into the card's padding.
                AmuxEdgeTarget(
                    footprint = AskMoreSize,
                    onClick = { menuExpanded = true },
                    contentDescription = moreLabel,
                    modifier = Modifier.testTag(AskReviewTags.ASK_MORE),
                ) {
                    Box(
                        modifier = Modifier
                            .size(AskMoreSize)
                            .border(AmuxTheme.metrics.hairline, colors.hairline, CircleShape),
                        contentAlignment = Alignment.Center,
                    ) {
                        Icon(
                            icon = AmuxIcon.Ellipsis,
                            contentDescription = null,
                            tint = colors.inkMuted,
                            modifier = Modifier.size(IconSize.Inline),
                        )
                    }
                }
                DropdownMenu(
                    expanded = menuExpanded,
                    onDismissRequest = { menuExpanded = false },
                    containerColor = colors.raised,
                ) {
                    DropdownMenuItem(
                        text = {
                            Text(
                                text = stringResource(R.string.ask_interrupt),
                                style = AmuxTheme.typography.body,
                                color = colors.removed,
                            )
                        },
                        leadingIcon = {
                            Icon(
                                icon = AmuxIcon.CircleStop,
                                contentDescription = null,
                                tint = colors.removed,
                                modifier = Modifier.size(IconSize.Control),
                            )
                        },
                        onClick = {
                            menuExpanded = false
                            onInterrupt()
                        },
                        modifier = Modifier.testTag(AskReviewTags.ASK_INTERRUPT_MENU),
                    )
                }
            }
        }
    }
}

/** The accent disc an ask opens with, and the hairline circle round its ⋯. */
private val AskMarkSize = 24.dp
private val AskMoreSize = 28.dp

@Composable
internal fun AskStateBanner(
    state: CardState,
    onResend: () -> Unit,
    onDiscard: () -> Unit,
) {
    val colors = AmuxTheme.colors
    when (state) {
        is CardState.Rejected -> {
            val reason = refusalMessage(state.v1)
            Text(
                text = stringResource(R.string.ask_rejected, reason),
                style = AmuxTheme.typography.detail,
                color = colors.accent,
                modifier = Modifier.testTag(AskReviewTags.ASK_REJECTED),
            )
        }
        CardState.NotConfirmed -> {
            Column(
                modifier = Modifier
                    .fillMaxWidth()
                    .testTag(AskReviewTags.ASK_NOT_CONFIRMED),
                verticalArrangement = Arrangement.spacedBy(Space.m),
            ) {
                Text(
                    text = stringResource(R.string.ask_not_confirmed),
                    style = AmuxTheme.typography.detail,
                    color = colors.inkMuted,
                )
                AskButtonPair(
                    primary = {
                        AmuxActionButton(
                            label = stringResource(R.string.ask_resend),
                            kind = ActionButtonKind.Primary,
                            fillWidth = true,
                            onClick = onResend,
                            modifier = Modifier.testTag(AskReviewTags.ASK_RESEND),
                        )
                    },
                    secondary = {
                        AmuxActionButton(
                            label = stringResource(R.string.ask_discard),
                            kind = ActionButtonKind.Outline,
                            fillWidth = true,
                            onClick = onDiscard,
                            modifier = Modifier.testTag(AskReviewTags.ASK_DISCARD),
                        )
                    },
                )
            }
        }
        CardState.Dismissed -> {
            Text(
                text = stringResource(R.string.ask_dismissed),
                style = AmuxTheme.typography.detail,
                color = colors.inkMuted,
                modifier = Modifier.testTag(AskReviewTags.ASK_DISMISSED),
            )
        }
        CardState.Open, CardState.Sending -> Unit
    }
}

/** Why it did not go, in the words every refusal in the chat uses. */
private fun refusalMessage(refusal: Refusal): String = ChatNotices.refusal(refusal)

private fun askBodyIcon(body: AskBody): AmuxIcon = when (body) {
    is AskBody.Command, is AskBody.Edit, is AskBody.Tool -> AmuxIcon.Shield
    is AskBody.Question -> AmuxIcon.CircleHelp
    is AskBody.Plan -> AmuxIcon.List
    is AskBody.Form -> AmuxIcon.ClipboardList
    is AskBody.Link -> AmuxIcon.Link
    is AskBody.Access -> AmuxIcon.Lock
    AskBody.Unknown -> AmuxIcon.CircleAlert
}

/** What a permission is asked for: the command, the edit or the tool's arguments. */
@Composable
internal fun PermissionSubject(card: AskCard) {
    when (val body = card.body) {
        is AskBody.Command -> {
            AskSubjectBox(text = body.command)
            val desc = body.description.ifEmpty { body.reason }
            val cwdLabel = if (body.cwd.isNotEmpty()) {
                stringResource(R.string.ask_command_in_cwd, body.cwd)
            } else {
                ""
            }
            val purpose = listOf(desc, cwdLabel).filter { it.isNotEmpty() }.joinToString(" · ")
            if (purpose.isNotEmpty()) {
                AskWhyText(text = purpose)
            }
        }
        is AskBody.Edit -> {
            var showWholeDiff by remember(card.key) { mutableStateOf(false) }
            // A path too long for its line is cut in its middle, so the
            // file's name stays. Compose cuts a middle on one line only.
            AskSubjectBox(
                text = body.path,
                added = body.added.toInt(),
                removed = body.removed.toInt(),
                maxLines = 1,
                overflow = TextOverflow.MiddleEllipsis,
            )
            val lines = remember(body.patch) { editLines(body.patch) }
            if (lines.isNotEmpty()) {
                EditDiffPreview(
                    lines = lines,
                    showWhole = showWholeDiff,
                    patch = body.patch,
                    path = body.path,
                )
                if (lines.size > DIFF_PREVIEW_LIMIT) {
                    val toggleLabel = stringResource(
                        if (showWholeDiff) R.string.ask_diff_show_less else R.string.ask_diff_show_whole,
                    )
                    Row(
                        modifier = Modifier
                            .spillTarget()
                            .clickable(role = Role.Button) { showWholeDiff = !showWholeDiff }
                            .testTag(AskReviewTags.ASK_DIFF_TOGGLE),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(5.dp),
                    ) {
                        Text(
                            text = toggleLabel,
                            style = AmuxTheme.typography.bodyEmphasis,
                            color = AmuxTheme.colors.ink,
                        )
                        AmuxDisclosureChevron(tint = AmuxTheme.colors.inkMuted)
                    }
                }
            }
            if (body.reason.isNotEmpty()) {
                AskWhyText(text = body.reason)
            }
        }
        is AskBody.Tool -> {
            if (body.arguments.isNotEmpty()) {
                AskSubjectBox(text = body.arguments, maxLines = 8)
            }
        }
        else -> Unit
    }
}

@Composable
internal fun AskSubjectBox(
    text: String,
    modifier: Modifier = Modifier,
    added: Int? = null,
    removed: Int? = null,
    maxLines: Int = Int.MAX_VALUE,
    overflow: TextOverflow = TextOverflow.Ellipsis,
) {
    val colors = AmuxTheme.colors
    Row(
        modifier = modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(AmuxTheme.metrics.controlRadius))
            .background(colors.sunken)
            .padding(horizontal = Space.m, vertical = Space.s)
            .testTag(AskReviewTags.ASK_SUBJECT),
        verticalAlignment = Alignment.Top,
        horizontalArrangement = Arrangement.spacedBy(Space.s),
    ) {
        SelectionContainer(modifier = Modifier.weight(1f)) {
            Text(
                text = text,
                style = AmuxTheme.typography.mono,
                color = colors.ink,
                maxLines = maxLines,
                overflow = overflow,
            )
        }
        if (added != null && removed != null) {
            DiffDeltaCounts(added = added, removed = removed)
        }
    }
}

@Composable
internal fun AskWhyText(text: String) {
    SelectionContainer {
        Text(
            text = text,
            style = AmuxTheme.typography.detail,
            color = AmuxTheme.colors.inkMuted,
        )
    }
}

@Composable
internal fun AskButtonPair(
    primary: (@Composable () -> Unit)?,
    secondary: (@Composable () -> Unit)?,
) {
    AskButtonPair(buttons = listOfNotNull(primary, secondary))
}

/**
 * A card's buttons side by side, sharing the width equally, or one above the
 * other when any label would not fit whole beside the others, as at the
 * largest text sizes. A label is never cut short.
 */
@Composable
internal fun AskButtonPair(buttons: List<@Composable () -> Unit>) {
    if (buttons.isEmpty()) return
    val gap = Space.s
    Layout(
        contents = buttons,
        modifier = Modifier.fillMaxWidth(),
    ) { measurables, constraints ->
        val each = measurables.map { it.first() }
        val gapPx = gap.roundToPx()
        if (!constraints.hasBoundedWidth) {
            // No width to share, as in a horizontal scroll: each button takes
            // its own width, side by side.
            val placeables = each.map { it.measure(constraints.copy(minWidth = 0)) }
            val height = placeables.maxOf { it.height }
            val total = placeables.sumOf { it.width } + gapPx * (placeables.size - 1)
            return@Layout layout(total, height) {
                var x = 0
                placeables.forEach { placeable ->
                    placeable.place(x, (height - placeable.height) / 2)
                    x += placeable.width + gapPx
                }
            }
        }
        val width = constraints.maxWidth
        val share = (width - gapPx * (each.size - 1)) / each.size
        val sideBySide = each.all { it.maxIntrinsicWidth(constraints.maxHeight) <= share }
        if (sideBySide) {
            val placeables = each.map { it.measure(Constraints.fixedWidth(share)) }
            val height = placeables.maxOf { it.height }
            layout(width, height) {
                var x = 0
                placeables.forEach { placeable ->
                    placeable.place(x, (height - placeable.height) / 2)
                    x += share + gapPx
                }
            }
        } else {
            val placeables = each.map { it.measure(Constraints.fixedWidth(width)) }
            val height = placeables.sumOf { it.height } + gapPx * (placeables.size - 1)
            layout(width, height) {
                var y = 0
                placeables.forEach { placeable ->
                    placeable.place(0, y)
                    y += placeable.height + gapPx
                }
            }
        }
    }
}
