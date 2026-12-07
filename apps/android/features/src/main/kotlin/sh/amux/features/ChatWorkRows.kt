package sh.amux.features

import sh.amux.design.ThumbTarget
import androidx.compose.foundation.layout.heightIn
import sh.amux.design.IconSize
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.outlined.DriveFileMove
import androidx.compose.material.icons.automirrored.outlined.KeyboardArrowRight
import androidx.compose.material.icons.outlined.AccountTree
import androidx.compose.material.icons.outlined.Code
import androidx.compose.material.icons.outlined.DeleteOutline
import androidx.compose.material.icons.outlined.Edit
import androidx.compose.material.icons.outlined.ExpandLess
import androidx.compose.material.icons.outlined.ExpandMore
import androidx.compose.material.icons.outlined.FrontHand
import androidx.compose.material.icons.outlined.Layers
import androidx.compose.material.icons.outlined.PersonAdd
import androidx.compose.material.icons.outlined.PersonRemove
import androidx.compose.material.icons.outlined.Stop
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import sh.amux.design.AmuxTheme
import sh.amux.design.Space
import sh.amux.uistate.AgentKey
import sh.amux.uiview.CallPhase
import sh.amux.uiview.ChildAction
import sh.amux.uiview.FileChangeView
import sh.amux.uiview.AgentStanding
import sh.amux.uiview.FileRow
import sh.amux.uiview.GroupState
import sh.amux.uiview.OpenedAgent
import sh.amux.uiview.Row
import sh.amux.uiview.RowKind
import sh.amux.uiview.SubagentGroup
import sh.amux.uiview.TurnClosing
import sh.amux.uiview.TurnEnding
import sh.amux.uiview.TurnLine
import sh.amux.uiview.fileRowLink
import sh.amux.words.ChatWords
import sh.amux.words.RailJoin
import sh.amux.words.agentStandingOf
import sh.amux.words.live
import sh.amux.words.subagentGroup
import sh.amux.words.subagentGroupStanding
import sh.amux.words.words

@Composable
internal fun RunHeaderLine(
    words: String,
    open: Boolean,
    rail: RailJoin,
    onToggleRun: () -> Unit,
    stepHidden: Boolean = false,
) {
    // Laid out as every step is, glyph leading and disclosure trailing, so
    // the column of glyphs down a turn stays one column, as on the Mac and
    // the iPhone.
    GridRow(
        kindTag = "run",
        glyph = Icons.Outlined.Layers,
        rail = rail,
        verb = words,
        quiet = true,
        opens = true,
        open = open,
        onClick = onToggleRun,
        stepHidden = stepHidden,
        modifier = Modifier.testTag(ChatRowTags.RUN_HEADER),
    )
}

@Composable
internal fun SubagentGroupLine(
    row: Row,
    group: SubagentGroup,
    groupState: GroupState?,
    rail: RailJoin,
    onToggleGroup: () -> Unit,
    stepHidden: Boolean = false,
) {
    val standing = groupState?.let(ChatWords::subagentGroupStanding)
    val count = groupState?.agents?.toInt() ?: group.agents.size
    GridRow(
        kindTag = "subagent-group",
        glyph = if (standing == AgentStanding.NEEDS_YOU) Icons.Outlined.FrontHand else Icons.Outlined.AccountTree,
        accented = standing == AgentStanding.NEEDS_YOU || row.attention,
        failed = standing == AgentStanding.FAILED,
        rail = rail,
        verb = ChatWords.subagentGroup(count),
        meta = groupState?.let(RowMeta::group) ?: RowMeta(),
        opens = true,
        open = group.open,
        onClick = onToggleGroup,
        stepHidden = stepHidden,
        modifier = Modifier.testTag(ChatRowTags.SUBAGENT_GROUP),
    )
}

