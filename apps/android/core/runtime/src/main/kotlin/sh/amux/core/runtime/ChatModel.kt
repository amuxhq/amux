package sh.amux.core.runtime

import java.io.File
import java.io.IOException
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Deferred
import kotlinx.coroutines.DisposableHandle
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.async
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import sh.amux.uiview.AttachmentView
import sh.amux.appvalues.ActOutcome
import sh.amux.uistate.ActivityKind
import sh.amux.uiview.AskCard
import sh.amux.uiview.AskDraft
import sh.amux.uiview.AskEvent
import sh.amux.uiview.AskSpec
import sh.amux.uiview.AskTransition
import sh.amux.wire.BlobRef
import sh.amux.wire.ByteKey
import sh.amux.uiview.CardState
import sh.amux.wire.ChangeTotals
import sh.amux.uiview.ChatAgents
import sh.amux.appvalues.ChatDelta
import sh.amux.appvalues.ChatFrame
import sh.amux.uiview.ClientCommand
import sh.amux.uiview.CommandMatch
import sh.amux.appvalues.CommandOutcome
import sh.amux.uiview.CommandView
import sh.amux.uiview.Comparison
import sh.amux.uistate.Composer
import sh.amux.appvalues.Draft
import sh.amux.appvalues.DraftAttachment
import sh.amux.appvalues.DraftPart
import sh.amux.uiview.FileLink
import sh.amux.uiview.FilePage
import sh.amux.uiview.FormField
import sh.amux.uiview.FormProblem
import sh.amux.uiview.FormValue
import sh.amux.uiview.GroupState
import sh.amux.uiview.LiveRow
import sh.amux.uistate.InputState
import sh.amux.appvalues.KeysMoved
import sh.amux.wire.Kind
import sh.amux.uiview.Lands
import sh.amux.uiview.OpenedAgent
import sh.amux.uiview.Overview
import sh.amux.appvalues.PageOutcome
import sh.amux.uiview.QuestionResponse
import sh.amux.uiview.QueuedRow
import sh.amux.uiview.RefusedPrompt
import sh.amux.appvalues.ReviewChange
import sh.amux.uiview.ReviewChip
import sh.amux.uiview.ReviewPage
import sh.amux.uiview.Row
import sh.amux.uiview.RowKind
import sh.amux.uiview.Run
import sh.amux.uiview.SentPrompt
import sh.amux.appvalues.SendOutcome
import sh.amux.uiview.SentReviewRef
import sh.amux.uiview.Segment
import sh.amux.uiview.SettingChange
import sh.amux.uiview.SettingsView
import sh.amux.uiview.Splice
import sh.amux.uiview.SubagentGroup
import sh.amux.words.AskReducer
import sh.amux.words.ChatWords
import sh.amux.words.ChatNotices
import sh.amux.words.EMPTY_GROUP_STATE
import sh.amux.words.EMPTY_DRAFT
import sh.amux.words.attachments
import sh.amux.words.blob
import sh.amux.words.draftOf
import sh.amux.words.inserting
import sh.amux.words.isBlank
import sh.amux.words.joined
import sh.amux.words.without
import sh.amux.words.words
import sh.amux.appvalues.FirstTrouble

/**
 * Stateless view-helper bridge used by [ChatModel].
 *
 * Defaults to [NativeChatBridge] (the real Rust library via JNI); tests or
 * host previews without JNI loaded may pass a lightweight stand-in.
 */
interface ChatBridge : AskReducer {
    fun commandMatches(commands: List<CommandView>, draft: String): List<CommandMatch>
    fun pastesAsAttachment(text: String): Boolean
    /** [draft] with [words] quoted at its end, as every client quotes a reply. */
    fun quoteReply(draft: String, words: String): String = Bridge.quoteReply(draft, words)
    fun formProblems(fields: List<FormField>, values: List<FormValue>): List<FormProblem>?
    override fun init(spec: AskSpec, kept: AskDraft?, fallback: AskTransition?): AskTransition =
        NativeChatBridge.init(spec, kept, fallback)
    override fun reduce(
        spec: AskSpec,
        draft: AskDraft,
        event: AskEvent,
        fallback: AskTransition?,
    ): AskTransition =
        NativeChatBridge.reduce(spec, draft, event, fallback)
}

/** Production [ChatBridge] backed by [Bridge] / UniFFI. */
object NativeChatBridge : ChatBridge {
    override fun commandMatches(commands: List<CommandView>, draft: String): List<CommandMatch> =
        runCatching { Bridge.commandMatches(commands = commands, draft = draft) }.getOrDefault(emptyList())

    override fun pastesAsAttachment(text: String): Boolean =
        runCatching { Bridge.pastesAsAttachment(text) }.getOrDefault(false)

    override fun formProblems(fields: List<FormField>, values: List<FormValue>): List<FormProblem>? =
        runCatching { Bridge.formProblems(fields = fields, values = values) }.getOrNull()

    override fun init(spec: AskSpec, kept: AskDraft?, fallback: AskTransition?): AskTransition =
        runCatching { Bridge.askInit(spec = spec, kept = kept, preselectRecommended = false) }
            .getOrElse { fallbackTransition(spec.key, kept, fallback) }

    override fun reduce(
        spec: AskSpec,
        draft: AskDraft,
        event: AskEvent,
        fallback: AskTransition?,
    ): AskTransition =
        runCatching { Bridge.askReduce(spec = spec, draft = draft, event = event) }
            .getOrElse { fallbackTransition(spec.key, draft, fallback) }

    private fun fallbackTransition(
        askKey: String,
        draft: AskDraft?,
        previous: AskTransition?,
    ): AskTransition {
        if (previous != null && previous.draft.askKey == askKey) {
            return AskTransition(draft = draft ?: previous.draft, view = previous.view, submit = null)
        }
        val keptDraft = draft ?: AskDraft(
            askKey = askKey,
            mode = sh.amux.uiview.AskMode.NORMAL,
            note = "",
            reply = "",
            planAutoAccept = false,
            grantForSession = false,
            linkOpened = false,
            step = 0u,
            reviewing = false,
            questions = emptyList(),
            formValues = emptyList(),
            formTouched = emptyList(),
            formSubmitAttempted = false,
        )
        return AskTransition(
            draft = keptDraft,
            view = sh.amux.uiview.AskViewState(
                mode = keptDraft.mode,
                canSendReply = false,
                access = null,
                denyNote = null,
                form = null,
                link = null,
                permission = null,
                plan = null,
                questions = null,
            ),
            submit = null,
        )
    }
}

/** What a client command asked the chat screen to open. */
sealed interface ChatAsk {
    data class Settings(val command: ClientCommand? = null) : ChatAsk
    data object Rename : ChatAsk
}

/** Status of requesting older rows at the top of the transcript. */
sealed interface ChatPaging {
    data object Idle : ChatPaging
    data object Fetching : ChatPaging

    /** Older history is held only by the agent's host, which cannot be reached. */
    data object Unreachable : ChatPaging

    data class Failed(val reason: String) : ChatPaging
}

/** A review sent into the chat, as its chip names it, for opening its round. */
data class SentRound(
    val sent: SentReviewRef,
    /** What the agent read, shown when its host no longer holds the round. */
    val text: String,
)

/** Observable state of one row cell, keyed by row id. */
data class RowCellState(
    val id: String,
    val row: Row? = null,
    val revision: Int = 0,
    val attachmentRevision: Int = 0,
    val openedAgent: OpenedAgent? = null,
    val groupState: GroupState? = null,
)

/**
 * One row of the transcript, held by its key.
 *
 * Collecting [state] (or [rowFlow]) observes only this row and any fleet
 * subagent/group standing stamped on it, so updating one row recomposes only
 * that cell.
 */
