package sh.amux.features

import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.platform.LocalClipboardManager
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.unit.Dp
import kotlinx.coroutines.flow.drop
import sh.amux.appcore.Act
import sh.amux.appcore.AgentSetting
import sh.amux.appcore.CardAct
import sh.amux.appcore.CardView
import sh.amux.appcore.NotDoneView
import sh.amux.appcore.Offer
import sh.amux.appcore.RunsOn
import sh.amux.appcore.TerminalRunState
import sh.amux.appcore.Tool
import sh.amux.core.mirror.ChatMirror
import sh.amux.design.AmuxIcon
import sh.amux.uiview.Changeability
import sh.amux.uiview.ChildStanding
import sh.amux.uiview.SettingChange
import sh.amux.uiview.SettingsView
import sh.amux.words.ChatCard
import sh.amux.words.ChatNotices
import sh.amux.words.ChatWords
import sh.amux.words.LiveWork
import sh.amux.appcore.LiveWork as CoreLiveWork
import sh.amux.appcore.TerminalItem as CoreTerminalItem

/**
 * The chat's card, pulled in over the chat by its tab: open where the core
 * says it is, and a finger that opens or closes it tells the core so. The
 * core says when the tab speaks and when the card leans in to teach it.
 * [insets] and [dock] are as [OverviewLayer] has them; [open] opens a tool
 * of the chat over it, the card put away first.
 */
@Composable
internal fun ChatCardLayer(
    chat: ChatMirror,
    insets: PaddingValues,
    dock: Dp,
    press: (Offer) -> Unit,
    open: (Tool) -> Unit,
) {
    val card = chat.card.value ?: return
    val reveal = rememberOverviewReveal()
    val now by rememberUpdatedState(card)
    LaunchedEffect(card.open) {
        if (card.open != reveal.open) if (card.open) reveal.open() else reveal.close()
    }
    LaunchedEffect(reveal) {
        snapshotFlow { reveal.open }.drop(1).collect { if (it != now.open) press(now.turn) }
    }
    LaunchedEffect(card.teaches) { if (card.teaches) reveal.leanIn() }
    OverviewLayer(
        reveal = reveal,
        live = card.live?.words(),
        speaks = card.speaks && !reveal.dragging,
        insets = insets,
        dock = dock,
        onOpen = reveal::open,
    ) { room ->
        CoreOverviewCard(
            chat = chat,
            card = card,
            room = room,
            press = press,
            go = { offer ->
                reveal.close()
                press(offer)
            },
            open = { tool ->
                reveal.close()
                open(tool)
            },
        )
    }
}

/** The card's rows, each from the core's card and pressing its offers. */
@Composable
internal fun CoreOverviewCard(
    chat: ChatMirror,
    card: CardView,
    room: Dp,
    press: (Offer) -> Unit,
    go: (Offer) -> Unit,
    open: (Tool) -> Unit,
) {
    val clipboard = LocalClipboardManager.current
    val agent = chat.agent.value
    val works = card.worksIn
    val clock = remember { ElapsedClock { System.currentTimeMillis() } }
    OverviewFrame(room = room) {
        OverviewHeadRow(
            repository = works.repository,
            name = when {
                works.repository -> works.branch ?: stringResource(R.string.overview_no_branch)
                else -> works.folder.trimEnd('/').substringAfterLast('/').ifEmpty { agent.name }
            },
            place = ChatWords.workplace(
                base = works.base.takeIf { works.repository },
                place = if (works.repository) agent.card?.place.orEmpty() else "",
                device = agent.card?.host.orEmpty(),
            ),
            branch = works.branch.takeIf { works.repository },
            folder = works.folder,
            onCopy = { clipboard.setText(AnnotatedString(it)) },
        )
        if (works.reviews) OverviewChanges(works.changes, onReview = { open(Tool.Review) })
        // An agent inside another works in that one's folder, whose files
        // are the other's, as its changes are.
        if (works.folder.isNotEmpty() && (works.reviews || !works.repository)) {
            OverviewFiles(onOpen = { open(Tool.Files) })
        }
        card.parent?.let { parent -> OverviewParent(parent.card, onOpen = { go(parent.go) }) }
        card.tasks?.takeIf { it.entries.isNotEmpty() }?.let { OverviewTasks(it) }
        if (card.servers.isNotEmpty() || card.jobs.isNotEmpty()) CoreBackground(card, clock, press)
        if (card.subagents.isNotEmpty() || card.over.isNotEmpty()) CoreSubagents(card, go)
        val shells = chat.terminals.value?.shells.orEmpty()
        if (shells.isNotEmpty()) {
            OverviewTerminals(shells.map(::terminalLine), onOpen = { id ->
                shells.firstOrNull { it.id == id }?.let { go(it.show) }
            })
        }
    }
}