@Composable
internal fun CommandRowView(
    row: Row,
    kind: RowKind.Command,
    expanded: Boolean,
    rail: RailJoin,
    unresolvedFailure: Boolean,
    denialNote: String?,
    onToggleExpand: () -> Unit,
) {
    val metaParts = buildList {
        val code = kind.exitCode
        if (code != null && code != 0) {
            add(stringResource(R.string.chat_row_command_exit, code))
        } else if (code == null && kind.state == CallPhase.FAILED) {
            add(stringResource(R.string.chat_row_failed))
        }
        kind.durationMs?.let { add(ChatWords.duration(it)) }
    }
    val said = ChatWords.described(kind.description)
    // A step's row draws none of its output, as the terminal's does; opened,
    // it shows how the command ended: the output's last lines, the rest
    // counted above them.
    val hasOutput = kind.outputLines > 0u || kind.outputTrimmed
    val shownOutput = if (expanded) kind.outputTail else emptyList()
    val earlierLines = if (expanded) (kind.outputLines.toInt() - kind.outputTail.size).coerceAtLeast(0) else 0
    val trimmed = expanded && kind.outputTrimmed

    if (said != null) {
        val extraState = ChatWords.describedState(kind.state, decided = row.decision != null).orEmpty()
        GridRow(
            kindTag = "command",
            glyph = callGlyph(kind.state, Icons.Outlined.Code),
            accented = isAccented(row, kind.state),
            failed = kind.state == CallPhase.FAILED,
            unresolvedFailure = unresolvedFailure,
            rail = rail,
            verb = said,
            meta = RowMeta(ChatWords.meta(metaParts + extraState, row, note = false)),
            note = ChatWords.commandLine(kind.command),
            quote = denialNote,
            output = shownOutput,
            outputTrimmed = trimmed,
            earlierLines = earlierLines,
            opens = hasOutput,
            open = expanded,
            onClick = onToggleExpand,
        )
    } else {
        val verb = ChatWords.verb(
            phase = kind.state,
            row = row,
            wants = stringResource(R.string.chat_row_command_wants),
            doing = stringResource(R.string.chat_row_command_running),
            done = stringResource(R.string.chat_row_command_ran),
        )
        GridRow(
            kindTag = "command",
            glyph = callGlyph(kind.state, Icons.Outlined.Code),
            accented = isAccented(row, kind.state),
            failed = kind.state == CallPhase.FAILED,
            unresolvedFailure = unresolvedFailure,
            rail = rail,
            verb = verb,
            subject = ChatWords.firstLine(kind.command),
            meta = RowMeta(ChatWords.meta(metaParts, row, verbPhase = kind.state, note = false)),
            quote = denialNote,
            output = shownOutput,
            outputTrimmed = trimmed,
            earlierLines = earlierLines,
            opens = hasOutput,
            open = expanded,
            onClick = onToggleExpand,
        )
    }
}

@Composable
internal fun FileChangeRowView(
    row: Row,
    files: List<FileRow>,
    state: CallPhase,
    rail: RailJoin,
    unresolvedFailure: Boolean,
    denialNote: String?,
) {
    val tail = listOf(ChatWords.state(state, decided = row.decision != null).orEmpty())
    if (files.isEmpty()) {
        GridRow(
            kindTag = "file-change",
            glyph = callGlyph(state, Icons.Outlined.Edit),
            accented = isAccented(row, state),
            failed = state == CallPhase.FAILED,
            unresolvedFailure = unresolvedFailure,
            rail = rail,
            verb = stringResource(R.string.chat_row_file_editing),
            meta = RowMeta(ChatWords.meta(tail, row, note = false)),
            quote = denialNote,
        )
        return
    }

    Column(modifier = Modifier.fillMaxWidth()) {
        files.forEachIndexed { index, file ->
            val isLast = index == files.lastIndex
            val extra = if (index == 0) ChatWords.meta(tail, row, note = false) else ""
            val (glyph, verb, subject, baseMeta) = fileChangePresentation(file)
            GridRow(
                kindTag = "file-change",
                glyph = callGlyph(state, glyph),
                accented = isAccented(row, state),
                failed = state == CallPhase.FAILED,
                unresolvedFailure = unresolvedFailure,
                rail = if (isLast) rail else RailJoin(continues = true),
                verb = verb,
                subject = subject,
                subjectEmphasis = verb.isEmpty(),
                subjectFile = if (state == CallPhase.SUCCEEDED) remember(file) { fileRowLink(file) } else null,
                meta = baseMeta.then(extra),
                quote = if (index == 0) denialNote else null,
                modifier = Modifier.testTag(ChatRowTags.FILE_CHANGE_ITEM),
            )
        }
    }
}

private data class FilePresentation(
    val glyph: ImageVector,
    val verb: String,
    val subject: String,
    val meta: RowMeta,
)

