package sh.amux.features

import sh.amux.appvalues.Draft
import sh.amux.words.EMPTY_DRAFT
import sh.amux.words.PlaceNames
import sh.amux.words.attachments
import sh.amux.words.draftOf
import sh.amux.words.isBlank
import sh.amux.words.words
import androidx.compose.runtime.CompositionLocalProvider
import sh.amux.uistate.Attention

import androidx.compose.ui.layout.onSizeChanged

import androidx.compose.runtime.mutableFloatStateOf

import sh.amux.wire.ByteKey

import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.layout.Layout
import androidx.compose.runtime.derivedStateOf
import androidx.compose.foundation.Image
import androidx.compose.foundation.MutatePriority
import androidx.compose.foundation.gestures.scrollBy
import androidx.compose.foundation.gestures.stopScroll
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.imeNestedScroll
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.union
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import java.io.File
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.flowOf
import sh.amux.design.AmuxGround
import sh.amux.design.AmuxTheme
import sh.amux.design.Space
import sh.amux.uiview.LiveRow
import sh.amux.uiview.RowState
import sh.amux.uiview.SentReviewRef
import sh.amux.uiview.ReviewPage
import sh.amux.uiview.ReviewChip
import sh.amux.uistate.AgentKey
import sh.amux.wire.AgentNameProblem
import sh.amux.uiview.AskCard
import sh.amux.uiview.AskDraft
import sh.amux.uiview.AttachmentView
import sh.amux.wire.BlobRef
import sh.amux.wire.ChangeTotals
import sh.amux.appvalues.ChatFrame
import sh.amux.uiview.CommandMatch
import sh.amux.uiview.Comparison
import sh.amux.uistate.Composer
import sh.amux.uistate.DeleteWarning
import sh.amux.uiview.FamilyHeader
import sh.amux.wire.Filing
import sh.amux.uiview.FileLink
import sh.amux.uiview.GroupState
import sh.amux.uiview.OpenedAgent
import sh.amux.uiview.Overview
import sh.amux.uiview.QueuedRow
import sh.amux.uiview.Reach
import sh.amux.wire.RouteKind
import sh.amux.uiview.SentPrompt
import sh.amux.uiview.SettingChange
import sh.amux.uiview.SettingsView
import sh.amux.uistate.Waiting
import sh.amux.words.AskReducer
import sh.amux.words.ChatWords
import sh.amux.words.EMPTY_GROUP_STATE
import sh.amux.words.OpenableLink

/** Semantic test tags for [ChatScreen] and its headers, banners, feed, and dialogs. */
object ChatScreenTags {
    const val TOP_BAR: String = "chat.topBar"
    const val OPENING: String = "chat.waiting"
    const val NOT_OPENED: String = "chat.failure"
    const val TITLE: String = "chat.title"
    const val HEADER: String = "chat.header"
    const val CHANGES: String = "chat.changes"
    const val OVERVIEW_ACTION: String = "chat.overview.action"
    const val MORE: String = "chat.more"
    const val MENU_OVERVIEW: String = "chat.menu.overview"
    const val MENU_SETTINGS: String = "chat.menu.settings"
    const val MENU_REVIEW: String = "chat.menu.review"
    const val MENU_PIN: String = "chat.menu.pin"
    const val MENU_UNPIN: String = "chat.menu.unpin"
    const val MENU_RENAME: String = "chat.menu.rename"
    const val MENU_COPY_ADDRESS: String = "chat.menu.copyAddress"
    const val MENU_SETTLE: String = "chat.menu.settle"
    const val MENU_UNSETTLE: String = "chat.menu.unsettle"
    const val MENU_CANCEL_STOP: String = "chat.menu.cancelStop"
    const val MENU_DELETE: String = "chat.menu.delete"
    const val FAMILY_PARENT: String = "chat.family.parent"
    const val GRIP: String = "chat.grip"
    const val HELD_STOP: String = "chat.settleHeld"
    const val HELD_STOP_CANCEL: String = "chat.settleHeld.cancel"
    const val ENDED_BANNER: String = "chat.ended"
    const val FEED: String = "chat.feed"
    const val PAGING: String = "chat.paging"
    const val PAGING_RETRY: String = "chat.paging.retry"
    const val LOADING: String = "chat.loading"
    const val EMPTY: String = "chat.empty"
    const val AWAY: String = "chat.away"
    const val NEW_ACTIVITY: String = "chat.newActivity"
    const val TO_NEWEST: String = "chat.toNewest"
    const val PREVIEW_DIALOG: String = "chat.preview"
    const val PREVIEW_CLOSE: String = "chat.preview.close"
    const val PREVIEW_OPEN: String = "chat.preview.open"
    const val PREVIEW_SHARE: String = "chat.preview.share"
    const val COMMAND_REPLACE_DIALOG: String = "chat.command.replace.dialog"
    const val COMMAND_REPLACE_CONFIRM: String = "chat.command.replace.confirm"
    const val COMMAND_REPLACE_KEEP: String = "chat.command.replace.keep"
    const val RENAME_DIALOG: String = "chat.rename.dialog"
    const val RENAME_INPUT: String = "chat.rename.field"
    const val RENAME_PROBLEM: String = "chat.rename.problem"
    const val RENAME_CONFIRM: String = "chat.rename.confirm"
    const val SETTLE_DIALOG: String = "chat.settle.dialog"
    const val SETTLE_CONFIRM: String = "chat.settle.confirm"
    const val DELETE_DIALOG: String = "chat.delete.dialog"
    const val DELETE_CONFIRM: String = "chat.delete.confirm"

    fun familyChild(name: String): String = "chat.family.child.$name"
    fun landing(index: Int): String = "chat.landing.$index"
}