@Composable
private fun CoreBackground(card: CardView, clock: ElapsedClock, press: (Offer) -> Unit) {
    // The servers are no part of the count, and a 0 over one would read as
    // an empty list.
    Heading(
        title = stringResource(R.string.overview_section_background),
        count = if (card.jobs.isEmpty()) "" else card.jobs.size.toString(),
    )
    card.servers.forEach { OverviewServer(it) }
    val asking = card.stopping
    card.jobs.forEachIndexed { index, job ->
        OverviewJob(
            words = job.words,
            kind = job.kind,
            startedAtMs = job.startedAtMs,
            stopping = job.stopping,
            refused = job.refused.orEmpty(),
            index = index,
            clock = clock,
            onStop = job.stop.act?.let { { press(job.stop) } },
        )
        if (asking != null && asking.job == job.words) {
            StopQuestion(job = job.words, onStop = { press(asking.stop) }, onCancel = { press(asking.keep) })
        }
    }
}

@Composable
private fun CoreSubagents(card: CardView, go: (Offer) -> Unit) {
    var showsOver by rememberSaveable { mutableStateOf(false) }
    Heading(
        title = stringResource(R.string.overview_section_subagents),
        count = if (card.subagents.isEmpty()) "" else card.subagents.size.toString(),
    )
    card.subagents.forEach { child ->
        OverviewSubagent(child.card, child.standing ?: ChildStanding.RUNNING, onOpen = { go(child.go) })
    }
    if (card.over.isNotEmpty()) {
        Fold(
            icon = AmuxIcon.Settled,
            words = stringResource(R.string.overview_over, card.over.size),
            open = showsOver,
            tag = AskReviewTags.OVERVIEW_OVER,
            onToggle = { showsOver = !showsOver },
        )
        if (showsOver) card.over.forEach { child -> OverviewSubagent(child.card, ChildStanding.OVER, onOpen = { go(child.go) }) }
    }
}

/** A terminal open in the agent's folder: its command, else its name, and how its command ended. */
private fun terminalLine(item: CoreTerminalItem): ChatCard.Terminal {
    val running = item.state == TerminalRunState.RUNNING
    val isCommand = item.command.isNotEmpty() && (running || item.exitCode != null)
    val failed = { code: Int -> if (code == 0) ChatCard.Terminal.End.EXITED else ChatCard.Terminal.End.FAILED }
    return ChatCard.Terminal(
        id = item.id,
        words = if (isCommand) ChatWords.firstLine(item.command) else item.name,
        isCommand = isCommand,
        end = when (item.state) {
            TerminalRunState.RUNNING -> null
            TerminalRunState.PROMPT -> item.exitCode?.let(failed)
            TerminalRunState.EXITED -> failed(item.exitCode ?: 0)
        },
    )
}

private fun CoreLiveWork.words(): LiveWork = when (this) {
    is CoreLiveWork.Waiting -> LiveWork.Waiting(name, count.toInt())
    is CoreLiveWork.Tasks -> LiveWork.Tasks(done.toInt(), total.toInt())
    is CoreLiveWork.Subagents -> LiveWork.Subagents(v1.toInt())
    is CoreLiveWork.Background -> LiveWork.Background(v1.toInt())
}

/**
 * The agent's settings, while the core has a list of them open: each choice
 * presses the core's own offer for it, and closing tells the core.
 */
@Composable
internal fun CoreSettingsSheet(chat: ChatMirror, card: CardView, press: (Offer) -> Unit, act: (Act) -> Unit) {
    if (card.picking == null) return
    val runs = card.runsOn
    ChatSettingsModalSheet(
        state = ChatSettingsState(settings = runs.settings(), provider = chat.agent.value.card?.providerName),
        onChange = { change -> runs.pick(change)?.let(press) },
        onDismiss = { act(Act.Card(chat.id, CardAct.StopPicking)) },
    )
}

/** Opens the agent's settings, at its model. */
internal fun openSettings(chat: ChatMirror, act: (Act) -> Unit) = act(Act.Card(chat.id, CardAct.PickFrom(AgentSetting.MODEL)))

/** A choice can be changed where the core offers to pick another. */
private fun RunsOn.settings() = SettingsView(
    models = models.map { it.choice },
    efforts = efforts.map { it.choice },
    permissions = permissions.map { it.choice },
    modes = modes.map { it.choice },
    changeable = Changeability(
        model = models.any { it.pick.act != null },
        effort = efforts.any { it.pick.act != null },
        permission = permissions.any { it.pick.act != null },
        mode = modes.any { it.pick.act != null },
    ),
    commands = emptyList(),
)

private fun RunsOn.pick(change: SettingChange): Offer? = when (change) {
    is SettingChange.Model -> models.firstOrNull { it.choice.value == change.v1 }?.pick
    is SettingChange.Effort -> efforts.firstOrNull { it.choice.value == change.v1 }?.pick
    is SettingChange.Permission -> permissions.firstOrNull { it.choice.value == change.v1 }?.pick
    is SettingChange.Mode -> modes.firstOrNull { it.choice.value == change.v1 }?.pick
}

/** What the agent was asked and did not do, or may not have. */
internal fun notDoneWords(notDone: NotDoneView): String = notDone.why?.let(ChatNotices::notDone) ?: ChatNotices.MAY_NOT_BE_DONE