@Composable
private fun fileChangePresentation(file: FileRow): FilePresentation = when (val change = file.change) {
    FileChangeView.Edited -> FilePresentation(
        glyph = Icons.Outlined.Edit,
        verb = "",
        subject = file.path,
        meta = RowMeta.change(added = file.added.toInt(), removed = file.removed.toInt()),
    )
    is FileChangeView.Created -> FilePresentation(
        glyph = Icons.Outlined.Edit,
        verb = stringResource(R.string.chat_row_file_created),
        subject = file.path,
        meta = RowMeta(ChatWords.lines(change.lines.toInt())),
    )
    FileChangeView.Deleted -> FilePresentation(
        glyph = Icons.Outlined.DeleteOutline,
        verb = stringResource(R.string.chat_row_file_deleted),
        subject = file.path,
        meta = RowMeta(),
    )
    is FileChangeView.Moved -> FilePresentation(
        glyph = Icons.AutoMirrored.Outlined.DriveFileMove,
        verb = stringResource(R.string.chat_row_file_moved),
        subject = stringResource(R.string.chat_row_file_moved_path, file.path, change.to),
        meta = RowMeta(),
    )
    is FileChangeView.Writing -> FilePresentation(
        glyph = Icons.Outlined.Edit,
        verb = stringResource(R.string.chat_row_file_writing),
        subject = file.path,
        meta = RowMeta(ChatWords.lines(change.lines.toInt())),
    )
}

@Composable
internal fun ChildRowView(
    row: Row,
    kind: RowKind.Child,
    expanded: Boolean,
    rail: RailJoin,
    opened: OpenedAgent?,
    unresolvedFailure: Boolean,
    denialNote: String?,
    onToggleExpand: () -> Unit,
    onOpenAgent: (AgentKey) -> Unit,
) {
    val verb = when {
        kind.action == ChildAction.START && kind.state == CallPhase.FAILED ->
            stringResource(R.string.chat_row_child_could_not_start)
        kind.action == ChildAction.STOP && kind.state == CallPhase.FAILED ->
            stringResource(R.string.chat_row_child_could_not_stop)
        kind.action == ChildAction.START -> ChatWords.verb(
            phase = kind.state,
            row = row,
            wants = stringResource(R.string.chat_row_child_wants_start),
            doing = stringResource(R.string.chat_row_child_starting),
            done = stringResource(R.string.chat_row_child_started),
        )
        else -> ChatWords.verb(
            phase = kind.state,
            row = row,
            wants = stringResource(R.string.chat_row_child_wants_stop),
            doing = stringResource(R.string.chat_row_child_stopping),
            done = stringResource(R.string.chat_row_child_stopped),
        )
    }
    val who = kind.name.ifEmpty { stringResource(R.string.chat_row_child_fallback_name) }
    val subject = if (kind.host.isEmpty()) who else stringResource(R.string.chat_row_child_on_host, who, kind.host)

    if (opened != null) {
        val standing = opened.standing
        GridRow(
            kindTag = "child",
            glyph = if (standing == AgentStanding.NEEDS_YOU) Icons.Outlined.FrontHand else callGlyph(kind.state, Icons.Outlined.PersonAdd),
            accented = standing == AgentStanding.NEEDS_YOU || isAccented(row, kind.state),
            failed = kind.state == CallPhase.FAILED || standing == AgentStanding.FAILED,
            unresolvedFailure = unresolvedFailure,
            rail = rail,
            verb = verb,
            subject = subject,
            meta = RowMeta(ChatWords.meta(listOf(kind.kind), row, verbPhase = kind.state, note = false))
                .then(standing.words),
            working = standing.live,
            quote = denialNote,
            opens = true,
            pushes = true,
            actionDescription = stringResource(R.string.chat_row_open_agent),
            onClick = { onOpenAgent(opened.agent) },
            modifier = Modifier.testTag(ChatRowTags.CHILD_OPEN_AGENT),
        )
    } else {
        val defaultGlyph = if (kind.action == ChildAction.START) Icons.Outlined.PersonAdd else Icons.Outlined.PersonRemove
        GridRow(
            kindTag = "child",
            glyph = callGlyph(kind.state, defaultGlyph),
            accented = isAccented(row, kind.state),
            failed = kind.state == CallPhase.FAILED,
            unresolvedFailure = unresolvedFailure,
            rail = rail,
            verb = verb,
            subject = subject,
            meta = RowMeta(ChatWords.meta(listOf(kind.kind), row, verbPhase = kind.state, note = false)),
            quote = denialNote,
            detail = if (expanded && kind.result.isNotEmpty()) kind.result else null,
            opens = kind.result.isNotEmpty(),
            open = expanded,
            onClick = onToggleExpand,
        )
    }
}