class RowCell internal constructor(
    val id: String,
    initialRow: Row?,
    initialRevision: Int,
    initialOpenedAgent: OpenedAgent? = null,
    initialGroupState: GroupState? = null,
) {
    private val _row = MutableStateFlow(initialRow)
    val rowFlow: StateFlow<Row?> = _row.asStateFlow()

    private val _state = MutableStateFlow(
        RowCellState(
            id = id,
            row = initialRow,
            revision = initialRevision,
            attachmentRevision = 0,
            openedAgent = initialOpenedAgent,
            groupState = initialGroupState,
        ),
    )
    val state: StateFlow<RowCellState> = _state.asStateFlow()

    val row: Row? get() = _row.value
    val revision: Int get() = _state.value.revision
    val attachmentRevision: Int get() = _state.value.attachmentRevision
    val openedAgent: OpenedAgent? get() = _state.value.openedAgent
    val groupState: GroupState? get() = _state.value.groupState

    internal fun updateRow(
        row: Row,
        revision: Int,
        openedAgent: OpenedAgent?,
        groupState: GroupState?,
    ) {
        _row.value = row
        _state.value = _state.value.copy(
            row = row,
            revision = revision,
            openedAgent = openedAgent,
            groupState = groupState,
        )
    }

    internal fun bumpRevision(revision: Int) {
        _state.value = _state.value.copy(revision = revision)
    }

    internal fun bumpAttachmentRevision() {
        _state.value = _state.value.copy(attachmentRevision = _state.value.attachmentRevision + 1)
    }

    internal fun updateStanding(
        openedAgent: OpenedAgent?,
        groupState: GroupState?,
        revision: Int,
    ) {
        _state.value = _state.value.copy(
            openedAgent = openedAgent,
            groupState = groupState,
            revision = revision,
        )
    }
}

/** Observable state of an open chat screen. */
data class ChatUiState(
    val keys: List<String> = emptyList(),
    val sequence: Int = 0,
    val revision: Int = 0,
    val empty: Boolean = true,
    val heldCount: Int = 0,
    val frame: ChatFrame? = null,
    val ask: AskCard? = null,
    val overview: Overview? = null,
    val settings: SettingsView? = null,
    val openedAgents: Map<ByteKey, OpenedAgent> = emptyMap(),
    val liveSubagents: GroupState = EMPTY_GROUP_STATE,
    /**
     * The row carrying the live mark while the agent works; with none, its
     * activity takes a line of its own under the rows.
     */
    val live: LiveRow? = null,
    val groupStates: Map<String, GroupState> = emptyMap(),
    val expanded: Set<String> = emptySet(),
    val paging: ChatPaging = ChatPaging.Idle,
    val loadingHint: Boolean = false,
    val following: Boolean = true,
    val toNewest: Int = 0,
    /** The draft: its words with each attachment where it was put among them. */
    val message: Draft = EMPTY_DRAFT,
    /** Bumped each time a reply quoting the chat lands in the draft, for the composer to take the keyboard. */
    val replied: Int = 0,
    val uploading: Int = 0,
    val sending: Boolean = false,
    val notice: String? = null,
    val comparison: Comparison = Comparison.UNCOMMITTED,
    val overviewChangesComparison: Comparison? = null,
    val overviewChangesLoading: Boolean = false,
    val overviewChangesError: String? = null,
    val asks: ChatAsk? = null,
    val openedAttachment: File? = null,
    val dictation: DictationState = DictationState(),
    val slashMatches: List<CommandMatch> = emptyList(),
    /** What the running activity is working on, from its row, or null. */
    val activitySubject: String? = null,
    /** The bytes of the draft's images that this phone holds, by blob hash. */
    val draftImages: Map<ByteKey, ByteArray> = emptyMap(),
    /**
     * How many edits [ChatModel.compose] has taken from the composer. Each
     * one publishes, even when it leaves [message] as it was, so the composer
     * can tell which of its edits [message] answers.
     */
    val draftEdits: Int = 0,
    /**
     * A new agent's first message, drawn as sent while the agent is made
     * and until the chat draws a row of its own.
     */
    val starting: SentPrompt? = null,
    /**
     * The composer's chip while the agent's review holds drafts: "Review ·
     * 3 comments". From the agent's row, so it shows on every client of the
     * agent, and the next send carries the drafts. Its ✕ discards them, once
     * the person confirms; there is no sending without them.
     */
    val reviewChip: ReviewChip? = null,
    /** The round of a review sent into the chat, opened from its chip; the screen raises it. */
    val roundOpened: SentRound? = null,
) {
    val arrivalsHeld: Boolean
        get() = frame?.arrivalsHeld == true

    val newActivity: Boolean
        get() = !following && arrivalsHeld

    /** The draft's words alone. */
    val draft: String
        get() = message.words

    /** The draft's attachments, in order. */
    val attachments: List<DraftAttachment>
        get() = message.attachments

    val hasDraft: Boolean
        get() = !message.isBlank

    /** Something to send: the draft, or the review's drafts under the chip, which go with or without words. */
    val hasMessage: Boolean
        get() = hasDraft || reviewChip != null

    val canSend: Boolean
        get() = frame != null &&
            !sending &&
            uploading == 0 &&
            hasMessage &&
            frame.composer.mode == Composer.Send &&
            frame.caughtUp

    val canResume: Boolean
        get() = frame != null &&
            !sending &&
            uploading == 0 &&
            frame.composer.mode == Composer.Resume

    /**
     * Whether the composer takes words: a provider subagent's chat, and one
     * its program cannot reopen, have nowhere to type, so a selection in
     * them offers no Reply.
     */
    val takesReplies: Boolean
        get() = frame != null && frame.composer.mode !is Composer.Native && frame.composer.mode != Composer.Ended

    val landingInFeed: List<SentPrompt>
        get() {
            val underway = frame?.underway.orEmpty().filter { it.lands == Lands.FEED }
            return if (starting != null && keys.isEmpty()) listOf(starting) + underway else underway
        }

    val landingInQueue: List<SentPrompt>
        get() = frame?.underway.orEmpty().filter { it.lands == Lands.QUEUE }

    val base: String?
        get() = frame?.git?.baseBranch

    val comparisons: List<Comparison>
        get() = if (base == null) {
            listOf(Comparison.UNCOMMITTED)
        } else {
            listOf(Comparison.UNCOMMITTED, Comparison.ON_BRANCH)
        }

    val changes: ChangeTotals?
        get() {
            val totals = when (comparison) {
                Comparison.UNCOMMITTED -> frame?.git?.uncommitted
                Comparison.ON_BRANCH -> frame?.git?.onBranch
            }
            return totals?.takeIf { it.files > 0u || it.added + it.removed > 0u }
        }
}

/**
 * One open chat as the Android client holds it.
 *
 * Holds the chat's feed: the ids of the rows that draw, oldest first, moved
 * by the runtime's splices, and one keyed [RowCell] per row so a change to
 * one item recomposes only that cell. Manages following/history, top-edge
 * paging, daemon-backed draft persistence, attachment validation, paste-as-
 * attachment, slash-command autocomplete and client commands, ask unsent state,
 * overview changed-file listings, and in-progress diff reviews.
 *
 * [scope] must run on the main thread, where the model's state is read and
 * written. The model's work runs in a scope of its own on the same thread,
 * cancelled by [close] or with [scope], so sends, uploads and listings stop
 * with the chat.
 */
