package sh.amux.features

import androidx.compose.animation.animateContentSize
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.onLongClick
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import java.time.Instant
import sh.amux.design.AmuxHairline
import sh.amux.design.AmuxIcon
import sh.amux.design.AmuxChrome
import sh.amux.design.AmuxTheme
import sh.amux.design.Icon
import sh.amux.design.IconSize
import sh.amux.design.Motion
import sh.amux.design.Space
import sh.amux.design.ThumbTarget
import sh.amux.uistate.AgentKey
import sh.amux.uistate.Attention
import sh.amux.uistate.JobStop
import sh.amux.appcore.ChildStanding
import sh.amux.appcore.FleetCard
import sh.amux.appcore.JobRow
import sh.amux.appcore.ServerView
import sh.amux.appcore.TaskLine
import sh.amux.appcore.TaskMark
import sh.amux.appcore.TasksView
import sh.amux.wire.BackgroundKind
import sh.amux.wire.ChangeTotals
import sh.amux.words.ChatCard
import sh.amux.words.ChatWords
import sh.amux.words.FilesWords

/** What [OverviewCard] shows, and where its agent works. */
@Immutable
data class OverviewState(
    val card: ChatCard,
    /** The agent's name, for a folder that has none. */
    val name: String,
    /** Its workspace's name, as its fleet card says it without the device. */
    val place: String,
    val device: String,
)

/** What a row of the overview asks for. */
sealed interface OverviewAction {
    data object Review : OverviewAction
    data object Files : OverviewAction
    data class OpenAgent(val agent: AgentKey) : OverviewAction
    data class OpenTerminal(val id: String) : OverviewAction
    data class StopJob(val key: String) : OverviewAction
    data class Copy(val text: String) : OverviewAction
}

/**
 * The overview: the Mac's chat card, on the phone. Where the agent works and
 * what it changed, then what it has under way, each kind under a heading of
 * its own and there only with something in it: its task list, its background
 * jobs and the tool servers it is without, the agents it started, and the
 * terminals open in its folder.
 *
 * It stands where the reply box does, as tall as what it says, and scrolls
 * inside itself once that is more than [room]. [confirming] opens on that
 * job's stop question, for a story that shows it.
 */
@Composable
fun OverviewCard(
    state: OverviewState,
    onAction: (OverviewAction) -> Unit,
    modifier: Modifier = Modifier,
    clock: ElapsedClock = ElapsedClock.Still,
    room: Dp = Dp.Infinity,
    confirming: JobRow? = null,
) {
    val card = state.card
    OverviewFrame(room = room, modifier = modifier) {
        OverviewHead(state, onCopy = { onAction(OverviewAction.Copy(it)) })
        if (card.reviews) OverviewChanges(card.changes, onReview = { onAction(OverviewAction.Review) })
        if (card.files) OverviewFiles(onOpen = { onAction(OverviewAction.Files) })
        card.parent?.let { parent ->
            OverviewParent(parent, onOpen = { onAction(OverviewAction.OpenAgent(parent.agent)) })
        }
        card.tasks?.let { OverviewTasks(it) }
        if (card.servers.isNotEmpty() || card.jobs.isNotEmpty()) {
            OverviewBackground(
                card = card,
                clock = clock,
                confirming = confirming,
                onStop = { onAction(OverviewAction.StopJob(it)) },
            )
        }
        if (card.subagents.isNotEmpty() || card.over.isNotEmpty()) {
            OverviewSubagents(card, onOpen = { onAction(OverviewAction.OpenAgent(it)) })
        }
        if (card.terminals.isNotEmpty()) {
            OverviewTerminals(card.terminals, onOpen = { onAction(OverviewAction.OpenTerminal(it)) })
        }
    }
}

/**
 * The card around its rows: as tall as they are, and scrolling inside
 * itself once that is more than [room], what is under its foot fading out.
 */