@Composable
internal fun SubagentRowView(
    row: Row,
    kind: RowKind.Subagent,
    expanded: Boolean,
    rail: RailJoin,
    opened: OpenedAgent?,
    onToggleExpand: () -> Unit,
    onOpenAgent: (AgentKey) -> Unit,
) {
    val standing = agentStandingOf(opened = opened, call = kind.state)
    val verb = stringResource(
        if (kind.continued) R.string.chat_row_subagent_continued else R.string.chat_row_subagent_verb,
    )
    val hasAnswer = !standing.live && kind.answer.isNotEmpty()

    if (row.opens != null) {
        val subject = if (kind.description.isEmpty()) {
            opened?.name.orEmpty()
        } else {
            ChatWords.firstLine(kind.description)
        }
        val openAction: (() -> Unit)? = opened?.let { agent -> { onOpenAgent(agent.agent) } }

        // Opening the subagent's own chat and expanding its answer are kept on
        // distinct touch targets so the two gestures never conflict.
        Column(modifier = Modifier.fillMaxWidth()) {
            GridRow(
                kindTag = "subagent",
                glyph = if (standing == AgentStanding.NEEDS_YOU) Icons.Outlined.FrontHand else Icons.Outlined.AccountTree,
                accented = standing == AgentStanding.NEEDS_YOU || row.attention,
                failed = standing == AgentStanding.FAILED,
                rail = rail,
                verb = verb,
                subject = subject,
                subjectMono = false,
                meta = RowMeta.standing(standing),
                working = standing.live,
                opens = openAction != null,
                pushes = true,
                actionDescription = stringResource(R.string.chat_row_open_agent),
                onClick = { openAction?.invoke() },
                modifier = if (openAction != null) Modifier.testTag(ChatRowTags.SUBAGENT_OPEN_AGENT) else Modifier,
            )
            if (hasAnswer) {
                SubagentAnswerToggleBlock(
                    answer = kind.answer,
                    expanded = expanded,
                    rail = rail,
                    onToggleExpand = onToggleExpand,
                )
            }
        }
    } else {
        val durationPart = if (standing.live) "" else kind.durationMs?.let(ChatWords::duration).orEmpty()
        GridRow(
            kindTag = "subagent",
            glyph = Icons.Outlined.AccountTree,
            accented = standing == AgentStanding.NEEDS_YOU || row.attention,
            failed = standing == AgentStanding.FAILED,
            rail = rail,
            verb = verb,
            subject = ChatWords.firstLine(kind.description),
            subjectMono = false,
            meta = RowMeta.standing(standing).then(durationPart),
            working = standing.live,
            detail = if (hasAnswer) kind.answer else null,
            detailMono = false,
            detailMaxLines = if (expanded) Int.MAX_VALUE else 2,
            opens = hasAnswer,
            open = expanded,
            onClick = onToggleExpand,
        )
    }
}

@Composable
private fun SubagentAnswerToggleBlock(
    answer: String,
    expanded: Boolean,
    rail: RailJoin,
    onToggleExpand: () -> Unit,
) {
    val colors = AmuxTheme.colors
    val typography = AmuxTheme.typography
    val toggleLabel = stringResource(
        if (expanded) R.string.chat_row_hide_answer else R.string.chat_row_show_answer,
    )
    Row(
        modifier = Modifier
            .fillMaxWidth()
            // The answer has no glyph of its own; when another step follows
            // on the rail, the rail runs through it to that step.
            .runRail(
                continues = rail.continues,
                fromGlyph = false,
                color = colors.hairline,
                width = AmuxTheme.metrics.hairline,
            )
            .padding(
                start = RowGridMetrics.NestedIndent,
                bottom = if (rail.continues) RowGridMetrics.InRunBottom else RowGridMetrics.AfterRunBottom,
            )
            .clip(RoundedCornerShape(Space.s))
            .heightIn(min = ThumbTarget.MinSize)
            .clickable(role = Role.Button, onClick = onToggleExpand)
            .semantics { contentDescription = toggleLabel }
            .padding(vertical = Space.xs)
            .testTag(ChatRowTags.SUBAGENT_TOGGLE_ANSWER),
        horizontalArrangement = Arrangement.spacedBy(Space.s),
        verticalAlignment = Alignment.Top,
    ) {
        Text(
            text = answer,
            style = typography.detail,
            color = colors.inkMuted,
            maxLines = if (expanded) Int.MAX_VALUE else 2,
            overflow = TextOverflow.Ellipsis,
            modifier = Modifier.weight(1f),
        )
        Icon(
            imageVector = if (expanded) Icons.Outlined.ExpandLess else Icons.Outlined.ExpandMore,
            contentDescription = null,
            tint = colors.inkFaint,
            modifier = Modifier.size(IconSize.Inline),
        )
    }
}