/** Who a chat is with and where it runs, painted from the fleet before rows arrive. */
@Immutable
data class ChatSubject(
    val name: String,
    val host: String = "",
    val directory: String = "",
    /** The repository it works in, as its fleet card names it: the repository's name, else its folder's. */
    val repository: String = "",
    /** The fleet lists agents on more than one device, so the header names this one's, as its card does. */
    val namesDevice: Boolean = false,
    val branch: String? = null,
    val reach: Reach = Reach.Online(RouteKind.DIRECT),
    val connecting: Boolean = false,
    val descendants: Int = 0,
    val backgroundJobs: Int = 0,
    val closeHeld: Boolean = false,
    val filing: Filing = Filing.OPEN,
    val topLevel: Boolean = true,
    val native: Boolean = false,
    val key: AgentKey? = null,
) {
    val reachable: Boolean
        get() = reach is Reach.Online

    /**
     * "amux", or "amux · studio" when the fleet spans devices; the device
     * alone for an agent with no folder of its own.
     */
    val located: String
        get() {
            val device = PlaceNames.host(host)
            return when {
                repository.isEmpty() -> device
                !namesDevice || device.isEmpty() -> repository
                else -> "$repository · $device"
            }
        }

    val address: String
        get() = listOfNotNull(
            name.takeIf { it.isNotEmpty() },
            host.takeIf { it.isNotEmpty() }?.lowercase(),
        ).joinToString("/")

    fun toOverviewUi(): ChatSubjectUi = ChatSubjectUi(
        name = name,
        host = host,
        directory = directory,
        branch = branch,
        address = if (native) "" else address,
    )
}

/** Top-edge history paging status rendered above the oldest transcript row. */
sealed interface ChatPagingUi {
    data object Idle : ChatPagingUi
    data object Fetching : ChatPagingUi
    data object Unreachable : ChatPagingUi
    data class Failed(val reason: String) : ChatPagingUi
}

/** One-shot overlay requested by a slash command (such as `/model` or `/rename`). */
enum class ChatRequestedOverlay {
    Settings,
    Rename,
}

/** Pure immutable UI state rendered by [ChatScreen]. */
@Immutable
data class ChatScreenState(
    val subject: ChatSubject,
    val family: FamilyHeader? = null,
    val keys: List<String> = emptyList(),
    val empty: Boolean = keys.isEmpty(),
    val frame: ChatFrame? = null,
    val ask: AskCard? = null,
    val overview: Overview? = null,
    val overviewChangesComparison: Comparison? = null,
    val overviewChangesLoading: Boolean = false,
    val overviewChangesError: String? = null,
    val settings: SettingsView? = null,
    val openedAgents: Map<ByteKey, OpenedAgent> = emptyMap(),
    val liveSubagents: GroupState = EMPTY_GROUP_STATE,
    /** The row carrying the live mark; none puts the activity at the feed's end. */
    val live: LiveRow? = null,
    val groupStates: Map<String, GroupState> = emptyMap(),
    val expanded: Set<String> = emptySet(),
    val paging: ChatPagingUi = ChatPagingUi.Idle,
    val loadingHint: Boolean = false,
    val following: Boolean = true,
    val toNewest: Int = 0,
    /** The draft: its words with each attachment where it was put among them. */
    val message: Draft = EMPTY_DRAFT,
    /** How many of the composer's edits the model had taken when it wrote [message]. */
    val draftEdits: Int = 0,
    /** The bytes of the draft's pictures this phone holds, by hash. */
    val draftImages: Map<ByteKey, ByteArray> = emptyMap(),
    /** Bumped each time a reply quoting the chat lands in the draft. */
    val replied: Int = 0,
    /** Whether the composer takes words, for a selection's Reply. */
    val takesReplies: Boolean = false,
    val uploadingCount: Int = 0,
    val sending: Boolean = false,
    val canSend: Boolean = false,
    val canResume: Boolean = false,
    val notice: String? = null,
    val comparison: Comparison = Comparison.UNCOMMITTED,
    val comparisons: List<Comparison> = listOf(Comparison.UNCOMMITTED),
    val changes: ChangeTotals? = null,
    val slashMatches: List<CommandMatch> = emptyList(),
    val activitySubject: String? = null,
    val landingInFeed: List<SentPrompt> = emptyList(),
    val landingInQueue: List<SentPrompt> = emptyList(),
    val keptAskDraft: AskDraft? = null,
    val requestedOverlay: ChatRequestedOverlay? = null,
    val openedAttachment: ChatOpenedAttachmentUi? = null,
    val dictationEnabled: Boolean = false,
    val dictationActive: Boolean = false,
    val dictationSentence: String? = null,
    /** Dictation was refused access; the sentence comes with the way to Settings. */
    val dictationDenied: Boolean = false,
    /** Whether the dock's task row starts open, as a story pictures it. */
    val dockOpen: Boolean = false,
    /** The review's drafts the next message sends, shown as a chip in the composer. */
    val reviewChip: ReviewChip? = null,
    /** The sent review whose round is raised over the chat. */
    val round: OpenedRound? = null,
) {
    val arrivalsHeld: Boolean
        get() = frame?.arrivalsHeld == true

    val newActivity: Boolean
        get() = !following && arrivalsHeld

    val hasOverviewHighlights: Boolean
        get() {
            val ov = overview ?: return false
            val hasTasks = ov.tasks?.let { it.total > 0u || it.entries.isNotEmpty() } == true
            return hasTasks ||
                ov.jobs.isNotEmpty() ||
                ov.failedServers.isNotEmpty() ||
                ov.usageNearLimit != null ||
                (ov.changes?.totals?.files ?: 0u) > 0u
        }
}