@Composable
internal fun OverviewFrame(room: Dp, modifier: Modifier = Modifier, content: @Composable ColumnScope.() -> Unit) {
    val raised = AmuxTheme.colors.raised
    val scroll = rememberScrollState()
    AmuxChrome(modifier = modifier.testTag(AskReviewTags.OVERVIEW)) {
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .heightIn(max = room)
                // More under the card's foot fades out rather than being cut.
                .drawWithContent {
                    drawContent()
                    val fade = minOf(56.dp.toPx(), size.height)
                    val more = (scroll.maxValue - scroll.value).coerceAtLeast(0) / fade
                    if (more > 0.1f) {
                        drawRect(
                            Brush.verticalGradient(
                                listOf(raised.copy(alpha = 0f), raised.copy(alpha = more.coerceAtMost(1f))),
                                startY = size.height - fade,
                                endY = size.height,
                            ),
                            topLeft = Offset(0f, size.height - fade),
                            size = Size(size.width, fade),
                        )
                    }
                }
                .verticalScroll(scroll)
                .padding(vertical = Space.s)
                .animateContentSize(Motion.standardAnimationSpec()),
            content = content,
        )
    }
}

/**
 * The branch, what it was made from and where the folder is; the folder
 * itself outside a repository. Held, it copies what it names.
 */
@Composable
private fun OverviewHead(state: OverviewState, onCopy: (String) -> Unit) {
    val card = state.card
    val head = card.head
    val name = when (head) {
        is ChatCard.Head.Branch -> head.name ?: stringResource(R.string.overview_no_branch)
        is ChatCard.Head.Folder -> head.name.ifEmpty { state.name }
    }
    val place = when (head) {
        is ChatCard.Head.Branch -> ChatWords.workplace(base = head.base, place = state.place, device = state.device)
        is ChatCard.Head.Folder -> ChatWords.workplace(base = null, place = "", device = state.device)
    }
    OverviewHeadRow(
        repository = head is ChatCard.Head.Branch,
        name = name,
        place = place,
        branch = (head as? ChatCard.Head.Branch)?.name,
        folder = card.folder,
        onCopy = onCopy,
    )
}

/** The head's row: [name] over [place], holding a menu that copies the branch or the folder. */
@Composable
internal fun OverviewHeadRow(
    repository: Boolean,
    name: String,
    place: String,
    branch: String?,
    folder: String,
    onCopy: (String) -> Unit,
) {
    val colors = AmuxTheme.colors
    val haptics = LocalHapticFeedback.current
    val copies = branch != null || folder.isNotEmpty()
    val holds = stringResource(R.string.overview_head_hold)
    var menu by remember { mutableStateOf(false) }
    Box {
        CardRow(
            icon = if (repository) AmuxIcon.GitBranch else AmuxIcon.Folder,
            height = 60.dp,
            modifier = Modifier
                .then(
                    if (!copies) Modifier else Modifier
                        .pointerInput(Unit) {
                            detectTapGestures(onLongPress = {
                                haptics.performHapticFeedback(HapticFeedbackType.LongPress)
                                menu = true
                            })
                        }
                        .semantics { onLongClick(holds) { menu = true; true } },
                )
                .semantics(mergeDescendants = true) {
                    heading()
                    reportedLabel = place
                    reportedValue = name
                }
                .testTag(AskReviewTags.OVERVIEW_BRANCH),
        ) {
            Column(verticalArrangement = Arrangement.spacedBy(1.dp)) {
                CardLine(name, AmuxTheme.typography.bodyEmphasis, colors.ink, overflow = TextOverflow.MiddleEllipsis)
                if (place.isNotEmpty()) CardLine(place, AmuxTheme.typography.caption, colors.inkMuted)
            }
        }
        DropdownMenu(expanded = menu, onDismissRequest = { menu = false }, containerColor = colors.raised) {
            val copy: @Composable (Int, AmuxIcon, String) -> Unit = { label, icon, text ->
                DropdownMenuItem(
                    text = { Text(text = stringResource(label), color = colors.ink) },
                    leadingIcon = { Icon(icon = icon, contentDescription = null, tint = colors.inkMuted) },
                    onClick = { menu = false; onCopy(text) },
                )
            }
            if (branch != null) copy(R.string.overview_copy_branch, AmuxIcon.Copy, branch)
            if (folder.isNotEmpty()) copy(R.string.overview_copy_folder, AmuxIcon.Folder, folder)
        }
    }
}

