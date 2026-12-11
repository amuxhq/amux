package sh.amux.testsupport

import sh.amux.wire.ByteKey

import java.util.concurrent.locks.ReentrantLock
import kotlin.concurrent.withLock
import kotlinx.coroutines.CompletableDeferred
import sh.amux.core.runtime.ChatModel
import sh.amux.core.runtime.OpenChat
import sh.amux.core.runtime.RuntimeFailure
import sh.amux.core.runtime.passesThroughRuns
import sh.amux.appvalues.ActOutcome
import sh.amux.uistate.Activity
import sh.amux.uistate.AgentKey
import sh.amux.uiview.AskCard
import sh.amux.appvalues.AskMoved
import sh.amux.wire.BackgroundKind
import sh.amux.wire.BlobRef
import sh.amux.uiview.Changes
import sh.amux.uiview.ChatAgents
import sh.amux.appvalues.ChatDelta
import sh.amux.uiview.CallPhase
import sh.amux.appvalues.ChatFrame
import sh.amux.appvalues.CommandOutcome
import sh.amux.uistate.Composer
import sh.amux.uiview.ComposerView
import sh.amux.uistate.Connection
import sh.amux.uiview.ContextView
import sh.amux.uiview.ControlsSummary
import sh.amux.uiview.Decision
import sh.amux.appvalues.Draft
import sh.amux.appvalues.DraftPart
import sh.amux.uiview.ExploreVerb
import sh.amux.uiview.FileLink
import sh.amux.uiview.FilePage
import sh.amux.uiview.FormValue
import sh.amux.wire.ChangeTotals
import sh.amux.uiview.GroupState
import sh.amux.uistate.InputState
import sh.amux.uiview.JobRow
import sh.amux.uistate.JobStop
import sh.amux.appvalues.KeysMoved
import sh.amux.wire.Kind
import sh.amux.uiview.Overview
import sh.amux.appvalues.PageOutcome
import sh.amux.uiview.PermissionChoice
import sh.amux.uistate.PhaseView
import sh.amux.uiview.Placement
import sh.amux.uiview.QuestionResponse
import sh.amux.uiview.QueuedRow
import sh.amux.uiview.RefusedPrompt
import sh.amux.uiview.Row
import sh.amux.uiview.RowKind
import sh.amux.uiview.Run
import sh.amux.uiview.RunCounts
import sh.amux.uiview.ProsePart
import sh.amux.uiview.Segment
import sh.amux.appvalues.SendOutcome
import sh.amux.uiview.SentPrompt
import sh.amux.uiview.ServerView
import sh.amux.uiview.SettingChange
import sh.amux.uiview.TurnClosing
import sh.amux.uiview.TurnLine
import sh.amux.uiview.TurnEnding
import sh.amux.uiview.Splice
import sh.amux.uiview.SettingsView
import sh.amux.uiview.SignInView
import sh.amux.uiview.SubagentGroup
import sh.amux.uiview.TasksView
import sh.amux.uiview.LimitReached
import sh.amux.words.EMPTY_GROUP_STATE
import sh.amux.uiview.SentReviewRef
import sh.amux.uiview.ReviewPage
import sh.amux.appvalues.ReviewOutcome
import sh.amux.uiview.ReviewContextAsk
import sh.amux.appvalues.ReviewChoice
import sh.amux.uiview.ReviewChip
import sh.amux.appvalues.ReviewChange
import sh.amux.uiview.ReviewAnchor

/**
 * A chat with no native runtime behind it: scripted rows, frame, ask card,
 * overview, settings, review diff, blobs, and recorded acts.
 *
 * It hands its rows over as the runtime hands over a feed: only the rows
 * that draw, each placed in its run, moved by splices. The script holds
 * every row, folded steps and a finished turn's work ([finished]) among
 * them, and the fold the reader made decides which draw.
 *
 * Storybook stories and Robolectric Compose tests construct realistic chats
 * through this without loading JNI.
 */