/** Pure Kotlin agent-name validation matching the host rules for offline tests/previews. */
fun defaultValidateAgentName(name: String): AgentNameProblem? {
    val trimmed = name.trim()
    if (trimmed.isEmpty()) return AgentNameProblem.EMPTY
    if (trimmed.length > 64) return AgentNameProblem.TOO_LONG
    val first = trimmed.first()
    if (!(first in 'a'..'z' || first in '0'..'9')) return AgentNameProblem.CHARACTERS
    if (trimmed.any { ch -> !(ch in 'a'..'z' || ch in '0'..'9' || ch == '-') }) {
        return AgentNameProblem.CHARACTERS
    }
    return null
}

/** Callbacks emitted by [ChatScreen] without coupling to runtime, platform pickers, or navigation. */
@Immutable
data class ChatScreenCallbacks(
    val onBack: () -> Unit = {},
    /** Quotes selected words into the draft. */
    val onReply: (String) -> Unit = {},
    val onReadingChange: (atNewest: Boolean) -> Unit = {},
    val onReachedTop: () -> Unit = {},
    val onJumpToNewest: () -> Unit = {},
    val onToggleExpand: (rowId: String) -> Unit = {},
    val onToggleRun: (rowId: String) -> Unit = {},
    val onToggleGroup: (rowId: String) -> Unit = {},
    /** Opens or closes a finished turn, by its id, from its line. */
    val onToggleTurn: (turn: Long) -> Unit = {},
    val onOpenAgent: (AgentKey) -> Unit = {},
    /**
     * Opens the agent's review page: from the changes capsule and its menu
     * item, the overview's changes, the composer's review chip and a sent
     * review's round. Each shows whenever the chat has what it opens; with
     * the host's reviews experiment off the page itself says so.
     */
    val onOpenReview: () -> Unit = {},
    /** Discards the review's drafts, confirmed from the composer's chip. */
    val onDiscardReviewDrafts: () -> Unit = {},
    /** Raises the round a sent review closed, from its chip in the chat. */
    val onOpenRound: (sent: SentReviewRef, text: String) -> Unit = { _, _ -> },
    /** The round [ChatScreenState.round] names is raised: the sheet is the screen's from here. */
    val onRoundRaised: () -> Unit = {},
    /** Reads a sent review's round from the agent's computer; null once it holds none of it. */
    val readRound: suspend (SentReviewRef) -> ReviewPage? = { null },
    val onOpenAttachment: (BlobRef) -> Unit = {},
    val onOpenAttachmentExternally: (File) -> Unit = {},
    val onShareAttachment: (File) -> Unit = {},
    val onClearOpenedAttachment: () -> Unit = {},
    val onOpenLink: (OpenableLink) -> Unit = {},
    /** Opens the page of a file the agent named, or one a step read or changed. */
    val onOpenFile: (FileLink) -> Unit = {},
    val onCopyCode: (String) -> Unit = {},
    val onCopyAddress: (String) -> Unit = {},
    val onDraftChange: (Draft) -> Unit = {},
    val pastesAsAttachment: (String) -> Boolean = { false },
    val onSend: () -> Unit = {},
    val onResume: () -> Unit = {},
    val onInterrupt: () -> Unit = {},
    val onAttach: (AttachChoice, at: Int?) -> Unit = { _, _ -> },
    val onPickCommand: (CommandMatch) -> Unit = {},
    val onSendNow: (QueuedRow) -> Unit = {},
    val onWithdraw: (QueuedRow) -> Unit = {},
    val onResend: (ByteKey) -> Unit = {},
    val onDiscard: (ByteKey) -> Unit = {},
    val onDismissRefused: (ByteKey) -> Unit = {},
    val onStopJob: (String) -> Unit = {},
    val onToggleDictation: () -> Unit = {},
    val onOpenDictationSettings: () -> Unit = {},
    val onAskAction: (AskAction) -> Unit = {},
    val onAskDraftChange: (askKey: String, AskDraft) -> Unit = { _, _ -> },
    val askReducer: AskReducer? = null,
    val onSelectComparison: (Comparison) -> Unit = {},
    val onRetryChangedFiles: () -> Unit = {},
    val onChangeSetting: (SettingChange) -> Unit = {},
    val onOverviewOpenChange: (Boolean) -> Unit = {},
    val onClearRequestedOverlay: () -> Unit = {},
    val onPin: () -> Unit = {},
    val onUnpin: () -> Unit = {},
    val onRename: (String) -> Unit = {},
    val onSettle: () -> Unit = {},
    val onUnsettle: () -> Unit = {},
    val onCancelSettle: () -> Unit = {},
    val onDelete: (discardingChanges: Boolean) -> Unit = {},
    val onPreviewDelete: suspend () -> Result<DeleteWarning?> = { Result.success(null) },
    val validateAgentName: (String) -> AgentNameProblem? = ::defaultValidateAgentName,
)

/**
 * How few rows may stay above the first one on screen before older history
 * is read: about a screen of folded turns, so the page lands before the
 * reader reaches the top.
 */
private const val TOP_PAGING_THRESHOLD: Int = 12

/** How much of the transcript stays in sight above a docked ask. */
private val FeedGlimpse = 48.dp

/**
 * The transcript above what stands under it. The dock is measured first,
 * in all the room but a [FeedGlimpse] of the transcript, so a tall ask
 * always leaves the person a view of what it is about; past that room the
 * ask's own content scrolls. Whatever the dock holds besides the ask, its
 * banners, notices and padding, comes out of the same room, so nothing is
 * counted by hand. The transcript takes what is left.
 */