class ChatModel(
    source: ChatSource = Unopened,
    scope: CoroutineScope,
    private val bridge: ChatBridge = NativeChatBridge,
    private val attachmentDir: File = File(System.getProperty("java.io.tmpdir", "/tmp"), "amux-attachments"),
    loadingHintAfterMs: Long = LOADING_HINT_DELAY_MS,
    blobCacheMaxBytes: Long = DEFAULT_BLOB_CACHE_BYTES,
    private val ioDispatcher: CoroutineDispatcher = Dispatchers.IO,
) {
    /** The chat the model reads and acts on; [Unopened] until [connect] hands it one. */
    var source: ChatSource = source
        private set

    private val work: Job = SupervisorJob()

    // Cancelled with the scope it was given, without being its child: a child
    // job stays active until completed, which would hold that scope open.
    private val cancelledWithParent: DisposableHandle? =
        scope.coroutineContext[Job]?.invokeOnCompletion { work.cancel() }

    // Initialised from the constructor's scope, which it shadows from here on.
    private val scope: CoroutineScope = CoroutineScope(scope.coroutineContext + work)

    private val mutableKeys = mutableListOf<String>()
    private var publishedKeys: List<String> = emptyList()
    private val places = mutableMapOf<String, Int>()
    private val cells = mutableMapOf<String, RowCell>()

    private var sequence: Int = 0
    private var revision: Int = 0
    private var empty: Boolean = true
    private var heldCount: Int = 0

    private var frame: ChatFrame? = null
    private var ask: AskCard? = null
    private var overview: Overview? = null
    private var overviewChangesComparison: Comparison? = null
    private var overviewChangesLoading: Boolean = false
    private var overviewChangesError: String? = null
    private var settings: SettingsView? = null
    private var openedAgents: Map<ByteKey, OpenedAgent> = emptyMap()
    private var liveSubagents: GroupState = EMPTY_GROUP_STATE
    private var live: LiveRow? = null
    private var groupStates: Map<String, GroupState> = emptyMap()
    private val expanded = mutableSetOf<String>()
    private var publishedExpanded: Set<String> = emptySet()

    private var paging: ChatPaging = ChatPaging.Idle
    private var loadingHint: Boolean = false
    private var following: Boolean = true
    private var toNewest: Int = 0

    private var message: Draft = EMPTY_DRAFT
    private val draftText: String get() = message.words
    private var uploading: Int = 0
    /**
     * The bytes of the attachments put in the draft and not stored yet, by
     * hash: what shows them until the agent's host can.
     */
    private val storing = mutableMapOf<ByteKey, ByteArray>()

    /** A new agent's first message while it is drawn as sent; see [starts]. */
    private var starting: SentPrompt? = null

    /** The bytes of that message's photos and files, which its host may not hold yet. */
    private var started: Map<ByteKey, ByteArray> = emptyMap()

    /**
     * The hashes of files that could not be stored, so left the draft. The
     * field can hand one back after that, from a keystroke it read before it
     * heard or from an undo; it never goes back in, so nothing is sent
     * naming a file the host does not hold. Attaching the file again
     * clears it.
     */
    private val unstored = mutableSetOf<ByteKey>()
    /** The newest store on its way, which ends after those before it. */
    private var lastStore: Job? = null
    private var sending: Boolean = false
    private var notice: String? = null
    private var comparison: Comparison = Comparison.UNCOMMITTED
    private var asks: ChatAsk? = null
    private var openedAttachment: File? = null
    private var openingBlob: BlobRef? = null
    private var savingAttachment: Job? = null
    private var dictation: DictationState = DictationState()
    private var slashMatches: List<CommandMatch> = emptyList()

    private var askKept: Pair<String, AskDraft>? = null

    private data class Listed(val comparison: Comparison, val totals: ChangeTotals?)
    private var overviewShown: Boolean = false
    private var listed: Listed? = null
    private var listingGeneration: Long = 0L
    var listingJob: Job? = null
        private set

    /**
     * The agent's review page while it is open on the chat: the review read
     * and written at the agent's host, which every client of the agent sees.
     */
    var reviewPage: ReviewSession? = null
        private set

    /**
     * The chip a send carried the review's drafts under, held back until the
     * agent's row says something new of them: the host marks the drafts sent
     * as it accepts the message, and the chip would otherwise offer them
     * again for the moment before the row says so.
     */
    private var sentChip: ReviewChip? = null
    private var roundOpened: SentRound? = null

    private var loadingHintJob: Job? = null
    private val blobCache = BlobLruCache(maxBytes = blobCacheMaxBytes)

    private var draftEdits = 0
    /** The draft as dictation began on it, which what is heard goes after. */
    private var dictationBase: Draft = EMPTY_DRAFT
    private var activityKey: String? = null
    private var activitySubject: String? = null

    internal val blobCacheBytes: Long
        get() = blobCache.totalBytes

    /**
     * Called each time the draft or attachments change so drafts persist with
     * the local daemon. Cleared automatically if the agent ends/is deleted.
     */
    var keeping: ((Draft) -> Unit)? = null

    private val _state = MutableStateFlow(ChatUiState())
    val state: StateFlow<ChatUiState> = _state.asStateFlow()

    val snapshot: ChatUiState get() = _state.value
    val keys: List<String> get() = _state.value.keys
    val ids: List<String> get() = _state.value.keys
    val currentFrame: ChatFrame? get() = frame
    val currentAsk: AskCard? get() = ask
    val currentOverview: Overview? get() = overview
    val currentSettings: SettingsView? get() = settings
    val draft: String get() = draftText
    val attachments: List<DraftAttachment> get() = message.attachments
    /** The draft as it is sent: each attachment at its place among the words. */
    val composed: Draft get() = message
    val isFollowing: Boolean get() = following
    val arrivalsHeld: Boolean get() = _state.value.arrivalsHeld
    val newActivity: Boolean get() = _state.value.newActivity
    val canSend: Boolean get() = _state.value.canSend
    val canResume: Boolean get() = _state.value.canResume
    val hasDraft: Boolean get() = _state.value.hasDraft
    val reviewChip: ReviewChip? get() = _state.value.reviewChip

    init {
        open(this.source.opening())
        if (mutableKeys.isEmpty() && loadingHintAfterMs >= 0L) {
            waitForRows(loadingHintAfterMs)
        }
    }

    private fun open(opening: ChatDelta) {
        val openingKeys = opening.keys
        if (openingKeys is KeysMoved.Reload) {
            holdKeys(openingKeys.v1)
        }
        fill(opening.rows)
        if (opening.frame?.ended == null) {
            source.keptDraft()?.takeIf { message.isBlank }?.let { restoreWithoutSaving(it) }
            keeping = { draft -> source.keep(draft) }
        }
        show(opening)
        recomputeSlashMatches()
        publish()
    }

    /**
     * The chat opened, for a model made before it could be: the model reads
     * its opening and acts on it from now on.
     */
    fun connect(chat: ChatSource) {
        source = chat
        open(chat.opening())
    }

    /**
     * Opens the chat of an agent still being made on its first message,
     * drawn as sent, with the bytes of its photos and files; nothing else
     * draws until [connect].
     */
    fun starts(prompt: SentPrompt?, files: Map<ByteKey, ByteArray> = emptyMap()) {
        starting = prompt
        started = files
        loadingHint = false
        loadingHintJob?.cancel()
        loadingHintJob = null
        publish()
    }

    /**
     * The agent was made, its first message having not plainly reached it,
     * so the message waits in the composer instead; or it was not made.
     */
    fun startEnded() {
        starting = null
        publish()
    }

    /** The chat could not be opened; the screen says why. */
    fun failedToOpen(why: String) {
        notice = why
        publish()
    }

    /** Stops draft persistence (e.g. when the agent has been deleted). */
    fun stopKeepingDraft() {
        keeping = null
    }

    /** Stops everything this model started: sends, uploads, listings and timers. */
    fun close() {
        loadingHintJob = null
        listingGeneration += 1
        listingJob = null
        savingAttachment = null
        cancelledWithParent?.dispose()
        work.cancel()
    }

    // --- Reading & Deltas --------------------------------------------------

    /**
     * Applies one incremental [ChatDelta] from the runtime or a scripted source.
     */
    fun apply(delta: ChatDelta) {
        when (val moved = delta.keys) {
            is KeysMoved.Reload -> swap(moved.v1)
            is KeysMoved.Splices -> splice(moved.v1)
            null -> Unit
        }
        fill(delta.rows)
        show(delta)
        delta.review?.let { page -> reviewPage?.apply(page) }
        if (delta.rows.isNotEmpty()) {
            openIfLanded()
        }
        recomputeSlashMatches()
        publish()
    }

    /**
     * Reads the current [Row] for [id] without caching a missing-row cell for
     * keys that are not yet in the held window.
     */
    fun rowOrNull(id: String): Row? {
        cells[id]?.row?.let { return it }
        if (id !in places) {
            return source.rowsFor(listOf(id)).firstOrNull()
        }
        return cell(id).row
    }

    /** The keyed [RowCell] for [id], reading its [Row] from [source] lazily on first draw. */
    fun cell(id: String): RowCell {
        cells[id]?.let { existing ->
            if (existing.row != null || id !in places) {
                return existing
            }
            val row = source.rowsFor(listOf(id)).firstOrNull()
            if (row != null) {
                existing.updateRow(
                    row = row,
                    revision = revision,
                    openedAgent = openedBy(row),
                    groupState = row.group?.let(::stateOf),
                )
            }
            return existing
        }
        val row = source.rowsFor(listOf(id)).firstOrNull()
        val cell = RowCell(
            id = id,
            initialRow = row,
            initialRevision = revision,
            initialOpenedAgent = row?.let(::openedBy),
            initialGroupState = row?.group?.let(::stateOf),
        )
        if (row != null || id in places) {
            cells[id] = cell
        }
        return cell
    }

    /** Revision at which a drawn row was last updated; 0 for rows never drawn. */
    fun revisionOf(id: String): Int = cells[id]?.revision ?: 0

    /** Cached row for [id] without triggering a synchronous fetch. */
    fun peekRow(id: String): Row? = cells[id]?.row

    /** The row drawn above [id], for inter-row spacing without observing it. */
    fun rowAbove(id: String): Row? {
        val above = places[id]?.let { mutableKeys.getOrNull(it - 1) } ?: return null
        return cells[above]?.row ?: cell(above).row
    }

    /** The row drawn below [id], for whether the rail runs on. */
    fun rowBelow(id: String): Row? {
        val below = places[id]?.let { mutableKeys.getOrNull(it + 1) } ?: return null
        return cells[below]?.row ?: cell(below).row
    }

    /** Opens or closes a row's own detail. */
    fun toggle(id: String) {
        if (!expanded.add(id)) {
            expanded.remove(id)
        }
        publishedExpanded = expanded.toSet()
        val cell = cells[id]
        if (cell != null) {
            revision += 1
            cell.bumpRevision(revision)
        }
        publish()
    }

    fun isExpanded(id: String): Boolean = id in expanded

    fun toggleRun(run: Run) {
        source.toggleRun(run.last)
    }

    fun toggleRun(memberKey: String) {
        source.toggleRun(memberKey)
    }

    fun openedBy(row: Row): OpenedAgent? = row.opens?.let { openedAgents[it] }

    fun stateOf(group: SubagentGroup): GroupState? = groupStates[group.first]

    fun toggleGroup(group: SubagentGroup) {
        source.toggleGroup(group.first)
    }

    fun toggleGroup(memberKey: String) {
        source.toggleGroup(memberKey)
    }

    /**
     * Opens or closes a finished turn by its id, from its line. The reader is
     * reading that turn now, not following the newest row: its work goes in
     * under the line, which stays where it is on screen, rather than the
     * feed scrolling to keep the newest row in view.
     */
    fun toggleTurn(turn: Long) {
        setFollowing(false)
        source.toggleTurn(turn.toULong())
        publish()
    }

    // --- Blobs & Attachment Preview ----------------------------------------

    /** Cached or runtime-held attachment bytes for [hash]. */
    fun blob(hash: ByteKey): ByteArray? {
        storing[hash]?.let { return it }
        started[hash]?.let { return it }
        blobCache.get(hash)?.let { return it }
        val loaded = source.blob(hash) ?: return null
        blobCache.put(hash, loaded)
        return loaded
    }

    fun bytesOf(blob: BlobRef): ByteArray? = blob(blob.hash)

    fun fetchFailed(blob: BlobRef): Boolean = source.blobFailed(blob.hash)

    fun fetchBlob(hash: ByteKey) {
        source.fetchBlob(hash)
    }

    /**
     * Opens an attachment as a file in [attachmentDir] as soon as its bytes
     * are available, retrying a previously failed fetch.
     */
    fun openAttachment(blob: BlobRef) {
        if (source.blobFailed(blob.hash)) {
            source.fetchBlob(blob.hash)
        }
        openingBlob = blob
        openIfLanded()
        publish()
    }

    fun clearOpenedAttachment() {
        openedAttachment = null
        openingBlob = null
        savingAttachment?.cancel()
        savingAttachment = null
        publish()
    }

    private fun openIfLanded() {
        val target = openingBlob ?: return
        val data = blob(target.hash)
        if (data != null) {
            openingBlob = null
            savingAttachment?.cancel()
            // An attachment runs to 64 MB, too much to write on the main thread.
            savingAttachment = scope.launch {
                val saved = withContext(ioDispatcher) { saveAttachmentFile(data, target) }
                savingAttachment = null
                openedAttachment = saved
                publish()
            }
        } else if (source.blobFailed(target.hash)) {
            openingBlob = null
        }
    }

    private fun saveAttachmentFile(data: ByteArray, blob: BlobRef): File? {
        val hex = blob.hash.toString()
        val folder = File(attachmentDir, hex)
        val lastComponent = blob.name.split('/', '\\').lastOrNull().orEmpty()
        val safeName = lastComponent.dropWhile { it == '.' }.ifEmpty { "attachment" }
        val file = File(folder, safeName)
        return try {
            folder.mkdirs()
            file.writeBytes(data)
            file
        } catch (_: IOException) {
            null
        } catch (_: SecurityException) {
            null
        }
    }

    // --- Windowed Keys & Scrolling -----------------------------------------

    /** A feed's rows moved in the middle: each splice, top first, replaces the rows it removes after its anchor with the rows it inserts. */
    private fun splice(splices: List<Splice>) {
        val keys = mutableKeys.toMutableList()
        for (splice in splices) {
            val at = splice.after?.let { after -> keys.indexOf(after).takeIf { it >= 0 }?.plus(1) } ?: 0
            val removed = splice.removed.toSet()
            var end = at
            while (end < keys.size && keys[end] in removed) end += 1
            keys.subList(at, end).clear()
            keys.addAll(at, splice.inserted)
        }
        holdKeys(keys)
        cells.keys.retainAll(places.keys)
        if (splices.any { it.inserted.isNotEmpty() }) {
            loadingHint = false
            loadingHintJob?.cancel()
            loadingHintJob = null
        }
    }

    private fun swap(newKeys: List<String>) {
        holdKeys(newKeys)
        cells.keys.retainAll(places.keys)
        loadingHint = false
        loadingHintJob?.cancel()
        loadingHintJob = null
        setFollowing(true)
        toNewest += 1
    }

    private fun setFollowing(value: Boolean) {
        if (following == value) return
        following = value
        source.follow(value)
    }

    private fun holdKeys(newKeys: List<String>) {
        mutableKeys.clear()
        mutableKeys.addAll(newKeys)
        publishedKeys = mutableKeys.toList()
        places.clear()
        for ((index, key) in newKeys.withIndex()) {
            places[key] = index
        }
        sequenceChanged()
    }

    private fun sequenceChanged() {
        sequence += 1
        heldCount = mutableKeys.size
        empty = mutableKeys.isEmpty()
    }

    /**
     * Holds the rows a delta carries: every row new to this model and every
     * held row whose content moved, so drawing a row never asks the runtime
     * for it.
     */
    private fun fill(rows: List<Row>) {
        val next = revision + 1
        var moved = false
        for (row in rows) {
            if (row.id !in places) continue
            val cell = cells[row.id]
            if (cell == null) {
                cells[row.id] = RowCell(
                    id = row.id,
                    initialRow = row,
                    initialRevision = next,
                    initialOpenedAgent = openedBy(row),
                    initialGroupState = row.group?.let(::stateOf),
                )
                moved = true
                continue
            }
            if (cell.row == row) {
                if (row.holdsAttachment) {
                    cell.bumpAttachmentRevision()
                }
                continue
            }
            cell.updateRow(
                row = row,
                revision = next,
                openedAgent = openedBy(row),
                groupState = row.group?.let(::stateOf),
            )
            moved = true
        }
        if (moved) {
            revision = next
        }
    }

    private fun show(delta: ChatDelta) {
        val before = frame
        delta.frame?.let { incoming ->
            val cleaned = if (incoming.refused.isNotEmpty()) {
                incoming.refused.forEach(::takeBack)
                incoming.copy(refused = emptyList())
            } else {
                incoming
            }
            if (cleaned.ended != null) {
                keeping = null
            }
            frame = cleaned
            if (sentChip != null && cleaned.reviewChip != sentChip) sentChip = null
        }
        delta.live?.let { moved -> live = moved.row }
        delta.ask?.let { moved ->
            ask = moved.card
            if (askKept != null && askKept?.first != ask?.key) {
                askKept = null
            }
        }
        delta.overview?.let { incomingOverview ->
            val keepChanges = overview?.changes?.takeIf {
                overviewChangesComparison == comparison &&
                    listed == Listed(comparison = comparison, totals = totals(comparison))
            }
            overview = if (keepChanges != null) {
                incomingOverview.copy(changes = keepChanges)
            } else if (
                incomingOverview.changes != null &&
                !overviewChangesLoading &&
                overviewChangesError == null &&
                listingGeneration == 0L
            ) {
                overviewChangesComparison = comparison
                incomingOverview
            } else {
                overviewChangesComparison = null
                incomingOverview.copy(changes = null)
            }
        }
        delta.settings?.let { settings = it }
        delta.agents?.let { holdAgents(it) }
        if (frame?.git != before?.git) {
            listChangedFiles()
        }
    }

    private fun holdAgents(agents: ChatAgents) {
        if (agents.live != liveSubagents) {
            liveSubagents = agents.live
        }
        val nextOpened = LinkedHashMap<ByteKey, OpenedAgent>(agents.agents.size)
        for (entry in agents.agents) {
            nextOpened.putIfAbsent(entry.agent.agent, entry)
        }
        val nextGroups = LinkedHashMap<String, GroupState>(agents.groups.size)
        for (entry in agents.groups) {
            nextGroups.putIfAbsent(entry.first, entry.state)
        }
        if (nextOpened == openedAgents && nextGroups == groupStates) return
        openedAgents = nextOpened
        groupStates = nextGroups
        val next = revision + 1
        var moved = false
        for (cell in cells.values) {
            val row = cell.row ?: continue
            if (row.opens != null || row.group != null) {
                cell.updateStanding(
                    openedAgent = row.opens?.let { openedAgents[it] },
                    groupState = row.group?.let { groupStates[it.first] },
                    revision = next,
                )
                moved = true
            }
        }
        if (moved) {
            revision = next
        }
    }

    private fun waitForRows(delayMs: Long) {
        if (delayMs == 0L) {
            loadingHint = true
            publish()
            return
        }
        loadingHintJob?.cancel()
        loadingHintJob = scope.launch {
            delay(delayMs)
            if (mutableKeys.isEmpty() && starting == null) {
                loadingHint = true
                publish()
            }
        }
    }

    /** Tells the model whether the reader is at the newest row or scrolled into history. */
    fun reading(atNewest: Boolean) {
        setFollowing(atNewest)
        publish()
    }

    /** Takes the reader back to the newest row and resumes following. */
    fun jumpToNewest() {
        setFollowing(true)
        toNewest += 1
        publish()
    }

    /**
     * Requests older history when the reader nears the top of the held
     * feed. How much a page holds is the runtime's rule.
     *
     * Returns the paging [Job] so callers or tests can await completion, or
     * `null` when no page was requested.
     */
    fun reachedTop(): Job? {
        if (frame?.hasOlder != true || paging == ChatPaging.Fetching) return null
        paging = ChatPaging.Fetching
        publish()
        return scope.launch {
            val outcome = source.pageOlder()
            paging = when (outcome) {
                is PageOutcome.Arrived -> ChatPaging.Idle
                PageOutcome.OriginUnreachable -> ChatPaging.Unreachable
                is PageOutcome.Failed -> ChatPaging.Failed(outcome.v1)
                null -> ChatPaging.Failed(ChatNotices.PAGING_CLOSED)
            }
            publish()
        }
    }

    // --- Changes & Overview ------------------------------------------------

    private fun totals(forComparison: Comparison): ChangeTotals? = when (forComparison) {
        Comparison.UNCOMMITTED -> frame?.git?.uncommitted
        Comparison.ON_BRANCH -> frame?.git?.onBranch
    }

    fun compare(comparison: Comparison) {
        if (this.comparison == comparison) return
        this.comparison = comparison
        overviewChangesError = null
        if (overviewShown) {
            listChangedFiles()
        } else {
            listingGeneration += 1
            listingJob?.cancel()
            listingJob = null
            overviewChangesLoading = false
        }
        publish()
    }

    /** Called when the overview sheet opens or closes. */
    fun showOverview(shown: Boolean) {
        overviewShown = shown
        if (shown) {
            listed = null
            overviewChangesError = null
            listChangedFiles()
        } else {
            listingGeneration += 1
            listingJob?.cancel()
            listingJob = null
            if (overviewChangesLoading) {
                overviewChangesLoading = false
                publish()
            }
        }
    }

    /** Retries loading the changed-file list for the active comparison. */
    fun retryChangedFiles() {
        listed = null
        overviewChangesError = null
        listChangedFiles()
        publish()
    }

    /** Explicitly fetches the [Overview] (with changed files) for [comparison]. */
    fun openOverview(comparison: Comparison = this.comparison): Deferred<Result<Overview>> {
        val gen = ++listingGeneration
        listingJob?.cancel()
        if (this.comparison == comparison) {
            overviewChangesLoading = true
            overviewChangesError = null
            publish()
        }
        val deferred = scope.async {
            val result = source.openOverview(comparison)
            if (gen == listingGeneration && this@ChatModel.comparison == comparison) {
                overviewChangesLoading = false
                result.fold(
                    onSuccess = { fetched ->
                        overview = fetched
                        overviewChangesComparison = comparison
                        overviewChangesError = null
                    },
                    onFailure = { failure ->
                        listed = null
                        overviewChangesError = failure.failureDescription
                    },
                )
                publish()
            }
            result
        }
        listingJob = deferred
        return deferred
    }

    private fun listChangedFiles() {
        if (!overviewShown) return
        val asked = Listed(comparison = comparison, totals = totals(comparison))
        if (asked == listed) return
        listed = asked
        val gen = ++listingGeneration
        listingJob?.cancel()
        overviewChangesLoading = true
        overviewChangesError = null
        publish()
        listingJob = scope.launch {
            val result = source.openOverview(asked.comparison)
            if (gen != listingGeneration || comparison != asked.comparison) return@launch
            overviewChangesLoading = false
            result.fold(
                onSuccess = { fetched ->
                    overview = fetched
                    overviewChangesComparison = asked.comparison
                    overviewChangesError = null
                },
                onFailure = { failure ->
                    listed = null
                    overviewChangesError = failure.failureDescription
                },
            )
            publish()
        }
    }

    // --- Ask Unsent State & Answering --------------------------------------

    /** Shared ask reducer backed by this chat's [ChatBridge]. */
    val askReducer: AskReducer
        get() = bridge

    fun keepAskDraft(askKey: String, draft: AskDraft) {
        if (ask?.key != askKey) return
        askKept = askKey to draft
    }

    fun askDraft(askKey: String): AskDraft? =
        if (askKept?.first == askKey) askKept?.second else null

    /** Live validation problems for a tool-server form via [ChatBridge.formProblems]. */
    fun formProblems(fields: List<FormField>, values: List<FormValue>): List<FormProblem> =
        bridge.formProblems(fields, values).orEmpty()

    fun answer(choice: Int, note: String? = null, expectedKey: String? = null): Job? {
        val current = ask ?: return null
        if (expectedKey != null && current.key != expectedKey) return null
        return act(body = { it.answer(current.key, choice, note) })
    }

    fun answerQuestions(responses: List<QuestionResponse>, expectedKey: String? = null): Job? {
        val current = ask ?: return null
        if (expectedKey != null && current.key != expectedKey) return null
        return act(body = { it.answerQuestions(current.key, responses) })
    }

    fun replyInstead(text: String, soFar: List<QuestionResponse>, expectedKey: String? = null): Job? {
        val current = ask ?: return null
        if (expectedKey != null && current.key != expectedKey) return null
        return act(body = { it.replyInstead(current.key, text, soFar) })
    }

    fun submitForm(values: List<FormValue>, expectedKey: String? = null): Job? {
        val current = ask ?: return null
        if (expectedKey != null && current.key != expectedKey) return null
        return act(body = { it.answerForm(current.key, values) })
    }

    fun resendAnswer(expectedKey: String? = null): Job? {
        if (expectedKey != null && ask?.key != expectedKey) return null
        val input = frame?.askInput ?: return null
        return resend(input)
    }

    fun discardAnswer(expectedKey: String? = null) {
        if (expectedKey != null && ask?.key != expectedKey) return
        val input = frame?.askInput ?: return
        discard(input)
    }

    // --- Drafting, Slash Commands & Attachments ----------------------------

    /**
     * Replaces the draft's words with [text], its attachments after them: a
     * slash command picked from the settings, or put in for the person.
     */
    fun setDraft(text: String) {
        val next = draftOf(text, message.attachments)
        if (next == message) return
        message = next
        keepDraft()
        recomputeSlashMatches()
        publish()
    }

    private var replied = 0

    /** Quotes [words] at the draft's end, the reply to be typed after them. */
    fun reply(words: String) {
        if (!_state.value.takesReplies || words.isBlank()) return
        replied += 1
        val quoted = bridge.quoteReply(draftText, words)
        // The quote goes after everything, its attachments included.
        message = Draft(parts = message.parts + DraftPart.Text(quoted.substring(draftText.length))).joined()
        keepDraft()
        recomputeSlashMatches()
        publish()
    }

    /**
     * The draft as the composer has it after one of the person's edits, each
     * attachment staying where they put it among the words. Counted, and
     * answered even when it leaves the draft as it was, so the composer can
     * tell which of its edits the draft it is handed answers.
     */
    fun compose(written: Draft) {
        draftEdits += 1
        val written = if (unstored.isEmpty()) {
            written
        } else {
            written.without { attachment -> attachment.blob?.hash in unstored }
        }
        if (written != message) {
            message = written
            keepDraft()
            recomputeSlashMatches()
        }
        publish()
    }

    /** Whether the shared layer takes [text], pasted, as an attachment rather than as words. */
    fun pastesAsAttachment(text: String): Boolean = bridge.pastesAsAttachment(text)

    fun clearDraft() {
        clearDraftInternal()
        publish()
    }

    fun clearNotice() {
        if (notice == null) return
        notice = null
        publish()
    }

    fun clearAsk() {
        if (asks == null) return
        asks = null
        publish()
    }

    /** Restores a kept draft ahead of anything typed since. */
    fun reopen(kept: Draft) {
        restore(kept)
        publish()
    }

    /** Puts a picked slash command or Codex skill into the draft. */
    fun pick(match: CommandMatch) {
        setDraft(match.picked)
    }

    private fun recomputeSlashMatches() {
        val commands = settings?.commands.orEmpty()
        val words = draftText
        slashMatches = if (commands.isEmpty() || (!words.contains('/') && !words.contains('$'))) {
            emptyList()
        } else {
            bridge.commandMatches(commands, words).take(SLASH_ROWS)
        }
    }

    // --- Dictation ---------------------------------------------------------

    fun prepareDictation(
        speech: DictationState.Permission,
        microphone: DictationState.Permission,
        available: Boolean,
    ) {
        dictation = dictation.prepare(speech, microphone, available)
        publish()
    }

    fun beginDictation() {
        dictation = dictation.began(draftText)
        dictationBase = message
        publish()
    }

    /** What dictation has heard so far, after the draft as it began, attachments and all. */
    fun heard(text: String) {
        val (nextDictation, nextDraft) = dictation.receive(text, draftText)
        dictation = nextDictation
        val base = dictationBase.words
        if (nextDraft != draftText && nextDraft.startsWith(base)) {
            message = Draft(parts = dictationBase.parts + DraftPart.Text(nextDraft.substring(base.length))).joined()
            keepDraft()
            recomputeSlashMatches()
        }
        publish()
    }

    fun stopDictation() {
        dictation = dictation.stop()
        publish()
    }

    fun dictationFailed() {
        dictation = dictation.failed()
        publish()
    }

    // --- Attachment Validation & Upload ------------------------------------

    /**
     * Marks a picked attachment as being read/prepared before [attach] begins
     * uploading, keeping `uploading > 0` so Send and Resume stay disabled.
     */
    fun beginAttachmentPreparation() {
        uploading += 1
        notice = null
        publish()
    }

    /** Releases a preparation reservation started by [beginAttachmentPreparation]. */
    fun endAttachmentPreparation() {
        if (uploading <= 0) return
        uploading -= 1
        publish()
    }

    /** Runs [block] while keeping `uploading > 0` until handoff, failure, or cancellation. */
    suspend inline fun <T> withAttachmentPreparation(block: () -> T): T {
        beginAttachmentPreparation()
        return try {
            block()
        } finally {
            endAttachmentPreparation()
        }
    }

    /**
     * Whether the shared layer refuses an attachment before anything of it is
     * read or uploaded: too large, or a kind the agent takes none of. Its
     * words, naming the file, go in the notice.
     */
    fun refuses(name: String, mime: String, size: Long): Boolean {
        val refusal = source.attachmentRefusal(name, mime, size) ?: return false
        notice = refusal
        publish()
        return true
    }

    /** Says why [name] could not be read, and so is not attached. */
    fun notRead(name: String, failure: Throwable) {
        notice = ChatNotices.notAttached(name, failure.failureDescription)
        publish()
    }

    /**
     * Puts a picked photo or file into the draft at [at], counted as
     * [Draft.text] counts, or after everything, and stores it on the agent's
     * host behind. It is named by its bytes' hash, as the host names what it
     * stores, so it shows at once and needs no answer first; until it is
     * stored the bytes shown are these, and sending waits. One that cannot
     * be stored leaves the draft, the notice saying why. Null when the shared
     * layer refuses it ([refuses]), before anything is stored.
     */
    fun attach(picked: PickedAttachment, at: Int? = null): DraftAttachment? {
        val data = picked.data
        if (refuses(picked.name, picked.mime, data.size.toLong())) return null
        val blob = blobNaming(data, picked.name, picked.mime)
        val drafted = if (picked.image) DraftAttachment.Image(blob) else DraftAttachment.File(blob)
        uploading += 1
        storing[blob.hash] = data
        unstored.remove(blob.hash)
        notice = null
        message = message.inserting(drafted, at)
        keepDraft()
        publish()
        val earlier = lastStore
        lastStore = scope.launch {
            val stored = source.putBlob(data, picked.name, picked.mime)
            uploading -= 1
            storing.remove(blob.hash)
            stored.fold(
                onSuccess = { kept ->
                    blobCache.put(kept.hash, data)
                    // The host names it as it was named here; should it not,
                    // the draft takes the host's name for it.
                    if (kept != blob) {
                        val named = if (picked.image) DraftAttachment.Image(kept) else DraftAttachment.File(kept)
                        message = Draft(parts = message.parts.map { part ->
                            if (part is DraftPart.Attachment && part.v1 == drafted) DraftPart.Attachment(named) else part
                        })
                    }
                },
                onFailure = { failure ->
                    unstored.add(blob.hash)
                    message = message.without { it == drafted }
                    notice = ChatNotices.notAttached(picked.name, failure.failureDescription)
                },
            )
            keepDraft()
            publish()
            earlier?.join()
        }
        return drafted
    }

    /** Returns once everything [attach] took has been stored or has left the draft. */
    suspend fun stored() {
        lastStore?.join()
    }

    /**
     * Says why a new agent's first message did not plainly reach it: the
     * message waits in the composer, kept there as the agent started.
     */
    fun firstMessage(trouble: FirstTrouble) {
        notice = when (trouble) {
            is FirstTrouble.NotStored -> ChatNotices.notAttached(trouble.name, trouble.why)
            is FirstTrouble.Rejected -> ChatNotices.notSent(trouble.v1)
            FirstTrouble.NotConfirmed -> ChatNotices.MAY_HAVE_REACHED
            is FirstTrouble.Failed -> ChatNotices.notSentBecause(trouble.v1)
        }
        publish()
    }

    // --- The agent's review ------------------------------------------------

    /**
     * Opens the agent's review page for a look, on the page already open on
     * the chat when there is one. The page moves with the chat's deltas
     * until [closeReviewPage].
     */
    fun openReviewPage(): ReviewSession {
        val page = reviewPage?.takeIf { !it.closed } ?: ReviewSession(source = source, scope = scope)
        reviewPage = page
        page.open()
        return page
    }

    /**
     * The review page left the screen: the chat stops following the review
     * for it. The review, its drafts and the chip stay.
     */
    fun closeReviewPage() {
        reviewPage?.close()
        reviewPage = null
    }

    /**
     * Raises the round a review sent into the chat closed, from its chip.
     * The chat's screen takes it from here and calls [roundRaised].
     */
    fun open(round: SentRound) {
        roundOpened = round
        publish()
    }

    /**
     * The screen raised the round: from here the sheet is the screen's, and
     * goes with it, so a chat left by a tab or a link and come back to does
     * not raise it again.
     */
    fun roundRaised() {
        if (roundOpened == null) return
        roundOpened = null
        publish()
    }

    /**
     * The page of a sent review's round, read from the agent's host apart
     * from the page open on the chat; null once the host holds none of it.
     */
    suspend fun reviewRound(sent: SentReviewRef): ReviewPage? = source.reviewRound(sent)

    /** Reads the file [link] names off the agent's host, as it is now. */
    suspend fun readFile(link: FileLink): Result<FilePage> = source.readFile(link)

    /**
     * The chip's ✕, once the person confirmed it: deletes the review's drafts
     * at the agent's host, with or without its page open. The chip goes when
     * the agent's row says they did.
     */
    fun discardReviewDrafts(): Job {
        notice = null
        publish()
        return scope.launch {
            val outcome = source.editReview(listOf(ReviewChange.DiscardDrafts))
            notice = ChatWords.reviewNotice(outcome)
            publish()
        }
    }

    private fun currentReviewChip(): ReviewChip? = frame?.reviewChip?.takeIf { it != sentChip }

    // --- Sending, Queueing & Acts ------------------------------------------

    /**
     * Sends the current draft. Drafts starting with `/` go through
     * [ChatSource.command] first; other drafts go straight to [ChatSource.send].
     */
    fun send(): Job? {
        if (!canSend) return null
        dictation = dictation.stop()
        if (draftText.trimStart().startsWith("/")) {
            return runCommand(composed)
        }
        return sendAsTyped()
    }

    private fun runCommand(typed: Draft): Job {
        sending = true
        notice = null
        publish()
        return scope.launch {
            val outcome = source.command(typed)
            sending = false
            when (outcome) {
                CommandOutcome.Send -> {
                    sendDraft(sent = typed, clearCurrentDraft = composed == typed).join()
                    return@launch
                }
                is CommandOutcome.Pick -> {
                    if (composed == typed) clearDraftInternal()
                    asks = ChatAsk.Settings(command = outcome.v1)
                }
                CommandOutcome.AskName -> {
                    if (composed == typed) clearDraftInternal()
                    asks = ChatAsk.Rename
                }
                is CommandOutcome.Acted -> {
                    when (val acted = outcome.v1) {
                        ActOutcome.Done -> if (composed == typed) clearDraftInternal()
                        is ActOutcome.Rejected -> notice = ChatNotices.notSent(acted.v1)
                        is ActOutcome.Failed -> notice = acted.v1
                        ActOutcome.NotConfirmed -> notice = ChatNotices.NOT_CONFIRMED
                    }
                }
                is CommandOutcome.Refused -> {
                    notice = ChatNotices.refusedCommand(
                        command = outcome.command,
                        offered = outcome.offered,
                        hint = outcome.hint,
                        agent = frame?.provider?.name,
                    )
                }
                is CommandOutcome.Unknown -> {
                    notice = ChatNotices.unknownCommand(
                        command = outcome.command,
                        value = outcome.value,
                        offered = outcome.offered,
                    )
                }
                null -> notice = ChatNotices.CLOSED
            }
            publish()
        }
    }

    private fun sendAsTyped(): Job = sendDraft(sent = composed, clearCurrentDraft = true)

    /**
     * Sends [sent], with the review's drafts after its words while the chip
     * offers them.
     */
    private fun sendDraft(sent: Draft, clearCurrentDraft: Boolean): Job {
        val chip = currentReviewChip()
        if (clearCurrentDraft) {
            clearDraftInternal()
        }
        sending = true
        notice = null
        setFollowing(true)
        toNewest += 1
        if (chip != null) sentChip = chip
        publish()
        return scope.launch {
            val outcome = if (chip == null) source.send(sent) else source.sendWithReview(sent)
            sending = false
            outcome.onFailure { failure ->
                restore(sent)
                notice = failure.failureDescription
                if (chip != null) sentChip = null
            }
            outcome.onSuccess { landed ->
                // Refused, or not known to have landed: the drafts are still
                // the review's on the agent's computer, which marks them sent
                // only once the agent takes the message, so the chip shows
                // them again rather than hiding what may never have gone.
                when (landed.state) {
                    is InputState.Rejected, InputState.Uncertain -> if (chip != null) sentChip = null
                    InputState.Sent, InputState.Queued, InputState.Settled -> Unit
                }
            }
            publish()
        }
    }

    /** Starts an exited agent again with the composer's draft as its first prompt. */
    fun resume(): Job? {
        if (!canResume) return null
        dictation = dictation.stop()
        val sent = composed
        sending = true
        notice = null
        publish()
        return scope.launch {
            val outcome = source.resume(sent)
            sending = false
            when (outcome) {
                ActOutcome.Done -> {
                    if (composed == sent) clearDraftInternal()
                    setFollowing(true)
                    toNewest += 1
                }
                is ActOutcome.Rejected -> notice = ChatNotices.notSent(outcome.v1)
                is ActOutcome.Failed -> notice = outcome.v1
                ActOutcome.NotConfirmed -> notice = ChatNotices.NOT_CONFIRMED
                null -> notice = ChatNotices.CLOSED
            }
            publish()
        }
    }

    /**
     * Takes a queued prompt back; its words and attachments return to the
     * draft. What it held is read before it leaves the queue. A review it
     * carried does not come back with it: withdrawn, it closed no round, so
     * its comments are drafts still, the chip shows them again, and the next
     * send reads them as they are then.
     */
    fun withdraw(queued: QueuedRow): Job? {
        val taken = source.draftOf(queued.inputId)
        val carriedReview = queued.text.any { segment ->
            segment is Segment.Attachment && segment.v1 is AttachmentView.SentReview
        }
        return act(
            body = { it.withdraw(queued.inputId) },
            onDone = {
                if (taken != null) {
                    restore(taken)
                }
                if (carriedReview) sentChip = null
            },
        )
    }

    fun sendNow(queued: QueuedRow): Job? = act(body = { it.sendNow(queued.inputId) })

    fun resend(inputId: ByteKey): Job {
        notice = null
        publish()
        return scope.launch {
            source.resend(inputId)
        }
    }

    fun discard(inputId: ByteKey) {
        source.discard(inputId)
    }

    fun interrupt(): Job? = act(body = { it.interrupt() })

    fun stopJob(key: String): Job? = act(body = { it.stopJob(key) })

    fun change(setting: SettingChange): Job? = act(body = { it.changeSetting(setting) })

    private fun act(
        body: suspend (ChatSource) -> ActOutcome?,
        onDone: (() -> Unit)? = null,
    ): Job {
        notice = null
        publish()
        return scope.launch {
            when (val outcome = body(source)) {
                ActOutcome.Done -> onDone?.invoke()
                is ActOutcome.Rejected -> notice = ChatNotices.notSent(outcome.v1)
                is ActOutcome.Failed -> notice = outcome.v1
                ActOutcome.NotConfirmed -> {
                    if (ask?.state != CardState.NotConfirmed) {
                        notice = ChatNotices.NOT_CONFIRMED
                    }
                }
                null -> notice = ChatNotices.CLOSED
            }
            publish()
        }
    }

    // --- Draft helpers -----------------------------------------------------

    private fun clearDraftInternal() {
        val changed = message.parts.isNotEmpty()
        message = EMPTY_DRAFT
        if (changed) {
            keepDraft()
        }
        recomputeSlashMatches()
    }

    /**
     * Keeps the draft with the local daemon, less what is still being
     * stored: a draft kept names only what the agent's host holds.
     */
    private fun keepDraft() {
        val kept = if (storing.isEmpty()) {
            message
        } else {
            message.without { attachment -> attachment.blob?.hash?.let(storing::containsKey) == true }
        }
        keeping?.invoke(kept)
    }

    private fun restore(sent: Draft) {
        restoreWithoutSaving(sent)
        keepDraft()
        recomputeSlashMatches()
    }

    /**
     * Puts [sent] back ahead of what the composer holds now, a line break
     * parting their words when both have some.
     */
    private fun restoreWithoutSaving(sent: Draft) {
        val parting = if (sent.words.isNotEmpty() && draftText.isNotEmpty()) listOf(DraftPart.Text("\n")) else emptyList()
        message = Draft(parts = sent.parts + parting + message.parts).joined()
    }

    private fun takeBack(refused: RefusedPrompt) {
        source.draftOf(refused.inputId)?.let { restore(it) }
        // A refused prompt marked nothing sent: the chip is back, and the
        // next send carries the drafts.
        sentChip = null
        notice = ChatNotices.notSent(refused.reason)
        source.discard(refused.inputId)
    }

    /**
     * Names what the running activity works on, from the row it runs in. A
     * row in the window is read from its cell; one outside it is asked of the
     * session once per activity, not on every publish.
     */
    private fun refreshActivitySubject() {
        val key = (frame?.composer?.activity?.kind as? ActivityKind.Running)?.key
        if (key == null) {
            activityKey = null
            activitySubject = null
            return
        }
        val row = cells[key]?.row
        if (row == null && key == activityKey) return
        activityKey = key
        activitySubject = (row ?: rowOrNull(key))?.let(ChatWords::subject)
    }

    /** The draft's images this phone already holds, read from the cache and the session. */
    private fun draftImages(): Map<ByteKey, ByteArray> {
        val images = message.attachments.filterIsInstance<DraftAttachment.Image>()
        if (images.isEmpty()) return emptyMap()
        return buildMap {
            for (image in images) {
                blob(image.v1.hash)?.let { put(image.v1.hash, it) }
            }
        }
    }

    private fun publish() {
        refreshActivitySubject()
        _state.value = ChatUiState(
            keys = publishedKeys,
            sequence = sequence,
            revision = revision,
            empty = empty,
            heldCount = heldCount,
            frame = frame,
            ask = ask,
            overview = overview,
            overviewChangesComparison = overviewChangesComparison,
            overviewChangesLoading = overviewChangesLoading,
            overviewChangesError = overviewChangesError,
            settings = settings,
            openedAgents = openedAgents,
            liveSubagents = liveSubagents,
            live = live,
            groupStates = groupStates,
            expanded = publishedExpanded,
            paging = paging,
            loadingHint = loadingHint,
            following = following,
            toNewest = toNewest,
            message = message,
            replied = replied,
            uploading = uploading,
            sending = sending,
            notice = notice,
            comparison = comparison,
            asks = asks,
            openedAttachment = openedAttachment,
            dictation = dictation,
            slashMatches = slashMatches,
            activitySubject = activitySubject,
            draftImages = draftImages(),
            draftEdits = draftEdits,
            starting = starting,
            reviewChip = currentReviewChip(),
            roundOpened = roundOpened,
        )
    }

    private class BlobLruCache(private val maxBytes: Long) {
        private val entries = LinkedHashMap<ByteKey, ByteArray>(16, 0.75f, true)
        var totalBytes: Long = 0L
            private set

        fun get(key: ByteKey): ByteArray? = entries[key]

        fun put(key: ByteKey, value: ByteArray) {
            val size = value.size.toLong()
            entries.remove(key)?.let { previous ->
                totalBytes -= previous.size.toLong()
            }
            if (maxBytes <= 0L || size > maxBytes) {
                return
            }
            entries[key] = value
            totalBytes += size
            val iterator = entries.entries.iterator()
            while (totalBytes > maxBytes && iterator.hasNext()) {
                val eldest = iterator.next()
                if (eldest.key == key && entries.size == 1) break
                totalBytes -= eldest.value.size.toLong()
                iterator.remove()
            }
        }
    }

    companion object {
        /** How long an empty chat waits before showing the loading hint. */
        const val LOADING_HINT_DELAY_MS: Long = 300L

        /** Maximum slash-command or skill autocomplete suggestions shown at once. */
        const val SLASH_ROWS: Int = 5

        /** Default in-memory LRU cache budget for fetched attachment blobs (32 MiB). */
        const val DEFAULT_BLOB_CACHE_BYTES: Long = 32L * 1024L * 1024L
    }
}