@Composable
internal fun OverviewChanges(changes: ChangeTotals?, onReview: () -> Unit) {
    val colors = AmuxTheme.colors
    if (changes == null) {
        CardRow(
            icon = AmuxIcon.Review,
            quiet = true,
            modifier = Modifier.semantics(mergeDescendants = true) {}.testTag(AskReviewTags.OVERVIEW_CHANGES_NONE),
        ) {
            CardLine(stringResource(R.string.overview_changes_none), AmuxTheme.typography.body, colors.inkFaint)
        }
        return
    }
    val files = ChatWords.filesChanged(changes.files.toInt())
    val counts = ChatWords.counts(added = changes.added.toInt(), removed = changes.removed.toInt())
    val spoken = ChatWords.changes(
        files = changes.files.toInt(), added = changes.added.toInt(), removed = changes.removed.toInt(),
    )
    CardRow(
        icon = AmuxIcon.Review,
        opens = true,
        onClick = onReview,
        onClickLabel = stringResource(R.string.overview_opens_review),
        modifier = Modifier
            .semantics {
                contentDescription = spoken
                reportedLabel = files
                reportedValue = counts
            }
            .testTag(AskReviewTags.OVERVIEW_CHANGES),
        end = { DiffDeltaCounts(added = changes.added.toInt(), removed = changes.removed.toInt()) },
    ) {
        CardLine(files, AmuxTheme.typography.body, colors.ink)
    }
}

@Composable
internal fun OverviewFiles(onOpen: () -> Unit) {
    CardRow(
        icon = AmuxIcon.Folder,
        opens = true,
        onClick = onOpen,
        modifier = Modifier
            .semantics { reportedLabel = FilesWords.FILES }
            .testTag(AskReviewTags.OVERVIEW_FILES),
    ) {
        CardLine(FilesWords.FILES, AmuxTheme.typography.body, AmuxTheme.colors.ink)
    }
}

@Composable
internal fun OverviewParent(parent: FleetCard, onOpen: () -> Unit) {
    val colors = AmuxTheme.colors
    val waits = parent.attention == Attention.NEEDS_YOU || parent.familyAttention == Attention.NEEDS_YOU
    val name = named(parent)
    val words = stringResource(R.string.overview_started_by, name)
    CardRow(
        icon = AmuxIcon.ArrowUpLeft,
        opens = true,
        onClick = onOpen,
        modifier = Modifier
            .semantics {
                reportedLabel = name
                reportedValue = if (waits) "needs-you" else ""
            }
            .testTag(AskReviewTags.OVERVIEW_PARENT),
        end = { if (waits) NeedsYouMark() },
    ) {
        val at = words.lastIndexOf(name)
        Text(
            text = buildAnnotatedString {
                append(words)
                if (at >= 0) addStyle(SpanStyle(color = colors.ink), at, at + name.length)
            },
            style = AmuxTheme.typography.body,
            color = colors.inkMuted,
            maxLines = cardLines(),
            overflow = TextOverflow.Ellipsis,
        )
    }
}

@Composable
internal fun named(card: FleetCard): String = card.name.ifEmpty { stringResource(R.string.overview_new_agent) }

/**
 * The list as it stands now: how far along, what is under way in its own
 * words, and what is left. What is done is one line until asked for.
 */
@Composable
internal fun OverviewTasks(tasks: TasksView) {
    var showsDone by remember { mutableStateOf(false) }
    val (done, left) = tasks.entries.withIndex().partition { it.value.mark == TaskMark.DONE }
    Heading(
        title = stringResource(R.string.overview_section_tasks),
        count = stringResource(R.string.overview_tasks_count, tasks.done.toInt(), tasks.total.toInt()),
    )
    TaskBar(
        marks = tasks.entries.map { it.mark },
        modifier = Modifier.padding(start = CardMargin, end = CardMargin, top = Space.s, bottom = 6.dp),
    )
    if (done.isNotEmpty()) {
        Fold(
            icon = AmuxIcon.CircleCheck,
            words = stringResource(R.string.overview_done, done.size),
            open = showsDone,
            tag = AskReviewTags.OVERVIEW_DONE,
            onToggle = { showsDone = !showsDone },
        )
        if (showsDone) done.forEach { (index, task) -> OverviewTask(index, task, tasks.current) }
    }
    left.forEach { (index, task) -> OverviewTask(index, task, tasks.current) }
}