/**
 * A finished turn's line, folded to "Worked for 1m 31s ›" with only what
 * opened the turn above it and its final message below; tapped, its work
 * draws between the two. While that work is read the line says so, and when
 * the agent's computer is out of reach it says that instead and stays folded.
 */
@Composable
internal fun TurnLineView(
    line: TurnLine,
    host: String,
    onToggle: () -> Unit,
) {
    val colors = AmuxTheme.colors
    TurnDisclosure(
        words = ChatWords.turnLine(line),
        ink = if (line.outcome == TurnEnding.FAILED) colors.removed else colors.inkMuted,
        open = line.open,
        state = ChatWords.turnLineState(line, host),
        tag = ChatRowTags.TURN_LINE,
        onToggle = onToggle.takeIf { line.work },
    )
}

/**
 * The running turn's earlier work, in a chat opened while the turn ran:
 * "Earlier work ›" between what opened the turn and its newest items.
 * Tapped, that work is read in under it, the row saying so as a turn's line
 * does, and nothing above or below it moves.
 */
@Composable
internal fun EarlierWorkView(
    row: RowKind.EarlierWork,
    host: String,
    onToggle: () -> Unit,
) {
    TurnDisclosure(
        words = ChatWords.EARLIER_WORK,
        ink = AmuxTheme.colors.inkMuted,
        open = row.open,
        state = ChatWords.earlierWorkState(row, host),
        tag = ChatRowTags.EARLIER_WORK,
        onToggle = onToggle,
    )
}

/**
 * A row that opens a turn's work in place: its words, a chevron, and why the
 * work isn't drawn yet. With nothing to open ([onToggle] null) it is its
 * words alone.
 */
@Composable
private fun TurnDisclosure(
    words: String,
    ink: Color,
    open: Boolean,
    state: String?,
    tag: String,
    onToggle: (() -> Unit)?,
) {
    val colors = AmuxTheme.colors
    val typography = AmuxTheme.typography
    val clickLabel = stringResource(if (open) R.string.chat_row_collapse else R.string.chat_row_expand)
    val stateWord = stringResource(if (open) R.string.state_expanded else R.string.state_collapsed)
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .heightIn(min = ThumbTarget.MinSize)
            .clip(RoundedCornerShape(Space.s))
            .then(
                if (onToggle == null) {
                    Modifier
                } else {
                    Modifier
                        .clickable(role = Role.Button, onClickLabel = clickLabel, onClick = onToggle)
                        .semantics(mergeDescendants = true) { stateDescription = stateWord }
                },
            )
            .padding(bottom = Space.xs)
            .testTag(tag),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(Space.xxs),
    ) {
        Text(
            text = words,
            style = typography.detail,
            color = ink,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
        if (onToggle != null) {
            Icon(
                imageVector = if (open) Icons.Outlined.ExpandMore else Icons.AutoMirrored.Outlined.KeyboardArrowRight,
                contentDescription = null,
                tint = ink,
                modifier = Modifier.size(IconSize.Small),
            )
        }
        if (state != null) {
            Text(
                text = stringResource(R.string.chat_row_turn_state, state),
                style = typography.caption,
                color = colors.inkFaint,
                maxLines = 1,
            )
        }
    }
}

/**
 * The words a finished turn closes with, under the row that carries them:
 * why it failed, or that the provider exited under it.
 */
@Composable
internal fun TurnNote(closing: TurnClosing) {
    val colors = AmuxTheme.colors
    Text(
        text = closing.words,
        style = AmuxTheme.typography.detail,
        color = if (closing.failed) colors.removed else colors.inkMuted,
        modifier = Modifier
            .padding(bottom = RowGridMetrics.ProseBottom)
            .testTag(ChatRowTags.TURN_NOTE),
    )
}