class ScriptedChat(
    rows: List<Row>,
    frame: ChatFrame,
    card: AskCard? = null,
    strip: Surroundings = strip(),
    settings: SettingsView? = null,
    agents: ChatAgents = ChatAgents(
        agents = emptyList(),
        groups = emptyList(),
        live = EMPTY_GROUP_STATE,
    ),
    images: Map<ByteKey, ByteArray> = emptyMap(),
    override val id: ULong = 0uL,
    keptDraft: Draft? = null,
) : OpenChat {

    /** Facts around a chat's rows: controls, context, sign-in, change totals, and overview. */
    data class Surroundings(
        val overview: Overview,
        val controls: ControlsSummary,
        val context: ContextView? = null,
        val signIn: SignInView? = null,
        val totals: ChangeTotals? = null,
        val changes: Changes? = null,
    ) {
        internal fun appliedTo(frame: ChatFrame): ChatFrame = frame.copy(
            controls = controls,
            context = context,
            signIn = signIn,
            changes = totals,
        )
    }

    sealed interface RecordedAnswer {
        data class Choice(val ask: String, val choice: Int, val note: String?) : RecordedAnswer
        data class Questions(val ask: String, val responses: List<QuestionResponse>) : RecordedAnswer
        data class ReplyInstead(
            val ask: String,
            val text: String,
            val soFar: List<QuestionResponse>,
        ) : RecordedAnswer
        data class Form(val ask: String, val values: List<FormValue>) : RecordedAnswer
    }

    private data class Pending(
        /** Rows whose content moved. */
        val rows: MutableList<String> = mutableListOf(),
        var reloaded: Boolean = false,
        var session: Boolean = false,
        /** The review page moved. */
        var review: Boolean = false,
    )

    private val lock = ReentrantLock()
    private val ordered = rows.toMutableList()
    private var current: ChatFrame = strip.appliedTo(frame)
    private var card: AskCard? = card
    private var facts: Overview = strip.overview
    private var files: Changes? = strip.changes
    private var offered: SettingsView? = settings
    private var agents: ChatAgents = agents
    private val images = images.toMutableMap()
    private val failed = mutableSetOf<ByteKey>()
    private val retried = mutableListOf<ByteKey>()
    private var pending = Pending()
    private var following = true
    private val held = mutableListOf<Row>()
    private val openRuns = mutableSetOf<String>()
    private val openGroups = mutableSetOf<String>()
    private val openTurns = mutableSetOf<ULong>()

    /** The ids of the feed as last handed over. */
    private var handed: List<String> = emptyList()

    private val _sent = mutableListOf<Draft>()
    private val _resumed = mutableListOf<Draft>()
    private val _changed = mutableListOf<SettingChange>()
    private val _stoppedJobs = mutableListOf<String>()
    private val _follows = mutableListOf<Boolean>()
    private val _answers = mutableListOf<RecordedAnswer>()
    private val _withdrawn = mutableListOf<ByteKey>()
    private val _sentNow = mutableListOf<ByteKey>()
    private val _resent = mutableListOf<ByteKey>()
    private val _discarded = mutableListOf<ByteKey>()
    private val _commands = mutableListOf<Draft>()
    private val _keptDrafts = mutableListOf<Draft>()
    private val _toggledRuns = mutableListOf<String>()
    private val _toggledGroups = mutableListOf<String>()
    private val _toggledTurns = mutableListOf<ULong>()
    private val _storedBlobs = mutableListOf<String>()

    var closed: Boolean = false
        private set

    val sent: List<Draft> get() = lock.withLock { _sent.toList() }
    val resumed: List<Draft> get() = lock.withLock { _resumed.toList() }
    val changed: List<SettingChange> get() = lock.withLock { _changed.toList() }
    val stoppedJobs: List<String> get() = lock.withLock { _stoppedJobs.toList() }
    val follows: List<Boolean> get() = lock.withLock { _follows.toList() }
    /** How many pages older the model asked for. */
    var pagesAsked: Int = 0
        private set
    val answers: List<RecordedAnswer> get() = lock.withLock { _answers.toList() }
    val withdrawn: List<ByteKey> get() = lock.withLock { _withdrawn.toList() }
    val sentNow: List<ByteKey> get() = lock.withLock { _sentNow.toList() }
    val resent: List<ByteKey> get() = lock.withLock { _resent.toList() }
    val discarded: List<ByteKey> get() = lock.withLock { _discarded.toList() }
    val commands: List<Draft> get() = lock.withLock { _commands.toList() }
    val keptDrafts: List<Draft> get() = lock.withLock { _keptDrafts.toList() }
    val toggledRuns: List<String> get() = lock.withLock { _toggledRuns.toList() }
    val toggledGroups: List<String> get() = lock.withLock { _toggledGroups.toList() }
    val toggledTurns: List<ULong> get() = lock.withLock { _toggledTurns.toList() }
    val storedBlobs: List<String> get() = lock.withLock { _storedBlobs.toList() }

    var interrupts: Int = 0
        private set

    var failedBlobs: Set<ByteKey>
        get() = lock.withLock { failed.toSet() }
        set(value) = lock.withLock {
            failed.clear()
            failed.addAll(value)
        }

    val retriedBlobs: List<ByteKey>
        get() = lock.withLock { retried.toList() }

    var cap: Int = Int.MAX_VALUE
    var pagedOutcome: PageOutcome? = PageOutcome.Arrived(0u)
    var holdsPage: Boolean = false
    private var heldPage: CompletableDeferred<Unit>? = null

    /** Optional older rows that [pageOlder] automatically prepends when non-empty. */
    val earlier: MutableList<Row> = mutableListOf()

    var initialKeptDraft: Draft? = keptDraft
    var commandHandler: (Draft) -> CommandOutcome? = { CommandOutcome.Send }
    var actOutcome: ActOutcome? = ActOutcome.Done
    var sendFailure: RuntimeFailure? = null
    var blobFailure: RuntimeFailure? = null
    val refusedWords: MutableMap<ByteKey, String> = mutableMapOf()
    val drafts: MutableMap<ByteKey, Draft> = mutableMapOf()

    override fun close() {
        lock.withLock {
            closed = true
            heldPage?.complete(Unit)
            heldPage = null
        }
    }

    // --- Scripting changes -------------------------------------------------

    fun append(rows: List<Row>) {
        lock.withLock {
            if (following) {
                ordered.addAll(rows)
                trim()
            } else {
                held.addAll(rows)
                current = current.copy(arrivalsHeld = true)
                pending.session = true
            }
        }
    }

    private fun trim() {
        while (ordered.size > cap) {
            ordered.removeAt(0)
        }
    }

    fun prepend(rows: List<Row>) {
        lock.withLock {
            ordered.addAll(0, rows)
        }
    }

    fun revise(rows: List<Row>) {
        lock.withLock {
            for (row in rows) {
                val index = ordered.indexOfFirst { it.id == row.id }
                if (index >= 0) ordered[index] = row
            }
            pending.rows.addAll(rows.map { it.id })
        }
    }

    fun reload(rows: List<Row>) {
        lock.withLock {
            ordered.clear()
            ordered.addAll(rows)
            pending.reloaded = true
            pending.session = true
        }
    }

    fun show(
        frame: ChatFrame? = null,
        card: AskCard? = null,
        clearCard: Boolean = false,
        strip: Surroundings? = null,
        settings: SettingsView? = null,
        agents: ChatAgents? = null,
    ) {
        lock.withLock {
            if (frame != null) current = frame
            if (agents != null) this.agents = agents
            if (clearCard) {
                this.card = null
            } else if (card != null) {
                this.card = card
            }
            if (strip != null) {
                facts = strip.overview
                files = strip.changes
                current = strip.appliedTo(current)
            }
            if (settings != null) offered = settings
            pending.session = true
        }
    }

    fun delta(): ChatDelta? = lock.withLock {
        val taken = pending
        pending = Pending()
        val feed = feed()
        val ids = feed.map { it.id }
        val keys: KeysMoved?
        val wanted: Set<String>
        if (taken.reloaded) {
            keys = KeysMoved.Reload(ids)
            wanted = ids.toSet()
        } else {
            val splices = splices(handed, ids)
            keys = splices.takeIf { it.isNotEmpty() }?.let { KeysMoved.Splices(it) }
            wanted = splices.flatMap { it.inserted }.toSet() + taken.rows
        }
        handed = ids
        val rows = feed.filter { it.id in wanted }
        val review = if (taken.review) reviewShown else null
        if (keys == null && rows.isEmpty() && !taken.session && review == null) return null
        val session = taken.session
        ChatDelta(
            chat = id,
            rows = rows,
            agents = if (session) agents else null,
            ask = if (session) AskMoved(card = card) else null,
            frame = if (session) current else null,
            keys = keys,
            overview = if (session) facts else null,
            review = review,
            settings = if (session) offered else null,
        )
    }

    /** The rows that draw, in order, as the reader has the chat folded. */
    private fun feed(): List<Row> =
        feed(ordered, runs = openRuns, groups = openGroups, turns = openTurns.map { it.toLong() }.toSet())

    fun deliver(to: ChatModel) {
        delta()?.let { to.apply(it) }
    }

    fun answerPage() {
        val waiter = lock.withLock {
            holdsPage = false
            heldPage.also { heldPage = null }
        }
        waiter?.complete(Unit)
    }

    // --- ChatSource --------------------------------------------------------

    override fun opening(): ChatDelta = lock.withLock {
        pending = Pending()
        val feed = feed()
        handed = feed.map { it.id }
        ChatDelta(
            chat = id,
            rows = feed,
            agents = agents,
            ask = AskMoved(card = card),
            frame = current,
            keys = KeysMoved.Reload(handed),
            overview = facts,
            review = reviewShown,
            settings = offered,
        )
    }

    override fun follow(following: Boolean) {
        lock.withLock {
            _follows.add(following)
            this.following = following
            if (!following || held.isEmpty()) return
            if (held.size > cap) {
                val combined = (ordered + held).takeLast(cap)
                ordered.clear()
                ordered.addAll(combined)
                pending.reloaded = true
            } else {
                ordered.addAll(held)
                trim()
            }
            held.clear()
            current = current.copy(arrivalsHeld = false)
            pending.session = true
        }
    }

    override fun rowsFor(keys: List<String>): List<Row> = lock.withLock {
        val wanted = keys.toSet()
        feed().filter { it.id in wanted }
    }

    override suspend fun send(draft: Draft): Result<SendOutcome> = lock.withLock {
        _sent.add(draft)
        sendFailure?.let { return Result.failure(it) }
        Result.success(SendOutcome(inputId = ByteKey.of(_sent.size), state = InputState.Sent))
    }

    override suspend fun answer(ask: String, choice: Int, note: String?): ActOutcome? = lock.withLock {
        _answers.add(RecordedAnswer.Choice(ask, choice, note))
        actOutcome
    }

    override suspend fun answerQuestions(
        ask: String,
        responses: List<QuestionResponse>,
    ): ActOutcome? = lock.withLock {
        _answers.add(RecordedAnswer.Questions(ask, responses))
        actOutcome
    }

    override suspend fun replyInstead(
        ask: String,
        text: String,
        soFar: List<QuestionResponse>,
    ): ActOutcome? = lock.withLock {
        _answers.add(RecordedAnswer.ReplyInstead(ask, text, soFar))
        actOutcome
    }

    override suspend fun answerForm(ask: String, values: List<FormValue>): ActOutcome? = lock.withLock {
        _answers.add(RecordedAnswer.Form(ask, values))
        actOutcome
    }

    override fun toggleRun(member: String) {
        lock.withLock {
            _toggledRuns.add(member)
            val last = ordered.firstOrNull { it.id == member }?.run?.last ?: return
            if (!openRuns.remove(last)) openRuns.add(last)
            pending.rows.addAll(ordered.filter { it.run?.last == last }.map { it.id })
        }
    }

    override fun toggleGroup(member: String) {
        lock.withLock {
            _toggledGroups.add(member)
            val first = ordered.firstOrNull { it.id == member }?.group?.first ?: return
            if (!openGroups.remove(first)) openGroups.add(first)
            pending.rows.addAll(ordered.filter { it.group?.first == first }.map { it.id })
        }
    }

    override fun toggleTurn(turn: ULong) {
        lock.withLock {
            _toggledTurns.add(turn)
            if (!openTurns.remove(turn)) openTurns.add(turn)
            pending.rows.add(turnLineId(turn.toLong()))
        }
    }

    override suspend fun withdraw(inputId: ByteKey): ActOutcome? = lock.withLock {
        _withdrawn.add(inputId)
        actOutcome
    }

    override fun draftOf(inputId: ByteKey): Draft? = lock.withLock {
        drafts[inputId]?.let { return it }
        refusedWords[inputId]?.let { return Draft(listOf(DraftPart.Text(it))) }
        // A queued prompt holds its words as typed; one on its way holds them
        // parsed, with their source beside the blocks.
        val words = current.queue.firstOrNull { it.inputId == inputId }?.text
            ?.mapNotNull { (it as? Segment.Text)?.v1 }
            ?: current.underway.firstOrNull { it.inputId == inputId }?.text
                ?.mapNotNull { (it as? ProsePart.Text)?.v1?.source }
            ?: return null
        val joined = words.joinToString(separator = "")
        Draft(if (joined.isEmpty()) emptyList() else listOf(DraftPart.Text(joined)))
    }

    override suspend fun sendNow(inputId: ByteKey): ActOutcome? = lock.withLock {
        _sentNow.add(inputId)
        actOutcome
    }

    override suspend fun resend(inputId: ByteKey): SendOutcome? = lock.withLock {
        _resent.add(inputId)
        null
    }

    override fun discard(inputId: ByteKey) {
        lock.withLock {
            _discarded.add(inputId)
            current = current.copy(
                underway = current.underway.filterNot { it.inputId == inputId },
                refused = current.refused.filterNot { it.inputId == inputId },
            )
            pending.session = true
        }
    }

    override suspend fun interrupt(): ActOutcome? = lock.withLock {
        interrupts += 1
        actOutcome
    }

    override suspend fun stopJob(key: String): ActOutcome? = lock.withLock {
        _stoppedJobs.add(key)
        actOutcome
    }

    override suspend fun changeSetting(setting: SettingChange): ActOutcome? = lock.withLock {
        _changed.add(setting)
        actOutcome
    }

    override suspend fun resume(draft: Draft): ActOutcome? = lock.withLock {
        _resumed.add(draft)
        actOutcome
    }

    override suspend fun pageOlder(): PageOutcome? {
        val gate = lock.withLock {
            pagesAsked += 1
            if (holdsPage) {
                CompletableDeferred<Unit>().also { heldPage = it }
            } else {
                null
            }
        }
        gate?.await()
        return lock.withLock {
            if (earlier.isNotEmpty() && pagedOutcome is PageOutcome.Arrived) {
                val count = PAGE.coerceAtMost(earlier.size)
                val page = earlier.subList(earlier.size - count, earlier.size).toList()
                earlier.subList(earlier.size - count, earlier.size).clear()
                ordered.addAll(0, page)
                PageOutcome.Arrived(page.size.toUInt())
            } else {
                pagedOutcome
            }
        }
    }

    override suspend fun putBlob(data: ByteArray, name: String, mime: String): Result<BlobRef> = lock.withLock {
        _storedBlobs.add(name)
        blobFailure?.let { return Result.failure(it) }
        val blob = BlobRef(
            hash = ByteKey(name.encodeToByteArray()),
            name = name,
            mime = mime,
            size = data.size.toULong(),
        )
        images[blob.hash] = data
        Result.success(blob)
    }

    override fun blob(hash: ByteKey): ByteArray? = lock.withLock { images[hash] }

    override fun blobFailed(hash: ByteKey): Boolean = lock.withLock { hash in failed }

    override fun fetchBlob(hash: ByteKey) {
        lock.withLock { retried.add(hash) }
    }

    override suspend fun openOverview(): Result<Overview> = lock.withLock {
        facts = facts.copy(changes = files)
        Result.success(facts)
    }

    // --- The files ---------------------------------------------------------

    /** What reading a file answers, by its path as the agent wrote it; one not here is no file. */
    var filePages: Map<String, FilePage> = emptyMap()
        get() = lock.withLock { field }
        set(value) = lock.withLock { field = value }

    /** Holds every read until [answerFile], for a test that watches one on its way. */
    var holdsFile: Boolean = false
    private var heldFile: CompletableDeferred<Unit>? = null
    private val _filesRead = mutableListOf<FileLink>()
    val filesRead: List<FileLink> get() = lock.withLock { _filesRead.toList() }

    override suspend fun readFile(link: FileLink): Result<FilePage> {
        val hold = lock.withLock {
            _filesRead.add(link)
            if (holdsFile) CompletableDeferred<Unit>().also { heldFile = it } else null
        }
        hold?.await()
        val page = filePages[link.path] ?: return Result.failure(RuntimeFailure("there is no file at ${link.path}"))
        return Result.success(page.copy(line = link.line, lastLine = link.lastLine))
    }

    /** Lets the held read through. */
    fun answerFile() {
        lock.withLock { heldFile.also { heldFile = null } }?.complete(Unit)
    }

    override suspend fun command(draft: Draft): CommandOutcome? = lock.withLock {
        _commands.add(draft)
        commandHandler(draft)
    }

    // --- The review page ---------------------------------------------------

    /** The page opening the review shows. The script's page never composes itself. */
    var reviewOnOpening: ReviewPage?
        get() = lock.withLock { scriptedReview }
        set(value) = lock.withLock { scriptedReview = value }

    /** Where any selection's comment goes, while a page is open. */
    var anchorForAnySelection: ReviewAnchor?
        get() = lock.withLock { anchoring }
        set(value) = lock.withLock { anchoring = value }

    /** What every act on the review answers. */
    var reviewAnswer: ReviewOutcome? = ReviewOutcome.Done

    /** Holds every act on the review until [answerReview], for a test that watches one waiting. */
    var holdsReview: Boolean = false
    private var heldReview: CompletableDeferred<Unit>? = null

    private var scriptedReview: ReviewPage? = null
    private var anchoring: ReviewAnchor? = null

    /** The page open on the chat, as handed over last. */
    private var reviewShown: ReviewPage? = null
    private val _reviewOpens = mutableListOf<Pair<String?, Boolean>>()
    private val _reviewEdits = mutableListOf<List<ReviewChange>>()
    private val _reviewFetches = mutableListOf<List<String>>()
    private val _reviewContexts = mutableListOf<ReviewContextAsk>()
    private val _reviewChoices = mutableListOf<ReviewChoice>()
    private val _sentWithReview = mutableListOf<Draft>()
    private val _roundsOpened = mutableListOf<SentReviewRef>()
    private var scriptedRound: ReviewPage? = null

    /** Each open of the review, as its base branch and whether it refreshed. */
    val reviewOpens: List<Pair<String?, Boolean>> get() = lock.withLock { _reviewOpens.toList() }
    val reviewEdits: List<List<ReviewChange>> get() = lock.withLock { _reviewEdits.toList() }
    val reviewFetches: List<List<String>> get() = lock.withLock { _reviewFetches.toList() }
    val reviewContexts: List<ReviewContextAsk> get() = lock.withLock { _reviewContexts.toList() }
    val reviewChoices: List<ReviewChoice> get() = lock.withLock { _reviewChoices.toList() }
    val sentWithReview: List<Draft> get() = lock.withLock { _sentWithReview.toList() }
    val roundsOpened: List<SentReviewRef> get() = lock.withLock { _roundsOpened.toList() }
    var reviewCloses: Int = 0
        private set

    /** What opening a sent review's round shows: null for a host that no longer holds it. */
    var roundOnOpening: ReviewPage?
        get() = lock.withLock { scriptedRound }
        set(value) = lock.withLock { scriptedRound = value }

    /**
     * A page already open on the chat, as a model opening on the chat finds
     * it: for a story drawn with no open to wait for.
     */
    fun openedReview(page: ReviewPage) {
        lock.withLock {
            scriptedReview = page
            reviewShown = page
        }
    }

    /** The runtime composed the open page anew: the next delta carries it. */
    fun showReview(page: ReviewPage) {
        lock.withLock {
            scriptedReview = page
            reviewShown = page
            pending.review = true
        }
    }

    fun answerReview() {
        val waiter = lock.withLock {
            holdsReview = false
            heldReview.also { heldReview = null }
        }
        waiter?.complete(Unit)
    }

    private suspend fun reviewAnswered(): ReviewOutcome? {
        val waiter = lock.withLock {
            if (!holdsReview) return@withLock null
            heldReview ?: CompletableDeferred<Unit>().also { heldReview = it }
        }
        waiter?.await()
        return reviewAnswer
    }

    override suspend fun sendWithReview(draft: Draft): Result<SendOutcome> {
        lock.withLock { _sentWithReview.add(draft) }
        sendFailure?.let { return Result.failure(it) }
        return Result.success(SendOutcome(inputId = ByteKey.of(1), state = InputState.Sent))
    }

    override suspend fun openReview(baseBranch: String?, refresh: Boolean): ReviewOutcome? {
        lock.withLock {
            _reviewOpens.add(baseBranch to refresh)
            reviewShown = scriptedReview
            pending.review = scriptedReview != null
        }
        return reviewAnswered()
    }

    override suspend fun reviewFiles(paths: List<String>): ReviewOutcome? {
        lock.withLock { _reviewFetches.add(paths) }
        return reviewAnswered()
    }

    override suspend fun reviewContext(ask: ReviewContextAsk): ReviewOutcome? {
        lock.withLock { _reviewContexts.add(ask) }
        return reviewAnswered()
    }

    override suspend fun editReview(changes: List<ReviewChange>): ReviewOutcome? {
        lock.withLock { _reviewEdits.add(changes) }
        return reviewAnswered()
    }

    override fun chooseInReview(choice: ReviewChoice) {
        lock.withLock { _reviewChoices.add(choice) }
    }

    override fun reviewPage(): ReviewPage? = lock.withLock { reviewShown }

    override fun reviewAnchor(from: Int, to: Int): ReviewAnchor? =
        lock.withLock { if (reviewShown == null) null else anchoring }

    override fun closeReview() {
        lock.withLock {
            reviewShown = null
            reviewCloses += 1
        }
    }

    override suspend fun reviewRound(sent: SentReviewRef): ReviewPage? = lock.withLock {
        _roundsOpened.add(sent)
        scriptedRound
    }

    override fun keptDraft(): Draft? = lock.withLock { initialKeptDraft }

    override fun keep(draft: Draft) {
        lock.withLock { _keptDrafts.add(draft) }
    }

    companion object {
        val agent: AgentKey = AgentKey(
            host = ByteKey(ByteArray(16) { 1 }),
            agent = ByteKey(ByteArray(16) { 2 }),
        )

        fun frame(
            name: String = "refactor-auth",
            kind: Kind = Kind.CLAUDE,
            phase: PhaseView = PhaseView.Idle,
            mode: Composer = Composer.Send,
            activity: Activity? = null,
            caughtUp: Boolean = true,
            hasOlder: Boolean = false,
            queue: List<QueuedRow> = emptyList(),
            underway: List<SentPrompt> = emptyList(),
            refused: List<RefusedPrompt> = emptyList(),
            ended: String? = null,
            reviewChip: ReviewChip? = null,
        ): ChatFrame = ChatFrame(
            agent = agent,
            name = name,
            provider = FixtureProviders.of(kind).first,
            capabilities = FixtureProviders.of(kind).second,
            phase = phase,
            composer = ComposerView(
                mode = mode,
                activity = activity,
            ),
            controls = ControlsSummary(
                effort = null,
                mode = null,
                model = null,
                permission = null,
            ),
            connection = Connection.LIVE,
            caughtUp = caughtUp,
            hasOlder = hasOlder,
            arrivalsHeld = false,
            queue = queue,
            underway = underway,
            refused = refused,
            askInput = null,
            context = null,
            ended = ended,
            changes = null,
            reviewChip = reviewChip,
            signIn = null,
        )

        fun strip(
            tasks: TasksView? = null,
            context: ContextView? = null,
            model: String? = null,
            effort: String? = null,
            mode: String? = null,
            limit: LimitReached? = null,
            failedServers: List<ServerView> = emptyList(),
            signIn: SignInView? = null,
            background: Int? = null,
            totals: ChangeTotals? = null,
            changes: Changes? = null,
        ): Surroundings {
            val jobs = List(background ?: 0) { index ->
                JobRow(
                    command = "job ${index + 1}",
                    startedAtMs = 0L,
                    kind = BackgroundKind.SHELL,
                    stop = JobStop.Unavailable,
                    step = null,
                )
            }
            return Surroundings(
                overview = Overview(
                    jobs = jobs,
                    failedServers = failedServers,
                    changes = null,
                    tasks = tasks,
                    limitReached = limit,
                ),
                controls = ControlsSummary(
                    effort = effort,
                    mode = null,
                    model = model,
                    permission = mode?.let(::unusualPermission),
                ),
                context = context,
                signIn = signIn,
                totals = totals,
                changes = changes,
            )
        }

        private fun unusualPermission(value: String): PermissionChoice? {
            val names = mapOf(
                "acceptEdits" to "Accept edits",
                "plan" to "Plan",
                "auto" to "Auto",
                "bypassPermissions" to "Bypass permissions",
                "read-only" to "Read only",
                "full-access" to "Full access",
            )
            val displayName = names[value] ?: return null
            return PermissionChoice(
                value = value,
                displayName = displayName,
                custom = false,
                current = true,
                unlisted = false,
                normal = false,
                neverAsks = value == "bypassPermissions" || value == "full-access",
                settable = true,
            )
        }

        fun row(
            id: String,
            order: Long,
            kind: RowKind,
            attention: Boolean = false,
            decision: Decision? = null,
            run: Run? = null,
            opens: ByteKey? = null,
            group: SubagentGroup? = null,
        ): Row = Row(
            id = id,
            order = order.toULong(),
            atMs = atMsOf(order),
            kind = kind,
            placement = Placement.Own,
            attention = attention,
            decision = decision,
            group = group,
            opens = opens,
            // A scripted read names the file it read, as Claude's does.
            reads = (kind as? RowKind.Explore)?.takeIf { it.verb == ExploreVerb.READ }?.let { FileLink(path = it.subject) },
            run = run,
        )

        private fun atMsOf(order: Long): Long = 1_790_000_000_000L + order * 1_000L

        /**
         * The splices that take the feed [before] to [after]: rows both hold
         * never trade places, so each splice takes out the rows straight
         * after its anchor and puts the new ones in their place.
         */
        fun splices(before: List<String>, after: List<String>): List<Splice> {
            val inAfter = after.toSet()
            val inBefore = before.toSet()
            val out = mutableListOf<Splice>()
            var anchor: String? = null
            var i = 0
            var j = 0
            while (i < before.size || j < after.size) {
                val removed = mutableListOf<String>()
                while (i < before.size && before[i] !in inAfter) removed += before[i++]
                val inserted = mutableListOf<String>()
                while (j < after.size && after[j] !in inBefore) inserted += after[j++]
                if (removed.isNotEmpty() || inserted.isNotEmpty()) {
                    out += Splice(removed = removed, inserted = inserted, after = anchor)
                }
                if (i < before.size && j < after.size) {
                    check(before[i] == after[j]) { "rows traded places: ${before[i]} and ${after[j]}" }
                    anchor = after[j]
                    i += 1
                    j += 1
                } else {
                    check(i == before.size && j == after.size) { "rows traded places" }
                }
            }
            return out
        }

        /** Folds calls of one turn that opened agents into one [SubagentGroup]. */
        fun group(rows: List<Row>): List<Row> {
            val calls = rows.filter { it.opens != null }
            val first = calls.firstOrNull() ?: return rows
            val agents = mutableListOf<ByteKey>()
            for (call in calls) {
                val target = call.opens!!
                if (target !in agents) agents.add(target)
            }
            val group = SubagentGroup(first = first.id, agents = agents, open = false)
            return rows.map { row ->
                if (row.opens != null) row.copy(group = group) else row
            }
        }

        /**
         * Rows of one run of tool steps, each with its run and its place as
         * the shared fold gives them while the run is folded: every row
         * carries the run, only its two newest steps say how many follow, a
         * finished run draws its line on its newest step, counting what the
         * steps did, and a live run its newest step under what the rest did.
         * [failed] names steps the turn left unfixed, which a finished run
         * keeps in view.
         */
        fun run(
            rows: List<Row>,
            live: Boolean = false,
            openBelow: Boolean = false,
            failed: Set<String> = emptySet(),
        ): List<Row> {
            val steps = rows.filter { !it.kind.passesThroughRuns }
            val last = steps.lastOrNull() ?: return rows
            val total = steps.size
            val hidden = if (steps.size > 1) counted(steps.dropLast(1)) else null
            return rows.map { row ->
                val index = steps.indexOfFirst { it.id == row.id }.takeIf { it >= 0 }
                val after = index?.let { total - 1 - it }
                val kept = !live && row.id in failed
                val placement: Placement = when {
                    row.id != last.id -> if (kept) Placement.Kept else Placement.Own
                    live -> hidden?.let { Placement.Under(counts = it, clauses = emptyList(), open = false) } ?: Placement.Own
                    else -> Placement.Folded(counts = counted(steps), clauses = emptyList(), kept = kept)
                }
                row.copy(
                    run = Run(
                        last = last.id,
                        steps = total.toUInt(),
                        live = live,
                        openBelow = openBelow,
                        gapBelow = false,
                        recent = after?.takeIf { it < 2 }?.toUInt(),
                    ),
                    placement = placement,
                )
            }
        }

        /** How many rows a page older brings: about the runtime's first page of entries. */
        const val PAGE: Int = 24

        /** The id the feed gives a finished turn's line. */
        fun turnLineId(turn: Long): String = "turn-line:$turn"

        /**
         * A finished turn's line, between what opened the turn and its final
         * message; [endedOrder] is the order of the turn's last item, whose
         * time the line carries as the turn's end. [closing] is the words a
         * turn that left no final message closes with, which its line
         * carries.
         */
        fun turnLine(
            turn: Long,
            order: Long,
            endedOrder: Long = order,
            outcome: TurnEnding = TurnEnding.COMPLETED,
            durationMs: Long? = 91_000L,
            closing: String? = null,
        ): Row = row(
            id = turnLineId(turn),
            order = order,
            kind = RowKind.TurnLine(
                TurnLine(
                    turn = turn.toULong(),
                    outcome = outcome,
                    work = true,
                    open = false,
                    loading = false,
                    unreachable = false,
                    failed = false,
                    durationMs = durationMs,
                ),
            ),
            attention = outcome == TurnEnding.FAILED,
        ).copy(
            atMs = atMsOf(endedOrder),
            closing = closing?.let { TurnClosing(words = it, failed = outcome == TurnEnding.FAILED) },
        )

        /** The rows each finished turn's work holds, by id and order. */
        private val finishedWork = java.util.concurrent.ConcurrentHashMap<Pair<String, ULong>, Long>()

        /**
         * Marks [work] as finished turn [turn]'s work: folded away under its
         * line until the reader opens it.
         */
        fun finished(turn: Long, work: List<Row>): List<Row> {
            for (row in work) finishedWork[row.id to row.order] = turn
            return work
        }

        /**
         * The rows of [rows] that draw, each placed in its run, as the shared
         * feed hands them over with [runs] (by their newest step), [groups]
         * (by their first call) and [turns] opened.
         */
        fun feed(
            rows: List<Row>,
            runs: Set<String> = emptySet(),
            groups: Set<String> = emptySet(),
            turns: Set<Long> = emptySet(),
        ): List<Row> {
            return rows.mapNotNull { placed(it, rows, runs, groups, turns) }
        }

        /**
         * [row] as the shared fold leaves it, or null when the fold holds it.
         * A step's row comes placed as its folded run places it (see [run]):
         * folded, the run draws only the steps placed apart and its newest;
         * opened, every step, its oldest under the line that folds it again.
         */
        private fun placed(
            row: Row,
            rows: List<Row>,
            runs: Set<String>,
            groups: Set<String>,
            turns: Set<Long>,
        ): Row? {
            val kind = row.kind
            if (kind is RowKind.Hidden) return null
            if (kind is RowKind.TurnLine) {
                return row.copy(kind = RowKind.TurnLine(kind.v1.copy(open = kind.v1.turn.toLong() in turns)))
            }
            val turn = finishedWork[row.id to row.order]
            if (turn != null && turn !in turns) return null
            row.group?.let { grp ->
                val open = grp.first in groups
                if (!open && row.id != grp.first) return null
                return row.copy(group = grp.copy(open = open))
            }
            val run = row.run ?: return row
            if (run.last in runs) {
                if (kind.passesThroughRuns) return null
                val steps = rows.filter { it.run?.last == run.last && !it.kind.passesThroughRuns }
                if (row.id != steps.firstOrNull()?.id) return row.copy(placement = Placement.Own)
                val all = (steps.last().placement as? Placement.Folded)?.counts ?: counted(emptyList())
                return row.copy(placement = Placement.Under(counts = all, clauses = emptyList(), open = true))
            }
            if (row.placement == Placement.Own && run.recent != 0u) return null
            return row
        }

        private fun deniedStep(kind: RowKind): Boolean = when (kind) {
            is RowKind.ToolCall -> kind.state == CallPhase.DENIED
            is RowKind.Child -> kind.state == CallPhase.DENIED
            is RowKind.Subagent -> kind.state == CallPhase.DENIED
            is RowKind.FileChange -> kind.state == CallPhase.DENIED
            is RowKind.Command -> kind.state == CallPhase.DENIED
            is RowKind.Explore -> kind.state == CallPhase.DENIED
            else -> false
        }

        private fun counted(steps: List<Row>): RunCounts {
            var commands = 0
            var edits = 0
            var reads = 0
            var searches = 0
            var lists = 0
            var fetches = 0
            var subagents = 0
            var other = 0
            var denied = 0
            val editedPaths = mutableSetOf<String>()
            val readSubjects = mutableSetOf<String>()
            for (step in steps) {
                // A step refused before it ran, which the shared fold counts
                // as denied and not as what it would have done.
                if (deniedStep(step.kind)) {
                    denied += 1
                    continue
                }
                when (val k = step.kind) {
                    is RowKind.Command, is RowKind.Background -> commands += 1
                    is RowKind.FileChange -> {
                        for (file in k.files) {
                            if (editedPaths.add(file.path)) edits += 1
                        }
                    }
                    is RowKind.Explore -> when (k.verb) {
                        ExploreVerb.READ -> if (readSubjects.add(k.subject)) reads += 1
                        ExploreVerb.SEARCH, ExploreVerb.WEB_SEARCH -> searches += 1
                        ExploreVerb.LIST -> lists += 1
                        ExploreVerb.FETCH -> fetches += 1
                    }
                    is RowKind.Subagent, is RowKind.Child -> subagents += 1
                    RowKind.Hidden -> Unit
                    else -> other += 1
                }
            }
            return RunCounts(
                commands = commands.toUInt(),
                edits = edits.toUInt(),
                reads = reads.toUInt(),
                searches = searches.toUInt(),
                lists = lists.toUInt(),
                fetches = fetches.toUInt(),
                subagents = subagents.toUInt(),
                other = other.toUInt(),
                denied = denied.toUInt(),
            )
        }
    }
}