@Composable
private fun OverviewTask(index: Int, task: TaskLine, current: String) {
    val colors = AmuxTheme.colors
    val now = task.mark == TaskMark.CURRENT
    val words = if (now && current.isNotEmpty()) current else task.subject
    val style = AmuxTheme.typography.body
    val mark = ChatWords.taskMark(task.mark)
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .testTag(ChatComposerTags.task(index))
            .clearAndSetSemantics {
                contentDescription = words
                stateDescription = mark
                reportedLabel = words
                reportedValue = task.mark.name.lowercase()
            }
            .padding(horizontal = CardMargin, vertical = 9.dp),
        horizontalArrangement = Arrangement.spacedBy(CardGap),
    ) {
        // On the first line's middle, however many the words take.
        Box(
            modifier = Modifier
                .width(iconColumn())
                .height(with(LocalDensity.current) { style.lineHeight.toDp() }),
            contentAlignment = Alignment.Center,
        ) {
            Icon(
                icon = when (task.mark) {
                    TaskMark.DONE -> AmuxIcon.CircleCheck
                    TaskMark.CURRENT -> AmuxIcon.CircleDot
                    TaskMark.TODO -> AmuxIcon.Circle
                },
                contentDescription = null,
                tint = if (now) colors.accent else colors.inkFaint,
                modifier = Modifier.size(iconColumn()),
            )
        }
        // Wrapped, never cut: its words are all the row has to say.
        Text(
            text = words,
            style = if (now) style.copy(fontWeight = FontWeight.Medium) else style,
            color = when (task.mark) {
                TaskMark.DONE -> colors.inkFaint
                TaskMark.CURRENT -> colors.ink
                TaskMark.TODO -> colors.inkMuted
            },
            modifier = Modifier.weight(1f),
        )
    }
}

@Composable
private fun OverviewBackground(card: ChatCard, clock: ElapsedClock, confirming: JobRow?, onStop: (String) -> Unit) {
    // The background job the person asked to stop, while they confirm.
    var stopping by remember { mutableStateOf(confirming) }
    Heading(
        title = stringResource(R.string.overview_section_background),
        // The servers are no part of the count, and a 0 over one would read
        // as an empty list.
        count = if (card.jobs.isEmpty()) "" else card.jobs.size.toString(),
    )
    card.servers.forEach { OverviewServer(it) }
    card.jobs.forEachIndexed { index, job ->
        val key = job.stopKey
        OverviewJob(
            job = job,
            index = index,
            clock = clock,
            onStop = if (key == null) null else ({ stopping = if (stopping == job) null else job }),
        )
        if (key != null && stopping == job) {
            StopQuestion(
                job = job.command,
                onStop = { stopping = null; onStop(key) },
                onCancel = { stopping = null },
            )
        }
    }
}

/**
 * A tool server the agent is without. One that failed is red for as long as
 * it lasts; one only waiting to be signed in to is not broken, and can stay
 * that way in every chat, so it reads as any other row.
 */
@Composable
internal fun OverviewServer(server: ServerView) {
    val colors = AmuxTheme.colors
    var open by remember { mutableStateOf(false) }
    val explains = server.error.isNotEmpty()
    val words = ChatWords.failed(server)
    CardRow(
        icon = if (server.needsAuth) AmuxIcon.Lock else AmuxIcon.TriangleAlert,
        ink = if (server.needsAuth) null else colors.removed,
        turn = if (explains) open else null,
        onClick = if (explains) ({ open = !open }) else null,
        onClickLabel = stringResource(if (open) R.string.overview_folds else R.string.overview_explains),
        modifier = Modifier
            .semantics(mergeDescendants = true) { reportedLabel = words }
            .testTag(AskReviewTags.overviewServer(server.name)),
    ) {
        CardLine(words, AmuxTheme.typography.body, if (server.needsAuth) colors.ink else colors.removed)
    }
    if (explains && open) {
        Well {
            SelectionContainer {
                Text(text = server.error, style = AmuxTheme.typography.monoSmall, color = colors.inkMuted)
            }
        }
    }
}

