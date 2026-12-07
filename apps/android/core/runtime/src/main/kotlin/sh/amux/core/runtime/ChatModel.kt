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
import sh.amux.uiview.FileLink
import sh.amux.uiview.FilePage
import sh.amux.uiview.FormField
import sh.amux.uiview.FormProblem
import sh.amux.uiview.FormValue
import sh.amux.uiview.GroupState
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
    val groupStates: Map<String, GroupState> = emptyMap(),
    val expanded: Set<String> = emptySet(),
    val paging: ChatPaging = ChatPaging.Idle,
    val loadingHint: Boolean = false,
    val following: Boolean = true,
    val toNewest: Int = 0,
    val draft: String = "",
    /** Bumped each time a reply quoting the chat lands in the draft, for the composer to take the keyboard. */
    val replied: Int = 0,
    val attachments: List<DraftAttachment> = emptyList(),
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
     * How many edits [ChatModel.type] has taken from the composer. Each one
     * publishes, even when it leaves [draft] as it was (a paste that became a
     * chip), so the composer can tell which of its edits [draft] answers.
     */
    val typedEdits: Int = 0,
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

    val hasDraft: Boolean
        get() = draft.isNotBlank() || attachments.isNotEmpty()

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
        get() = frame?.underway.orEmpty().filter { it.lands == Lands.FEED }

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
    val source: ChatSource,
    scope: CoroutineScope,
    private val bridge: ChatBridge = NativeChatBridge,
    private val attachmentDir: File = File(System.getProperty("java.io.tmpdir", "/tmp"), "amux-attachments"),
    loadingHintAfterMs: Long = LOADING_HINT_DELAY_MS,
    blobCacheMaxBytes: Long = DEFAULT_BLOB_CACHE_BYTES,
    private val ioDispatcher: CoroutineDispatcher = Dispatchers.IO,
) {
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
    private var groupStates: Map<String, GroupState> = emptyMap()
    private val expanded = mutableSetOf<String>()
    private var publishedExpanded: Set<String> = emptySet()

    private var paging: ChatPaging = ChatPaging.Idle
    private var loadingHint: Boolean = false
    private var following: Boolean = true
    private var toNewest: Int = 0

    private var draftText: String = ""
    private val positionedAttachments = mutableListOf<PositionedAttachment>()
    private var uploading: Int = 0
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

    private data class PastedRun(val at: Int, val text: String)

    /**
     * One edit of the draft: the characters from [start] to [removedEnd] of
     * the old text became those from [start] to [insertedEnd] of the new.
     */
    private data class EditSpan(val start: Int, val removedEnd: Int, val insertedEnd: Int) {
        /** Whether this is an edit that takes [old] to [updated]. */
        fun fits(old: String, updated: String): Boolean =
            start in 0..removedEnd && removedEnd <= old.length && start <= insertedEnd &&
                insertedEnd <= updated.length && old.length - removedEnd == updated.length - insertedEnd &&
                old.regionMatches(0, updated, 0, start) &&
                old.regionMatches(removedEnd, updated, insertedEnd, old.length - removedEnd)

        companion object {
            /**
             * The edit inferred from the texts alone: the characters between
             * what the two share at the start and at the end.
             */
            fun between(old: String, updated: String): EditSpan {
                var head = 0
                while (head < old.length && head < updated.length && old[head] == updated[head]) head += 1
                var tail = 0
                while (
                    tail < old.length - head &&
                    tail < updated.length - head &&
                    old[old.length - 1 - tail] == updated[updated.length - 1 - tail]
                ) {
                    tail += 1
                }
                return EditSpan(head, old.length - tail, updated.length - tail)
            }
        }
    }
    private var pasted: PastedRun? = null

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

    private var typedEdits = 0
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
    val attachments: List<DraftAttachment> get() = positionedAttachments.map { it.attachment }
    val isFollowing: Boolean get() = following
    val arrivalsHeld: Boolean get() = _state.value.arrivalsHeld
    val newActivity: Boolean get() = _state.value.newActivity
    val canSend: Boolean get() = _state.value.canSend
    val canResume: Boolean get() = _state.value.canResume
    val hasDraft: Boolean get() = _state.value.hasDraft
    val reviewChip: ReviewChip? get() = _state.value.reviewChip

    init {
        val opening = source.opening()
        val openingKeys = opening.keys
        if (openingKeys is KeysMoved.Reload) {
            holdKeys(openingKeys.v1)
        }
        fill(opening.rows)
        if (opening.frame?.ended == null) {
            source.keptDraft()?.let { restoreWithoutSaving(it) }
            keeping = { draft -> source.keep(draft) }
        }
        show(opening)
        recomputeSlashMatches()
        publish()
        if (mutableKeys.isEmpty() && loadingHintAfterMs >= 0L) {
            waitForRows(loadingHintAfterMs)
        }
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
            if (mutableKeys.isEmpty()) {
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

    // --- Drafting, Slash Commands, Pastes & Attachments --------------------

    private val composed: Draft
        get() = positionedDraftOf(draftText, positionedAttachments)

    fun setDraft(text: String) {
        setDraft(text, edit = null)
    }

    private var replied = 0

    /** Quotes [words] at the draft's end, the reply to be typed after them. */
    fun reply(words: String) {
        if (!_state.value.takesReplies || words.isBlank()) return
        replied += 1
        setDraft(bridge.quoteReply(draftText, words), edit = null)
    }

    private fun setDraft(text: String, edit: EditSpan?) {
        if (draftText == text) return
        shiftAttachmentOffsets(draftText, text, edit)
        draftText = text
        keepDraft()
        recomputeSlashMatches()
        publish()
    }

    fun clearDraft() {
        val changed = draftText.isNotEmpty() || positionedAttachments.isNotEmpty()
        draftText = ""
        positionedAttachments.clear()
        pasted = null
        if (changed) {
            keepDraft()
        }
        recomputeSlashMatches()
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
        slashMatches = if (commands.isEmpty() || (!draftText.contains('/') && !draftText.contains('$'))) {
            emptyList()
        } else {
            bridge.commandMatches(commands, draftText).take(SLASH_ROWS)
        }
    }

    /**
     * Handles a composer field edit, converting long pastes into inline
     * [DraftAttachment.Text] chips via [ChatBridge.pastesAsAttachment].
     */
    fun type(text: String, edit: DraftEdit? = null) {
        typedEdits += 1
        var updated = text.replace("\r\n", "\n").replace("\r", "\n")
        // The field's own account of the edit holds only for the text it
        // edited: the draft as the model has it, unaltered by line endings.
        var span = edit?.takeIf { it.original == draftText && updated == text }
            ?.let { EditSpan(it.start, it.removedEnd, it.insertedEnd) }
        val previousPaste = pasted
        if (
            previousPaste != null &&
            updated.length >= previousPaste.at + previousPaste.text.length &&
            updated.substring(previousPaste.at, previousPaste.at + previousPaste.text.length) == previousPaste.text
        ) {
            updated = updated.removeRange(previousPaste.at, previousPaste.at + previousPaste.text.length)
            span = null
        } else {
            pasted = null
        }

        val old = draftText
        val (head, oldEnd, newEnd) = span?.takeIf { it.fits(old, updated) } ?: EditSpan.between(old, updated)
        var inserted = updated.substring(head, newEnd)
        if (!bridge.pastesAsAttachment(inserted)) {
            // An edit that leaves the draft as it was still answers the
            // composer, which counts on hearing back about every edit.
            if (draftText == updated) publish() else setDraft(updated, EditSpan(head, oldEnd, newEnd))
            return
        }
        var before = updated.substring(0, head)
        var after = updated.substring(newEnd)
        if (inserted.startsWith(' ') && before.lastOrNull()?.isWhitespace() == false) {
            inserted = inserted.substring(1)
            before += " "
        }
        if (inserted.endsWith(' ') && after.firstOrNull()?.isWhitespace() == false) {
            inserted = inserted.dropLast(1)
            after = " $after"
        }
        val nextText = before + after
        // The paste leaves the draft; what it replaced goes, and a space
        // kept to part it from a word stays as the edit's own.
        shiftAttachmentOffsets(old, nextText, EditSpan(head, oldEnd, nextText.length - (old.length - oldEnd)))
        draftText = nextText
        insertPositionedAttachment(
            attachment = DraftAttachment.Text(name = ChatNotices.PASTED_TEXT, text = inserted),
            offset = before.length,
        )
        pasted = PastedRun(at = before.length, text = inserted)
        keepDraft()
        recomputeSlashMatches()
        publish()
    }

    /**
     * Explicit paste handler: creates a text attachment chip when
     * [ChatBridge.pastesAsAttachment] says so, otherwise appends to the draft.
     */
    fun paste(text: String) {
        val normalized = text.replace("\r\n", "\n").replace("\r", "\n")
        if (bridge.pastesAsAttachment(normalized)) {
            positionedAttachments.add(
                PositionedAttachment(
                    attachment = DraftAttachment.Text(name = ChatNotices.PASTED_TEXT, text = normalized),
                    offset = null,
                ),
            )
            keepDraft()
            publish()
        } else {
            setDraft(draftText + normalized)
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
        publish()
    }

    fun heard(text: String) {
        val (nextDictation, nextDraft) = dictation.receive(text, draftText)
        dictation = nextDictation
        if (nextDraft != draftText) {
            draftText = nextDraft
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

    fun attach(attachment: PickedAttachment): Job? =
        attach(attachment.data, attachment.name, attachment.mime, attachment.image)

    fun attach(
        data: ByteArray,
        name: String,
        mime: String,
        image: Boolean,
    ): Job? = attachCheckingSize(
        name = name,
        size = data.size.toLong(),
        mime = mime,
        image = image,
        readBytes = { data },
    )

    /**
     * Asks the shared layer whether it refuses the attachment ([refuses])
     * BEFORE invoking [readBytes] or uploading via [ChatSource.putBlob], and
     * again with the size read.
     */
    fun attachCheckingSize(
        name: String,
        size: Long,
        mime: String,
        image: Boolean,
        readBytes: suspend () -> ByteArray,
    ): Job? {
        if (refuses(name, mime, size)) return null
        uploading += 1
        notice = null
        publish()
        return scope.launch {
            val bytes = try {
                readBytes()
            } catch (c: CancellationException) {
                uploading -= 1
                throw c
            } catch (t: Throwable) {
                uploading -= 1
                notice = ChatNotices.notAttached(name, t.failureDescription)
                publish()
                return@launch
            }
            if (refuses(name, mime, bytes.size.toLong())) {
                uploading -= 1
                publish()
                return@launch
            }
            val stored = source.putBlob(bytes, name, mime)
            uploading -= 1
            stored.fold(
                onSuccess = { blob ->
                    blobCache.put(blob.hash, bytes)
                    positionedAttachments.add(
                        PositionedAttachment(
                            attachment = if (image) DraftAttachment.Image(blob) else DraftAttachment.File(blob),
                            offset = null,
                        ),
                    )
                    keepDraft()
                },
                onFailure = { failure ->
                    notice = ChatNotices.notAttached(name, failure.failureDescription)
                },
            )
            publish()
        }
    }

    fun removeAttachment(index: Int) {
        if (index !in positionedAttachments.indices) return
        positionedAttachments.removeAt(index)
        keepDraft()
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
        val changed = draftText.isNotEmpty() || positionedAttachments.isNotEmpty()
        draftText = ""
        positionedAttachments.clear()
        pasted = null
        if (changed) {
            keepDraft()
        }
        recomputeSlashMatches()
    }

    private fun keepDraft() {
        keeping?.invoke(positionedDraftOf(draftText, positionedAttachments))
    }

    private fun restore(sent: Draft) {
        restoreWithoutSaving(sent)
        keepDraft()
        recomputeSlashMatches()
    }

    private fun restoreWithoutSaving(sent: Draft) {
        val words = sent.words
        val anchorTrailing = draftText.isNotEmpty() || positionedAttachments.any { it.offset != null }
        // What the composer holds moves past the words put back ahead of
        // it, and past the line break that parts them from its own words.
        val prefixShift = when {
            words.isEmpty() -> 0
            draftText.isEmpty() -> words.length
            else -> words.length + 1
        }
        if (prefixShift > 0) {
            for (i in positionedAttachments.indices) {
                val entry = positionedAttachments[i]
                val offset = entry.offset ?: continue
                positionedAttachments[i] = entry.copy(offset = offset + prefixShift)
            }
        }
        draftText = when {
            draftText.isEmpty() -> words
            words.isEmpty() -> draftText
            else -> "$words\n$draftText"
        }
        val restoredAttachments = sent.positionedAttachments().map { entry ->
            if (anchorTrailing && entry.offset == null) {
                entry.copy(offset = words.length)
            } else {
                entry
            }
        }
        if (restoredAttachments.isNotEmpty()) {
            positionedAttachments.addAll(0, restoredAttachments)
        }
    }

    private fun insertPositionedAttachment(attachment: DraftAttachment, offset: Int) {
        val entry = PositionedAttachment(attachment, offset = offset)
        val insertAt = positionedAttachments.indexOfFirst { existing ->
            val existingOffset = existing.offset
            existingOffset == null || existingOffset > offset
        }
        if (insertAt < 0) {
            positionedAttachments.add(entry)
        } else {
            positionedAttachments.add(insertAt, entry)
        }
    }

    /**
     * Moves each placed attachment with the words around it as the draft goes
     * from [old] to [updated]: one before the edit stays, one after it moves
     * by what the edit added or took away, and one inside words the edit
     * replaced goes to the end of what replaced them. The edit is the field's
     * own when it has one; only without it is it inferred from the two texts,
     * which cannot tell which of a run of repeated characters was typed.
     */
    private fun shiftAttachmentOffsets(old: String, updated: String, edit: EditSpan? = null) {
        if (positionedAttachments.none { it.offset != null }) return
        val (head, oldEnd, newEnd) = edit?.takeIf { it.fits(old, updated) } ?: EditSpan.between(old, updated)
        val delta = updated.length - old.length
        for (i in positionedAttachments.indices) {
            val entry = positionedAttachments[i]
            val offset = entry.offset ?: continue
            val nextOffset = when {
                offset <= head -> offset
                offset >= oldEnd -> (offset + delta).coerceIn(0, updated.length)
                else -> newEnd.coerceIn(0, updated.length)
            }
            if (nextOffset != offset) {
                positionedAttachments[i] = entry.copy(offset = nextOffset)
            }
        }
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
        if (positionedAttachments.none { it.attachment is DraftAttachment.Image }) return emptyMap()
        return buildMap {
            for (entry in positionedAttachments) {
                val image = entry.attachment as? DraftAttachment.Image ?: continue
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
            groupStates = groupStates,
            expanded = publishedExpanded,
            paging = paging,
            loadingHint = loadingHint,
            following = following,
            toNewest = toNewest,
            draft = draftText,
            replied = replied,
            attachments = if (positionedAttachments.isEmpty()) emptyList() else positionedAttachments.map { it.attachment },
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
            typedEdits = typedEdits,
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

        /** Lines as the chat counts them: a trailing newline ends a line rather than starting one. */
        fun lines(text: String): Int {
            val parts = text.split('\n')
            val count = if (parts.lastOrNull()?.isEmpty() == true) parts.size - 1 else parts.size
            return count
        }
    }
}