@Composable
private fun TranscriptOverDock(
    transcript: @Composable () -> Unit,
    dock: @Composable () -> Unit,
    modifier: Modifier = Modifier,
) {
    Layout(contents = listOf(transcript, dock), modifier = modifier) { (feed, under), constraints ->
        val height = constraints.maxHeight
        val width = constraints.maxWidth
        val glimpse = FeedGlimpse.roundToPx().coerceAtMost(height)
        val dockPlaceable = under.single().measure(
            Constraints(minWidth = width, maxWidth = width, minHeight = 0, maxHeight = height - glimpse),
        )
        val feedHeight = height - dockPlaceable.height
        val feedPlaceable = feed.single().measure(Constraints.fixed(width, feedHeight))
        layout(width, height) {
            feedPlaceable.place(0, 0)
            dockPlaceable.place(0, feedHeight)
        }
    }
}

/**
 * Full-screen agent conversation view.
 *
 * Composes the top app bar, the line naming who started a subagent, the
 * ended banner, keyed per-row transcript `LazyColumn`, floating New activity
 * pill, and the edge-to-edge IME-aware bottom dock (switching cleanly between
 * [AskCardView] and [ChatComposer] with its dock).
 */
@OptIn(ExperimentalMaterial3Api::class, ExperimentalLayoutApi::class)
@Composable
fun ChatScreen(
    state: ChatScreenState,
    rowSource: ChatRowSource,
    callbacks: ChatScreenCallbacks = ChatScreenCallbacks(),
    modifier: Modifier = Modifier,
    clock: ElapsedClock = ElapsedClock.Still,
) {
    val chatIdentity: Any = state.subject.key
        ?: state.frame?.agent
        ?: state.subject.address.ifEmpty { state.subject.name }

    key(chatIdentity) {
        // The feed's running step and its last line count time on the
        // screen's clock, as the rest of the screen does.
        CompositionLocalProvider(LocalElapsedClock provides clock) {
            ChatScreenContent(
                state = state,
                rowSource = rowSource,
                callbacks = callbacks,
                clock = clock,
                modifier = modifier,
            )
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class, ExperimentalLayoutApi::class)
@Composable
private fun ChatScreenContent(
    state: ChatScreenState,
    rowSource: ChatRowSource,
    callbacks: ChatScreenCallbacks,
    clock: ElapsedClock,
    modifier: Modifier = Modifier,
) {
    val colors = AmuxTheme.colors
    val lastKey = state.keys.lastOrNull()
    val lastLandingId = state.landingInFeed.lastOrNull()?.inputId
    val totalTailAnchor = state.keys.size + state.landingInFeed.size
    val listState = rememberLazyListState(
        initialFirstVisibleItemIndex = if (state.following && totalTailAnchor > 0) totalTailAnchor - 1 else 0,
    )
    val currentCallbacks by rememberUpdatedState(callbacks)
    val currentFollowing by rememberUpdatedState(state.following)

    val page = rememberPageReveal()
    var pageWidthPx by remember { mutableFloatStateOf(1f) }
    var settingsOpen by remember { mutableStateOf(false) }
    var renameOpen by remember { mutableStateOf(false) }
    var settleConfirmCuts by remember { mutableStateOf<String?>(null) }
    var deleteOpen by remember { mutableStateOf(false) }
    var pendingCommandPrefix by remember { mutableStateOf<String?>(null) }
    var localPreview by remember { mutableStateOf<ChatOpenedAttachmentUi?>(null) }

    val pageShowing = page.showing
    LaunchedEffect(pageShowing) {
        currentCallbacks.onOverviewOpenChange(pageShowing)
    }

    LaunchedEffect(state.requestedOverlay) {
        when (state.requestedOverlay) {
            ChatRequestedOverlay.Settings -> {
                settingsOpen = true
                currentCallbacks.onClearRequestedOverlay()
            }
            ChatRequestedOverlay.Rename -> {
                renameOpen = true
                currentCallbacks.onClearRequestedOverlay()
            }
            null -> Unit
        }
    }

    val descendants = remember(state.subject.descendants, state.family) {
        val fromFamily = state.family?.children?.sumOf { it.members.toInt() } ?: 0
        maxOf(state.subject.descendants.toInt(), fromFamily)
    }

    val requestSettle: () -> Unit = {
        val cuts = ChatWords.closeCuts(
            name = state.subject.name,
            phase = state.frame?.phase,
            jobs = maxOf(state.subject.backgroundJobs.toInt(), state.overview?.jobs?.size ?: 0),
            subAgents = descendants,
        )
        if (cuts == null) {
            callbacks.onSettle()
        } else {
            settleConfirmCuts = cuts
        }
    }

    var initialFollowDone by remember { mutableStateOf(!state.following || totalTailAnchor == 0) }
    var programmaticScrollCount by remember(listState) { mutableIntStateOf(0) }
    var programmaticScrollEpoch by remember(listState) { mutableIntStateOf(0) }
    var userScrolledSinceSettle by remember { mutableStateOf(false) }
    var userHasInteracted by remember { mutableStateOf(false) }
    val currentKeysAnchor by rememberUpdatedState(
        Triple(state.keys.firstOrNull(), state.keys.lastOrNull(), totalTailAnchor),
    )
    val currentKeys by rememberUpdatedState(state.keys)

    suspend fun pinTranscriptToBottom(lastIndex: Int) {
        if (lastIndex < 0) return
        val currentInfo = listState.layoutInfo
        val currentLast = currentInfo.visibleItemsInfo.lastOrNull()
        if (currentLast != null &&
            currentLast.index == currentInfo.totalItemsCount - 1 &&
            currentLast.index >= lastIndex
        ) {
            val overflow = (currentLast.offset + currentLast.size) - currentInfo.viewportEndOffset
            if (overflow <= 0) return
            programmaticScrollCount += 1
            try {
                listState.scrollBy(overflow.toFloat())
            } finally {
                programmaticScrollEpoch += 1
                programmaticScrollCount -= 1
            }
            return
        }
        programmaticScrollCount += 1
        try {
            listState.scrollToItem(lastIndex)
            val info = listState.layoutInfo
            val lastVisible = info.visibleItemsInfo.lastOrNull()
            if (lastVisible != null && lastVisible.index == info.totalItemsCount - 1) {
                val overflow = (lastVisible.offset + lastVisible.size) - info.viewportEndOffset
                if (overflow > 0) {
                    listState.scrollBy(overflow.toFloat())
                }
            }
        } finally {
            programmaticScrollEpoch += 1
            programmaticScrollCount -= 1
        }
    }

    // Follows the keys and the tail row's streaming revision, so a splice
    // anywhere (rows in above the newest as others leave the top keep the
    // count and the tail) and a reply growing as it streams keep the newest
    // row in view. The revision is read here, in the effect, rather than in
    // composition, so a streamed token re-pins the list without recomposing
    // the screen.
    var jumpedTo by remember { mutableIntStateOf(state.toNewest) }
    LaunchedEffect(
        state.following,
        state.toNewest,
        state.keys,
        lastLandingId,
        totalTailAnchor,
    ) {
        if (state.toNewest != jumpedTo) {
            jumpedTo = state.toNewest
            // A jump asked for mid-flick stops the flick first, at a
            // priority above the reader's own: left running, the fling
            // carried the list on from the bottom and following turned off
            // again. Stopping it is a move of the list's own: read as the
            // reader coming to rest up there, it would turn following off
            // before the list had reached the newest row.
            programmaticScrollCount += 1
            try {
                listState.stopScroll(MutatePriority.PreventUserInput)
                userScrolledSinceSettle = false
                if (totalTailAnchor > 0) {
                    pinTranscriptToBottom(maxOf(listState.layoutInfo.totalItemsCount, totalTailAnchor) - 1)
                }
            } finally {
                programmaticScrollEpoch += 1
                programmaticScrollCount -= 1
            }
        }
        if (state.following && totalTailAnchor > 0) {
            val tail = lastKey?.let(rowSource::revisions) ?: flowOf(0)
            tail.distinctUntilChanged().collect {
                val totalItems = listState.layoutInfo.totalItemsCount
                val lastIndex = maxOf(totalItems, totalTailAnchor) - 1
                pinTranscriptToBottom(lastIndex)
                initialFollowDone = true
            }
        } else {
            initialFollowDone = true
        }
    }

    // Re-pin to the newest row when following and the feed viewport or laid-out item
    // count changes (e.g., IME opens/closes, footer banner appears/disappears, or
    // LazyColumn lays out newly appended rows after the first composition pass).
    LaunchedEffect(listState, state.following) {
        if (!state.following) return@LaunchedEffect
        snapshotFlow {
            val info = listState.layoutInfo
            info.viewportEndOffset to info.totalItemsCount
        }
            .distinctUntilChanged()
            .collect { (viewportEnd, totalItems) ->
                if (
                    viewportEnd > 0 &&
                    totalItems > 0 &&
                    !listState.isScrollInProgress &&
                    !isNearTranscriptBottom(listState)
                ) {
                    pinTranscriptToBottom(totalItems - 1)
                }
            }
    }

    // Any scroll outside our own auto-follow calls (touch drag, wheel, keyboard,
    // accessibility actions) updates reading/following state, while frame-0 layout,
    // programmatic scrollToItem, cap-scrolling, and IME viewport shrink do not.
    // The place read is the first row on screen by key, not by index: rows
    // spliced in or out above it move its index while the reader stays put,
    // and the list lays the splice out a frame after the keys change, so the
    // keys' anchor alone can't tell that apart from a scroll.
    LaunchedEffect(listState) {
        var settledPosition: Pair<Any?, Int>? = null
        var settledAnchor: Triple<String?, String?, Int>? = null
        var settledEpoch = programmaticScrollEpoch
        snapshotFlow {
            TranscriptScrollObservation(
                scrolling = listState.isScrollInProgress,
                programmatic = programmaticScrollCount,
                epoch = programmaticScrollEpoch,
                atBottom = isNearTranscriptBottom(listState),
                firstKey = listState.layoutInfo.visibleItemsInfo.firstOrNull()?.key,
                firstOffset = listState.firstVisibleItemScrollOffset,
                followReady = initialFollowDone,
                anchor = currentKeysAnchor,
            )
        }
            .distinctUntilChanged()
            .collect { obs ->
                val pos = obs.firstKey to obs.firstOffset
                if (!obs.followReady || obs.programmatic > 0) {
                    settledPosition = pos
                    settledAnchor = obs.anchor
                    settledEpoch = obs.epoch
                    return@collect
                }
                if (obs.scrolling) {
                    settledEpoch = obs.epoch
                    settledAnchor = obs.anchor
                    userScrolledSinceSettle = true
                    userHasInteracted = true
                } else if (userScrolledSinceSettle) {
                    userScrolledSinceSettle = false
                    settledPosition = pos
                    settledAnchor = obs.anchor
                    settledEpoch = obs.epoch
                    currentCallbacks.onReadingChange(obs.atBottom)
                } else if (obs.epoch != settledEpoch || obs.anchor != settledAnchor) {
                    settledPosition = pos
                    settledAnchor = obs.anchor
                    settledEpoch = obs.epoch
                } else if (settledPosition != null && pos != settledPosition) {
                    // The row that was first on screen went with a splice:
                    // the list moved to what replaced it, the reader didn't.
                    val gone = settledPosition?.first.let { it !is String || it !in currentKeys }
                    val moved = pos.first == settledPosition?.first || !gone
                    settledPosition = pos
                    if (moved) {
                        userHasInteracted = true
                        currentCallbacks.onReadingChange(obs.atBottom)
                    }
                } else {
                    settledPosition = pos
                }
            }
    }

    LaunchedEffect(
        listState,
        state.keys.size,
        state.frame?.hasOlder,
        state.paging,
        initialFollowDone,
        userHasInteracted,
    ) {
        if (!initialFollowDone) return@LaunchedEffect
        snapshotFlow { listState.firstVisibleItemIndex }
            .distinctUntilChanged()
            .collect { firstVisible ->
                if ((!currentFollowing || userHasInteracted) &&
                    state.keys.isNotEmpty() &&
                    firstVisible < TOP_PAGING_THRESHOLD &&
                    state.frame?.hasOlder == true &&
                    state.paging is ChatPagingUi.Idle
                ) {
                    currentCallbacks.onReachedTop()
                }
            }
    }

    val rowCallbacks = remember(callbacks, rowSource, state.takesReplies) {
        ChatRowCallbacks(
            onReply = if (state.takesReplies) callbacks.onReply else null,
            onToggleExpand = callbacks.onToggleExpand,
            onToggleRun = callbacks.onToggleRun,
            onToggleGroup = callbacks.onToggleGroup,
            onToggleTurn = callbacks.onToggleTurn,
            onOpenAgent = callbacks.onOpenAgent,
            onOpenImage = { hash, label ->
                val blob = BlobRef(hash = hash, name = label, mime = "image/png", size = 0uL)
                val bytes = if (hash.isNotEmpty()) rowSource.imageBytes(blob) else null
                if (bytes != null) {
                    localPreview = ChatOpenedAttachmentUi(name = label, bytes = bytes, isImage = true)
                } else if (hash.isNotEmpty()) {
                    callbacks.onOpenAttachment(blob)
                } else {
                    localPreview = ChatOpenedAttachmentUi(name = label, bytes = null, isImage = true)
                }
            },
            onOpenAttachment = { view ->
                when (view) {
                    is AttachmentView.Image -> {
                        val bytes = rowSource.imageBytes(view.v1)
                        if (bytes != null) {
                            localPreview = ChatOpenedAttachmentUi(
                                name = view.v1.name,
                                bytes = bytes,
                                isImage = true,
                            )
                        } else {
                            callbacks.onOpenAttachment(view.v1)
                        }
                    }
                    is AttachmentView.File -> callbacks.onOpenAttachment(view.v1)
                    is AttachmentView.SentReview -> callbacks.onOpenRound(view.review, view.text)
                    else -> Unit
                }
            },
            onOpenLink = callbacks.onOpenLink,
            onOpenFile = callbacks.onOpenFile,
            onCopyCode = callbacks.onCopyCode,
        )
    }

    val detached = state.frame?.composer?.mode == Composer.Waiting(Waiting.DETACHED)
    val placeLine = chatPlaceLine(state.subject, detached)

    AmuxGround(
        modifier = modifier
            .fillMaxSize()
            .onSizeChanged { pageWidthPx = it.width.toFloat().coerceAtLeast(1f) }
            .testTag(TestTags.SCREEN_CHAT),
    ) {
        Scaffold(
            // Modal as the sheet it replaced was: TalkBack stays on the page.
            modifier = if (page.showing) Modifier.clearAndSetSemantics {} else Modifier,
            containerColor = Color.Transparent,
            contentColor = colors.ink,
            contentWindowInsets = WindowInsets(0, 0, 0, 0),
            topBar = {
                val transcriptScrolled by remember { derivedStateOf { listState.canScrollBackward } }
                ChatTopBar(
                    scrolled = transcriptScrolled,
                    subject = state.subject,
                    placeLine = placeLine,
                    detached = detached,
                    unconfirmed = detached || !state.subject.reachable,
                    changes = state.changes,
                    hasOverviewHighlights = state.hasOverviewHighlights,
                    settingsAvailable = state.settings != null,
                    onBack = callbacks.onBack,
                    onOpenOverview = { page.open() },
                    onOpenSettings = { settingsOpen = true },
                    onOpenReview = callbacks.onOpenReview,
                    onPin = callbacks.onPin,
                    onUnpin = callbacks.onUnpin,
                    onOpenRename = { renameOpen = true },
                    onCopyAddress = { callbacks.onCopyAddress(state.subject.address) },
                    onSettle = requestSettle,
                    onUnsettle = callbacks.onUnsettle,
                    onCancelSettle = callbacks.onCancelSettle,
                    onOpenDelete = { deleteOpen = true },
                )
            },
        ) { innerPadding ->
            Column(
                modifier = Modifier
                    .fillMaxSize()
                    .padding(innerPadding)
                    .windowInsetsPadding(WindowInsets.navigationBars.union(WindowInsets.ime)),
            ) {
                // Who started this agent, for a subagent's chat.
                val family = state.family
                if (family != null) {
                    ChatFamilyBar(
                        family = family,
                        onOpenAgent = callbacks.onOpenAgent,
                    )
                }

                // Deleted / ended chat notice
                val endedMessage = state.frame?.ended
                if (!endedMessage.isNullOrBlank()) {
                    EndedChatBanner(message = endedMessage)
                }

                TranscriptOverDock(
                    modifier = Modifier
                        .weight(1f)
                        .fillMaxWidth(),
                    transcript = {
                        // The transcript and its floating New activity pill.
                        Box(
                            modifier = Modifier
                                .fillMaxSize()
                                .imeNestedScroll(),
                        ) {
                            val jumps = !state.following && state.keys.isNotEmpty()
                            ChatTranscriptList(
                                state = state,
                                rowSource = rowSource,
                                listState = listState,
                                callbacks = rowCallbacks,
                                onRetryPaging = { callbacks.onReachedTop() },
                                clearance = if (state.newActivity || jumps) FloatingClearance else 0.dp,
                            )

                            // The agent's page's handle, while it holds something live.
                            val gripShown = gripShown(state)
                            // Kept while a finger holds it, even if what it
                            // stood for ends mid-drag, so the page settles.
                            if ((gripShown || page.dragging) && !page.open) {
                                PageGrip(
                                    reveal = page,
                                    widthPx = pageWidthPx,
                                    modifier = Modifier
                                        .align(Alignment.BottomEnd)
                                        .padding(bottom = GripLift),
                                )
                            }

                            if (state.newActivity) {
                                NewActivityPill(
                                    onClick = callbacks.onJumpToNewest,
                                    modifier = Modifier
                                        .align(Alignment.BottomCenter)
                                        .padding(bottom = Space.s),
                                )
                            } else if (jumps) {
                                JumpToNewestButton(
                                    onClick = callbacks.onJumpToNewest,
                                    modifier = Modifier
                                        .align(Alignment.BottomCenter)
                                        .padding(bottom = Space.s),
                                )
                            }
                        }
                    },
                    dock = {
                        // The open ask in the composer's place, or the composer and its dock.
                        ChatBottomDock(
                            state = state,
                            callbacks = callbacks,
                            clock = clock,
                            onOpenSettings = { settingsOpen = true },
                        )
                    },
                )
            }
        }

        AgentPageLayer(reveal = page, widthPx = pageWidthPx) {
            AgentPageContent(
                state = ChatOverviewState(
                    subject = state.subject.toOverviewUi(),
                    overview = state.overview,
                    changesComparison = state.overviewChangesComparison,
                    changesLoading = state.overviewChangesLoading,
                    changesError = state.overviewChangesError,
                    context = state.frame?.context,
                    comparisons = state.comparisons,
                    comparison = state.comparison,
                    baseBranch = state.frame?.git?.baseBranch,
                    changeTotals = state.changes,
                    family = state.family,
                    nowMs = clock.nowMs(),
                ),
                onAction = { action ->
                    when (action) {
                        is ChatOverviewAction.StopJob -> callbacks.onStopJob(action.key)
                        is ChatOverviewAction.SelectComparison -> callbacks.onSelectComparison(action.comparison)
                        ChatOverviewAction.RetryChanges -> callbacks.onRetryChangedFiles()
                        ChatOverviewAction.OpenReview -> {
                            page.close()
                            callbacks.onOpenReview()
                        }
                        is ChatOverviewAction.OpenAgent -> {
                            page.close()
                            callbacks.onOpenAgent(action.agent)
                        }
                        ChatOverviewAction.Dismiss -> page.close()
                    }
                },
            )
        }
    }

    // Modal sheets & dialogs owned by ChatScreen
    // A raised round is held here, not by the chat's model, so it goes with
    // the screen: a chat left by a tab or a link and come back to does not
    // raise it again.
    var raisedRound by remember { mutableStateOf<OpenedRound?>(null) }
    LaunchedEffect(state.round) {
        val round = state.round ?: return@LaunchedEffect
        raisedRound = round
        callbacks.onRoundRaised()
    }
    (state.round ?: raisedRound)?.let { round ->
        ReviewRoundSheet(
            sent = round.sent,
            text = round.text,
            read = { callbacks.readRound(round.sent) },
            onOpenReview = callbacks.onOpenReview,
            onClose = { raisedRound = null },
        )
    }

    val currentSettings = state.settings
    if (settingsOpen && currentSettings != null) {
        ChatSettingsModalSheet(
            state = ChatSettingsState(
                settings = currentSettings,
                provider = state.frame?.provider?.name,
                context = state.frame?.context,
            ),
            onChange = callbacks.onChangeSetting,
            onDismiss = { settingsOpen = false },
            onSelectCommand = { command ->
                settingsOpen = false
                val token = command.sigil.ifEmpty { "/" } + command.name
                val prefix = "$token "
                val words = state.message.words
                val trimmedStart = words.trimStart()
                when {
                    state.message.isBlank -> callbacks.onDraftChange(draftOf(prefix))
                    trimmedStart == token || trimmedStart.startsWith(prefix) -> Unit
                    else -> pendingCommandPrefix = prefix
                }
            },
        )
    }

    val commandToReplace = pendingCommandPrefix
    if (commandToReplace != null) {
        AlertDialog(
            onDismissRequest = { pendingCommandPrefix = null },
            containerColor = colors.raised,
            titleContentColor = colors.ink,
            textContentColor = colors.inkMuted,
            modifier = Modifier.testTag(ChatScreenTags.COMMAND_REPLACE_DIALOG),
            title = {
                Text(
                    text = stringResource(R.string.chat_command_replace_title),
                    style = AmuxTheme.typography.bodyEmphasis,
                )
            },
            text = {
                Text(
                    text = stringResource(R.string.chat_command_replace_detail, commandToReplace.trim()),
                    style = AmuxTheme.typography.detail,
                    color = colors.inkMuted,
                )
            },
            confirmButton = {
                TextButton(
                    onClick = {
                        pendingCommandPrefix = null
                        callbacks.onDraftChange(draftOf(commandToReplace, state.message.attachments))
                    },
                    modifier = Modifier.testTag(ChatScreenTags.COMMAND_REPLACE_CONFIRM),
                ) {
                    Text(
                        text = stringResource(R.string.chat_command_replace_confirm),
                        style = AmuxTheme.typography.bodyEmphasis,
                        color = colors.ink,
                    )
                }
            },
            dismissButton = {
                TextButton(
                    onClick = { pendingCommandPrefix = null },
                    modifier = Modifier.testTag(ChatScreenTags.COMMAND_REPLACE_KEEP),
                ) {
                    Text(
                        text = stringResource(R.string.chat_command_replace_keep),
                        style = AmuxTheme.typography.body,
                        color = colors.inkMuted,
                    )
                }
            },
        )
    }

    if (renameOpen) {
        RenameAgentDialog(
            currentName = state.subject.name,
            validateName = callbacks.validateAgentName,
            onDismiss = { renameOpen = false },
            onConfirm = { newName ->
                renameOpen = false
                callbacks.onRename(newName)
            },
        )
    }

    val cutsToConfirm = settleConfirmCuts
    if (cutsToConfirm != null) {
        SettleAgentDialog(
            agentName = state.subject.name,
            cuts = cutsToConfirm,
            onDismiss = { settleConfirmCuts = null },
            onConfirm = {
                settleConfirmCuts = null
                callbacks.onSettle()
            },
        )
    }

    if (deleteOpen) {
        DeleteAgentDialog(
            agentName = state.subject.name,
            descendants = descendants,
            onPreviewDelete = callbacks.onPreviewDelete,
            onDismiss = { deleteOpen = false },
            onConfirm = { discardingChanges ->
                deleteOpen = false
                callbacks.onDelete(discardingChanges)
            },
        )
    }

    val previewTarget = state.openedAttachment ?: localPreview
    if (previewTarget != null) {
        AttachmentPreviewDialog(
            attachment = previewTarget,
            onOpenExternally = callbacks.onOpenAttachmentExternally,
            onShare = callbacks.onShareAttachment,
            onDismiss = {
                localPreview = null
                if (state.openedAttachment != null) {
                    callbacks.onClearOpenedAttachment()
                }
            },
        )
    }
}

private data class TranscriptScrollObservation(
    val scrolling: Boolean,
    val programmatic: Int,
    val epoch: Int,
    val atBottom: Boolean,
    val firstKey: Any?,
    val firstOffset: Int,
    val followReady: Boolean,
    val anchor: Triple<String?, String?, Int>,
)

/**
 * A chat whose conversation is not here: still opening, or not coming, with
 * why in the computer's own words. Drawn as the app's other empty states are,
 * a heading and a sentence at the top, under the bar's back arrow, so the way
 * out is where it is on the chat it stands in for.
 *
 * [failure] null is the opening state.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun ChatPlaceholderScreen(
    title: String,
    failure: String?,
    onBack: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val colors = AmuxTheme.colors
    val typography = AmuxTheme.typography
    val backLabel = stringResource(R.string.action_back)
    AmuxGround(
        modifier = modifier
            .fillMaxSize()
            .testTag(TestTags.SCREEN_CHAT),
    ) {
        Scaffold(
            containerColor = Color.Transparent,
            contentColor = colors.ink,
            topBar = {
                AmuxTopBar(
                    title = title,
                    onNavigate = onBack,
                    navigationLabel = backLabel,
                    navigationModifier = Modifier.testTag(TestTags.NAV_BACK),
                )
            },
        ) { innerPadding ->
            Column(
                modifier = Modifier
                    .fillMaxSize()
                    .padding(innerPadding)
                    .padding(start = Space.margin, end = Space.margin, top = Space.l),
            ) {
                if (failure == null) {
                    val opening = stringResource(R.string.chat_opening)
                    Row(
                        modifier = Modifier
                            .semantics(mergeDescendants = true) {}
                            .testTag(ChatScreenTags.OPENING),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(Space.s + Space.xxs),
                    ) {
                        AmuxStateMark(state = RowState.Working)
                        Text(text = opening, style = typography.bodyEmphasis, color = colors.ink)
                    }
                } else {
                    Column(
                        modifier = Modifier
                            .semantics(mergeDescendants = true) {}
                            .testTag(ChatScreenTags.NOT_OPENED),
                        verticalArrangement = Arrangement.spacedBy(Space.s),
                    ) {
                        Text(
                            text = stringResource(R.string.chat_not_opened_title),
                            style = typography.screenTitle,
                            color = colors.ink,
                            modifier = Modifier.semantics { heading() },
                        )
                        if (failure.isNotEmpty()) {
                            Text(text = failure, style = typography.detail, color = colors.removed)
                        }
                    }
                }
            }
        }
    }
}

private fun isNearTranscriptBottom(listState: LazyListState): Boolean {
    val info = listState.layoutInfo
    val total = info.totalItemsCount
    if (total == 0) return true
    val lastVisible = info.visibleItemsInfo.lastOrNull() ?: return true
    if (lastVisible.index < total - 1) return false
    val overflow = (lastVisible.offset + lastVisible.size) - info.viewportEndOffset
    return overflow <= 24
}

/** How far above the feed's bottom the grip sits: the lower third, near the thumb, clear of the jump button. */
private val GripLift = 112.dp

/**
 * Whether the grip shows: the page holds something live, a background job,
 * a subagent at work, or changes.
 */
private fun gripShown(state: ChatScreenState): Boolean =
    !state.overview?.jobs.isNullOrEmpty() || state.changes != null ||
        state.family?.children.orEmpty().any { it.attention == Attention.WORKING } == true