/**
 * A command the agent left running, or a watch its provider keeps, how long
 * it has run, and its own Stop where the provider can stop it alone.
 */
@Composable
private fun OverviewJob(job: JobRow, index: Int, clock: ElapsedClock, onStop: (() -> Unit)?) = OverviewJob(
    words = job.command,
    kind = job.kind,
    startedAtMs = job.startedAtMs,
    stopping = job.stop == JobStop.Stopping,
    refused = (job.stop as? JobStop.Refused)?.error.orEmpty(),
    index = index,
    clock = clock,
    onStop = onStop,
)

/** A job by its parts, as each card has them. */
@Composable
internal fun OverviewJob(
    words: String,
    kind: BackgroundKind,
    startedAtMs: Long,
    stopping: Boolean,
    refused: String,
    index: Int,
    clock: ElapsedClock,
    onStop: (() -> Unit)?,
) {
    val colors = AmuxTheme.colors
    val command = kind == BackgroundKind.SHELL || kind == BackgroundKind.UNSPECIFIED
    val stopWords = ChatWords.stopJob(words)
    CardRow(
        icon = if (kind == BackgroundKind.MONITOR) AmuxIcon.Eye else AmuxIcon.Terminal,
        modifier = Modifier
            .semantics { reportedLabel = words }
            .testTag(AskReviewTags.overviewJob(index)),
        tightEnd = onStop != null,
        end = {
            if (stopping) {
                Text(text = ChatWords.STOPPING_JOB, style = AmuxTheme.typography.detail, color = colors.inkFaint, maxLines = 1)
            } else {
                JobAge(startedAtMs, clock, index)
            }
            if (onStop != null) {
                Box(
                    modifier = Modifier
                        .size(ThumbTarget.MinSize)
                        .clip(CircleShape)
                        .clickable(role = Role.Button, onClick = onStop)
                        .semantics { contentDescription = stopWords }
                        .testTag(AskReviewTags.overviewJobStop(index)),
                    contentAlignment = Alignment.Center,
                ) {
                    Box(
                        modifier = Modifier.size(32.dp).background(colors.ink.copy(alpha = 0.07f), CircleShape),
                        contentAlignment = Alignment.Center,
                    ) {
                        Box(Modifier.size(11.dp).background(colors.ink, RoundedCornerShape(2.5.dp)))
                    }
                }
            }
        },
    ) {
        CardLine(
            ChatWords.firstLine(words),
            if (command) AmuxTheme.typography.mono else AmuxTheme.typography.body,
            if (stopping) colors.inkFaint else colors.ink,
        )
    }
    if (refused.isNotEmpty()) {
        Text(
            text = ChatWords.firstLine(refused),
            style = AmuxTheme.typography.caption,
            color = colors.removed,
            modifier = Modifier.padding(start = CardMargin + iconColumn() + CardGap, end = CardMargin, bottom = Space.s),
        )
    }
}

/** How long a job has run. It alone reads the clock, so a tick redraws only it. */
@Composable
internal fun JobAge(startedAtMs: Long, clock: ElapsedClock, index: Int) {
    Text(
        text = ChatWords.ran(sinceMs = startedAtMs, now = Instant.ofEpochMilli(clock.nowMs())),
        style = AmuxTheme.typography.detail,
        color = AmuxTheme.colors.inkFaint,
        maxLines = 1,
        modifier = Modifier.testTag(AskReviewTags.overviewJobAge(index)),
    )
}