/**
 * The source of a chat still opening: it holds nothing, and every act
 * answers that the chat is not open, as a closed chat's do.
 */
internal object Unopened : ChatSource {
    private val notOpen get() = RuntimeFailure("This chat is still opening.")

    override fun opening(): ChatDelta = ChatDelta(chat = 0uL, rows = emptyList())
    override fun follow(following: Boolean) = Unit
    override fun rowsFor(keys: List<String>): List<Row> = emptyList()
    override suspend fun send(draft: Draft): Result<SendOutcome> = Result.failure(notOpen)
    override suspend fun answer(ask: String, choice: Int, note: String?): ActOutcome? = null
    override suspend fun answerQuestions(ask: String, responses: List<QuestionResponse>): ActOutcome? = null
    override suspend fun replyInstead(ask: String, text: String, soFar: List<QuestionResponse>): ActOutcome? = null
    override suspend fun answerForm(ask: String, values: List<FormValue>): ActOutcome? = null
    override fun toggleRun(member: String) = Unit
    override fun toggleGroup(member: String) = Unit
    override fun toggleTurn(turn: ULong) = Unit
    override suspend fun withdraw(inputId: ByteKey): ActOutcome? = null
    override fun draftOf(inputId: ByteKey): Draft? = null
    override suspend fun sendNow(inputId: ByteKey): ActOutcome? = null
    override suspend fun resend(inputId: ByteKey): SendOutcome? = null
    override fun discard(inputId: ByteKey) = Unit
    override suspend fun interrupt(): ActOutcome? = null
    override suspend fun stopJob(key: String): ActOutcome? = null
    override suspend fun changeSetting(setting: SettingChange): ActOutcome? = null
    override suspend fun resume(draft: Draft): ActOutcome? = null
    override suspend fun pageOlder(): PageOutcome? = null
    override suspend fun putBlob(data: ByteArray, name: String, mime: String): Result<BlobRef> = Result.failure(notOpen)
    override fun blob(hash: ByteKey): ByteArray? = null
    override suspend fun openOverview(comparison: Comparison): Result<Overview> = Result.failure(notOpen)
    override suspend fun readFile(link: FileLink): Result<FilePage> = Result.failure(notOpen)
}