/** The key a stop names, for a job the person can stop now. */
private val JobRow.stopKey: String?
    get() = when (val stop = stop) {
        is JobStop.Offered -> stop.key
        is JobStop.Refused -> stop.key
        JobStop.Stopping, JobStop.Unavailable -> null
    }

/** "Stop cargo test? The agent keeps running.", with Stop and Cancel. */
@Composable
internal fun StopQuestion(job: String, onStop: () -> Unit, onCancel: () -> Unit) {
    val colors = AmuxTheme.colors
    Well {
        Text(text = ChatWords.stopJob(job), style = AmuxTheme.typography.bodyEmphasis, color = colors.ink)
        Text(text = ChatWords.STOP_JOB_LEAVES, style = AmuxTheme.typography.detail, color = colors.inkMuted)
        Row(
            modifier = Modifier.padding(top = Space.s),
            horizontalArrangement = Arrangement.spacedBy(Space.s),
        ) {
            AmuxActionButton(
                label = stringResource(R.string.overview_stop),
                kind = ActionButtonKind.Destructive,
                fillWidth = true,
                onClick = onStop,
                modifier = Modifier.weight(1f).testTag(AskReviewTags.OVERVIEW_STOP_CONFIRM),
            )
            AmuxActionButton(
                label = stringResource(R.string.action_cancel),
                kind = ActionButtonKind.Outline,
                fillWidth = true,
                onClick = onCancel,
                modifier = Modifier.weight(1f).testTag(AskReviewTags.OVERVIEW_STOP_CANCEL),
            )
        }
    }
}

@Composable
private fun OverviewSubagents(card: ChatCard, onOpen: (AgentKey) -> Unit) {
    var showsOver by remember { mutableStateOf(false) }
    Heading(
        title = stringResource(R.string.overview_section_subagents),
        count = if (card.subagents.isEmpty()) "" else card.subagents.size.toString(),
    )
    card.subagents.forEach { child -> OverviewSubagent(child.card, child.standing, onOpen) }
    if (card.over.isNotEmpty()) {
        Fold(
            icon = AmuxIcon.Settled,
            words = stringResource(R.string.overview_over, card.over.size),
            open = showsOver,
            tag = AskReviewTags.OVERVIEW_OVER,
            onToggle = { showsOver = !showsOver },
        )
        if (showsOver) card.over.forEach { OverviewSubagent(it, ChildStanding.OVER, onOpen) }
    }
}

@Composable
internal fun OverviewSubagent(child: FleetCard, standing: ChildStanding, onOpen: (AgentKey) -> Unit) {
    val colors = AmuxTheme.colors
    val name = named(child)
    val spoken = stringResource(R.string.overview_agent_spoken, name, ChatWords.childState(child))
    CardRow(
        mark = child,
        opens = true,
        onClick = { onOpen(child.agent) },
        modifier = Modifier
            .semantics {
                contentDescription = spoken
                reportedLabel = child.name
                reportedValue = if (standing == ChildStanding.WAITING) "needs-you" else standing.name.lowercase()
            }
            .testTag(ChatScreenTags.familyChild(child.name)),
        end = {
            when (standing) {
                ChildStanding.WAITING -> NeedsYouMark()
                ChildStanding.FAILED ->
                    Icon(AmuxIcon.Failed, contentDescription = null, tint = colors.removed, modifier = Modifier.size(19.dp))
                ChildStanding.AWAY ->
                    Icon(AmuxIcon.Offline, contentDescription = null, tint = colors.inkFaint, modifier = Modifier.size(19.dp))
                ChildStanding.RUNNING, ChildStanding.OVER -> Unit
            }
        },
    ) {
        CardLine(name, AmuxTheme.typography.body, if (standing == ChildStanding.OVER) colors.inkMuted else colors.ink)
    }
}

@Composable
internal fun OverviewTerminals(terminals: List<ChatCard.Terminal>, onOpen: (String) -> Unit) {
    val colors = AmuxTheme.colors
    Heading(title = stringResource(R.string.overview_section_terminals), count = terminals.size.toString())
    terminals.forEachIndexed { index, terminal ->
        val words = terminal.words.ifEmpty { stringResource(R.string.overview_terminal) }
        CardRow(
            icon = AmuxIcon.Terminal,
            opens = true,
            onClick = { onOpen(terminal.id) },
            modifier = Modifier.semantics { reportedLabel = words }.testTag(AskReviewTags.overviewTerminal(index)),
            end = {
                val end = terminal.end
                if (end != null) {
                    val failed = end == ChatCard.Terminal.End.FAILED
                    Text(
                        text = stringResource(if (failed) R.string.overview_terminal_failed else R.string.overview_terminal_exited),
                        style = AmuxTheme.typography.detail,
                        color = if (failed) colors.removed else colors.inkFaint,
                        maxLines = 1,
                    )
                }
            },
        ) {
            CardLine(words, if (terminal.isCommand) AmuxTheme.typography.mono else AmuxTheme.typography.body, colors.ink)
        }
    }
}

// --- The card's parts --------------------------------------------------------

// The measures every row of the card shares, so their icons and words stand
// in one column each.
internal val CardMargin = 18.dp
internal val CardGap = 12.dp

/** The column the icons stand in, which grows with them as the text does. */
@Composable
internal fun iconColumn(): Dp = IconSize.Row * LocalDensity.current.fontScale.coerceIn(1f, 1.6f)

/**
 * How many lines a row's words may take: one, cut where it is too long, until
 * the text is large enough that a line would hold a word or two.
 */
@Composable
internal fun cardLines(): Int = if (LocalDensity.current.fontScale >= 1.5f) Int.MAX_VALUE else 1

@Composable
internal fun CardLine(
    text: String,
    style: TextStyle,
    color: Color,
    overflow: TextOverflow = TextOverflow.Ellipsis,
) {
    Text(text = text, style = style, color = color, maxLines = cardLines(), overflow = overflow)
}

/**
 * A row of the card: an icon or an agent's provider mark, its words, what
 * stands at its end, and a chevron where it opens something or folds.
 *
 * [turn] is open or folded, on a row that unfolds what is under it.
 * [tightEnd] lets a button at the end reach into the margin, so what is drawn
 * of it ends where the other rows' ends do.
 */
@Composable
internal fun CardRow(
    modifier: Modifier = Modifier,
    icon: AmuxIcon? = null,
    mark: FleetCard? = null,
    ink: Color? = null,
    quiet: Boolean = false,
    opens: Boolean = false,
    turn: Boolean? = null,
    height: Dp = ThumbTarget.MinSize,
    tightEnd: Boolean = false,
    onClick: (() -> Unit)? = null,
    onClickLabel: String? = null,
    end: @Composable RowScope.() -> Unit = {},
    content: @Composable () -> Unit,
) {
    val colors = AmuxTheme.colors
    Row(
        modifier = modifier
            .fillMaxWidth()
            .then(
                if (onClick != null) {
                    Modifier.clickable(role = Role.Button, onClickLabel = onClickLabel, onClick = onClick)
                } else {
                    Modifier
                },
            )
            .heightIn(min = height)
            .padding(start = CardMargin, end = if (tightEnd) CardMargin - 8.dp else CardMargin),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(CardGap),
    ) {
        Box(modifier = Modifier.width(iconColumn()), contentAlignment = Alignment.Center) {
            if (mark != null && ProviderMarks.has(mark.provider)) {
                ProviderMark(mark.provider, mark.providerName, size = 17.dp, ink = colors.ink)
            } else {
                Icon(
                    icon = icon ?: AmuxIcon.Agent,
                    contentDescription = null,
                    tint = ink ?: if (quiet) colors.inkFaint else colors.inkMuted,
                    modifier = Modifier.size(iconColumn()),
                )
            }
        }
        // What keeps the words of two rows apart once they are too tall for
        // the rows' least height to.
        Box(modifier = Modifier.weight(1f).padding(vertical = 5.dp)) { content() }
        Row(
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(if (tightEnd) 0.dp else Space.s),
            content = end,
        )
        if (opens || turn != null) {
            Icon(
                icon = if (turn == null) AmuxIcon.ChevronRight else AmuxIcon.ChevronDown,
                contentDescription = null,
                tint = colors.inkFaint,
                modifier = Modifier.size(IconSize.Inline).rotate(if (turn == true) 180f else 0f),
            )
        }
    }
}

/** The one line the things that are over are, which lists them. */
@Composable
internal fun Fold(icon: AmuxIcon, words: String, open: Boolean, tag: String, onToggle: () -> Unit) {
    CardRow(
        icon = icon,
        quiet = true,
        turn = open,
        onClick = onToggle,
        onClickLabel = stringResource(if (open) R.string.overview_folds else R.string.overview_unfolds),
        modifier = Modifier
            .semantics {
                reportedLabel = words
                reportedValue = if (open) "open" else "folded"
            }
            .testTag(tag),
    ) {
        CardLine(words, AmuxTheme.typography.body, AmuxTheme.colors.inkFaint)
    }
}

/** A section's heading, ruled off from what is above it. */
@Composable
internal fun Heading(title: String, count: String) {
    val colors = AmuxTheme.colors
    Column(modifier = Modifier.padding(horizontal = CardMargin).semantics(mergeDescendants = true) { heading() }) {
        AmuxHairline(modifier = Modifier.padding(top = Space.s, bottom = 14.dp))
        Row(
            modifier = Modifier.fillMaxWidth().padding(bottom = 2.dp),
            horizontalArrangement = Arrangement.SpaceBetween,
        ) {
            val style = AmuxTheme.typography.caption
            Text(text = title, style = style.copy(fontWeight = FontWeight.Medium), color = colors.inkMuted)
            if (count.isNotEmpty()) Text(text = count, style = style, color = colors.inkFaint)
        }
    }
}

/**
 * The task list as a bar, a piece for each task: done ones full, the one
 * under way half.
 */
@Composable
private fun TaskBar(marks: List<TaskMark>, modifier: Modifier = Modifier) {
    val colors = AmuxTheme.colors
    Box(
        modifier
            .fillMaxWidth()
            .height(4.dp)
            .clip(CircleShape)
            .drawWithContent {
                // A long list's pieces would be slivers: it is one bar.
                val pieces = marks.size <= 24
                val gap = if (pieces) 3.dp.toPx() else 0f
                val round = CornerRadius(if (pieces) 2.dp.toPx() else 0f)
                val width = (size.width - gap * (marks.size - 1)) / marks.size
                marks.forEachIndexed { index, mark ->
                    val left = Offset(index * (width + gap), 0f)
                    val whole = Size(width, size.height)
                    when (mark) {
                        TaskMark.DONE -> drawRoundRect(colors.accent, left, whole, round)
                        TaskMark.CURRENT -> {
                            drawRoundRect(colors.accent.copy(alpha = 0.26f), left, whole, round)
                            drawRoundRect(colors.accent, left, Size(width / 2, size.height), round)
                        }
                        TaskMark.TODO -> drawRoundRect(colors.hairline, left, whole, round)
                    }
                }
            },
    )
}

/** The app's mark for an agent waiting on the person, in its tinted circle. */
@Composable
internal fun NeedsYouMark() {
    val colors = AmuxTheme.colors
    Box(
        modifier = Modifier.size(28.dp).background(colors.accent.copy(alpha = 0.14f), CircleShape),
        contentAlignment = Alignment.Center,
    ) {
        Icon(AmuxIcon.NeedsYou, contentDescription = null, tint = colors.accent, modifier = Modifier.size(17.dp))
    }
}

/** Something opened under a row, set into the card. */
@Composable
internal fun Well(content: @Composable ColumnScope.() -> Unit) {
    Column(
        modifier = Modifier
            .padding(start = 14.dp, end = 14.dp, bottom = Space.s)
            .fillMaxWidth()
            .background(AmuxTheme.colors.ink.copy(alpha = 0.05f), RoundedCornerShape(AmuxTheme.metrics.cardRadius))
            .padding(14.dp),
        verticalArrangement = Arrangement.spacedBy(2.dp),
        content = content,
    )
}
