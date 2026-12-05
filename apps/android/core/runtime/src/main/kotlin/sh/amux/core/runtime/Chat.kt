package sh.amux.core.runtime

import java.util.concurrent.locks.ReentrantLock
import kotlin.concurrent.withLock
import kotlinx.coroutines.CancellationException
import kotlinx.serialization.encodeToString
import sh.amux.values.ActOutcome
import sh.amux.values.BlobRef
import sh.amux.values.ChatAct
import sh.amux.values.ChatDelta
import sh.amux.values.ChatRequest
import sh.amux.values.CommandOutcome
import sh.amux.values.Comparison
import sh.amux.values.Draft
import sh.amux.values.FormValue
import sh.amux.values.KeysMoved
import sh.amux.values.Overview
import sh.amux.values.PageOutcome
import sh.amux.values.QuestionResponse
import sh.amux.values.ReviewAnchor
import sh.amux.values.ReviewChange
import sh.amux.values.ReviewChoice
import sh.amux.values.ReviewContextAsk
import sh.amux.values.ReviewOutcome
import sh.amux.values.ReviewPage
import sh.amux.values.Row
import sh.amux.values.SendOutcome
import sh.amux.values.SentReviewRef
import sh.amux.values.SettingChange

/**
 * What a chat screen reads and acts on: either a live [Chat] on the embedded
 * runtime or a scripted test double.
 */
interface ChatSource {
    fun opening(): ChatDelta
    fun follow(following: Boolean)
    fun rowsFor(keys: List<String>): List<Row>
    suspend fun send(draft: Draft): Result<SendOutcome>
    suspend fun answer(ask: String, choice: Int, note: String? = null): ActOutcome?
    suspend fun answerQuestions(ask: String, responses: List<QuestionResponse>): ActOutcome?
    suspend fun replyInstead(ask: String, text: String, soFar: List<QuestionResponse>): ActOutcome?
    suspend fun answerForm(ask: String, values: List<FormValue>): ActOutcome?
    fun toggleRun(member: String)
    fun toggleGroup(member: String)

    /** Opens or closes a finished turn by its id: its line reads open, its work draws under it. */
    fun toggleTurn(turn: Long)
    suspend fun withdraw(inputId: List<Int>): ActOutcome?
    fun draftOf(inputId: List<Int>): Draft?
    suspend fun sendNow(inputId: List<Int>): ActOutcome?
    suspend fun resend(inputId: List<Int>): SendOutcome?
    fun discard(inputId: List<Int>)
    suspend fun interrupt(): ActOutcome?
    suspend fun stopJob(key: String): ActOutcome?
    suspend fun changeSetting(setting: SettingChange): ActOutcome?
    suspend fun resume(draft: Draft): ActOutcome?
    
    /** Reads older history below the held window; how much is the runtime's to say. */
    suspend fun pageOlder(): PageOutcome?
    suspend fun putBlob(data: ByteArray, name: String, mime: String): Result<BlobRef>
    fun blob(hash: List<Int>): ByteArray?
    fun blobFailed(hash: List<Int>): Boolean = false
    fun fetchBlob(hash: List<Int>) {}
    suspend fun openOverview(comparison: Comparison): Result<Overview>
    suspend fun command(draft: Draft): CommandOutcome? = CommandOutcome.Send
    fun keptDraft(): Draft? = null

    /**
     * Why the shared layer refuses an attachment of [size] bytes before
     * anything of it is read or stored (too large, or a kind the agent takes
     * none of), in words naming the file; null when it may go.
     */
    fun attachmentRefusal(name: String, mime: String, size: Long): String? = null
    fun keep(draft: Draft) {}

    // The agent's review, read and changed at the agent's host. The page
    // open on the chat moves in the deltas' `review`. A source whose agent
    // has no review (its host offers none) keeps these defaults: there is
    // never a page, a chip or drafts to send.

    /**
     * Sends the draft with the review's drafts after its words, naming
     * exactly those comments; nothing goes when the review holds none.
     */
    suspend fun sendWithReview(draft: Draft): Result<SendOutcome> =
        Result.failure(RuntimeFailure("This agent has no review to send."))

    /**
     * Opens the review page on the chat, or opens the open one again:
     * [baseBranch] picks the base anew, [refresh] takes a snapshot even with
     * drafts, moving them onto it.
     */
    suspend fun openReview(baseBranch: String?, refresh: Boolean): ReviewOutcome? = ReviewOutcome.Unavailable

    /** Fetches these files' bodies for the view the page shows. */
    suspend fun reviewFiles(paths: List<String>): ReviewOutcome? = ReviewOutcome.Unavailable

    /** Loads the lines one of a gap's asks names. */
    suspend fun reviewContext(ask: ReviewContextAsk): ReviewOutcome? = ReviewOutcome.Unavailable

    /** Makes changes to the review, all or none; with no page open too. */
    suspend fun editReview(changes: List<ReviewChange>): ReviewOutcome? = ReviewOutcome.Unavailable

    /** A choice made on the page; the next delta carries the page drawn so. */
    fun chooseInReview(choice: ReviewChoice) {}

    /** The page open on the chat, as handed over from now; null with none. */
    fun reviewPage(): ReviewPage? = null

    /**
     * The lines a selection of the handed page's rows, from one index to
     * another, would be commented on; null for a selection with no line or
     * across files.
     */
    fun reviewAnchor(from: Int, to: Int): ReviewAnchor? = null

    /** Closes the page: no delta carries it again. */
    fun closeReview() {}

    /**
     * The page of the round a review sent into the chat closed, read from
     * the agent's host apart from any page open on the chat; null once the
     * host holds none of it, when the text the agent read is what shows.
     */
    suspend fun reviewRound(sent: SentReviewRef): ReviewPage? = null
}

/** An open chat session tracked by [StoreBundle]. */
interface OpenChat : ChatSource, AutoCloseable {
    val id: Long
}

/** One open chat session backed by the embedded Rust runtime. */
class Chat internal constructor(
    private val handle: Long,
    private val loop: CoreLoop,
) : OpenChat {
    override val id: Long = NativeBridge.sessionId(handle)

    private val lock = ReentrantLock()
    private var open = true
    @Volatile
    private var prefetchedOpening: ChatDelta? = null
    @Volatile
    private var prefetchedDraftLoaded = false
    @Volatile
    private var prefetchedDraft: Draft? = null

    /**
     * Reads the opening delta (and kept draft when live) on the core thread
     * before returning the chat to the main thread, so initial feed decoding
     * never stalls the first frame.
     */
    internal fun prefetchOpening() {
        val delta = request<ChatDelta>(ChatRequest.Opening).getOrNull() ?: return
        if (delta.frame?.ended == null) {
            prefetchedDraft = request<Draft?>(ChatRequest.KeptDraft).getOrNull()
            prefetchedDraftLoaded = true
        }
        prefetchedOpening = delta
    }

    override fun close() {
        val shouldClose = lock.withLock {
            if (!open) return
            open = false
            true
        }
        if (shouldClose) {
            NativeBridge.sessionClose(handle)
        }
    }

    private inline fun <T> withOpen(closed: T, body: (Long) -> T): T = lock.withLock {
        if (open) body(handle) else closed
    }

    // --- Requests ----------------------------------------------------------

    /**
     * Asks the chat something it answers at once: the case's answer
     * (`ChatRequest` says each, `Unit` for many), or why there is none, as
     * once the chat has closed.
     */
    inline fun <reified T> request(request: ChatRequest): Result<T> =
        Bridge.reply(AmuxJson.json.encodeToString(request), ::requestRaw)

    /**
     * Starts an act on the core thread and suspends until a later step hands
     * over its answer, after what it moved in the chat: the case's answer
     * (`ChatAct` says each), or why there is none, as once the chat or the
     * runtime has closed.
     */
    suspend inline fun <reified T> act(act: ChatAct): Result<T> =
        actRaw(AmuxJson.json.encodeToString(act)).fold({ Bridge.decodeAnswer(it) }, { Result.failure(it) })

    @PublishedApi
    internal fun requestRaw(json: String): String? =
        withOpen(CoreLoop.STOPPED_ANSWER) { live -> NativeBridge.sessionRequest(live, json) }

    @PublishedApi
    internal suspend fun actRaw(json: String): Result<String> = ticketed { live -> NativeBridge.sessionAct(live, json) }

    // --- The chat as a source ------------------------------------------------

    override fun opening(): ChatDelta {
        prefetchedOpening?.let {
            prefetchedOpening = null
            return it
        }
        val empty = ChatDelta(
            chat = id,
            rows = emptyList(),
            agents = null,
            ask = null,
            frame = null,
            keys = KeysMoved.Reload(emptyList()),
            overview = null,
            settings = null,
        )
        return request<ChatDelta>(ChatRequest.Opening).getOrNull() ?: empty
    }

    override fun follow(following: Boolean) {
        request<Unit>(ChatRequest.Follow(following))
    }

    override fun keptDraft(): Draft? {
        if (prefetchedDraftLoaded) {
            val draft = prefetchedDraft
            prefetchedDraft = null
            prefetchedDraftLoaded = false
            return draft
        }
        return request<Draft?>(ChatRequest.KeptDraft).getOrNull()
    }

    override fun attachmentRefusal(name: String, mime: String, size: Long): String? =
        request<String?>(ChatRequest.AttachmentRefusal(name = name, mime = mime, size = size)).getOrNull()

    override fun keep(draft: Draft) {
        request<Unit>(ChatRequest.KeepDraft(draft))
    }

    override fun rowsFor(keys: List<String>): List<Row> =
        request<List<Row>>(ChatRequest.RowsFor(keys)).getOrNull() ?: emptyList()

    override fun toggleRun(member: String) {
        request<Unit>(ChatRequest.ToggleRun(member))
    }

    override fun toggleGroup(member: String) {
        request<Unit>(ChatRequest.ToggleGroup(member))
    }

    override fun toggleTurn(turn: Long) {
        request<Unit>(ChatRequest.ToggleTurn(turn))
    }

    override suspend fun send(draft: Draft): Result<SendOutcome> = act(ChatAct.Send(draft))

    override suspend fun answer(ask: String, choice: Int, note: String?): ActOutcome? =
        act<ActOutcome>(ChatAct.Answer(ask = ask, choice = choice, note = note.orEmpty())).getOrNull()

    override suspend fun answerQuestions(
        ask: String,
        responses: List<QuestionResponse>,
    ): ActOutcome? = act<ActOutcome>(ChatAct.AnswerQuestions(ask = ask, responses = responses)).getOrNull()

    override suspend fun replyInstead(
        ask: String,
        text: String,
        soFar: List<QuestionResponse>,
    ): ActOutcome? = act<ActOutcome>(ChatAct.ReplyInstead(ask = ask, reply = text, soFar = soFar)).getOrNull()

    override suspend fun answerForm(ask: String, values: List<FormValue>): ActOutcome? =
        act<ActOutcome>(ChatAct.AnswerForm(ask = ask, values = values)).getOrNull()

    override suspend fun withdraw(inputId: List<Int>): ActOutcome? =
        act<ActOutcome>(ChatAct.Withdraw(inputId)).getOrNull()

    override suspend fun sendNow(inputId: List<Int>): ActOutcome? =
        act<ActOutcome>(ChatAct.SendNow(inputId)).getOrNull()

    override suspend fun resend(inputId: List<Int>): SendOutcome? =
        act<SendOutcome?>(ChatAct.Resend(inputId)).getOrNull()

    override fun draftOf(inputId: List<Int>): Draft? = request<Draft?>(ChatRequest.DraftOf(inputId)).getOrNull()

    override fun discard(inputId: List<Int>) {
        request<Unit>(ChatRequest.Discard(inputId))
    }

    override suspend fun interrupt(): ActOutcome? = act<ActOutcome>(ChatAct.Interrupt).getOrNull()

    override suspend fun stopJob(key: String): ActOutcome? = act<ActOutcome>(ChatAct.StopJob(key)).getOrNull()

    override suspend fun command(draft: Draft): CommandOutcome? =
        act<CommandOutcome>(ChatAct.Command(draft)).getOrNull()

    override suspend fun changeSetting(setting: SettingChange): ActOutcome? =
        act<ActOutcome>(ChatAct.ChangeSetting(setting)).getOrNull()

    override suspend fun resume(draft: Draft): ActOutcome? = act<ActOutcome>(ChatAct.Resume(draft)).getOrNull()

    override suspend fun pageOlder(): PageOutcome? = act<PageOutcome>(ChatAct.PageOlder).getOrNull()

    override suspend fun openOverview(comparison: Comparison): Result<Overview> =
        act(ChatAct.OpenOverview(comparison))

    override fun blobFailed(hash: List<Int>): Boolean =
        request<Boolean>(ChatRequest.BlobFailed(hash)).getOrNull() ?: false

    override fun fetchBlob(hash: List<Int>) {
        request<Unit>(ChatRequest.FetchBlob(hash))
    }

    override suspend fun sendWithReview(draft: Draft): Result<SendOutcome> = act(ChatAct.SendWithReview(draft))

    override suspend fun openReview(baseBranch: String?, refresh: Boolean): ReviewOutcome? =
        act<ReviewOutcome>(ChatAct.OpenReview(baseBranch = baseBranch, refresh = refresh)).getOrNull()

    override suspend fun reviewFiles(paths: List<String>): ReviewOutcome? =
        act<ReviewOutcome>(ChatAct.ReviewFiles(paths)).getOrNull()

    override suspend fun reviewContext(ask: ReviewContextAsk): ReviewOutcome? =
        act<ReviewOutcome>(ChatAct.ReviewContext(ask)).getOrNull()

    override suspend fun editReview(changes: List<ReviewChange>): ReviewOutcome? =
        act<ReviewOutcome>(ChatAct.EditReview(changes)).getOrNull()

    override fun chooseInReview(choice: ReviewChoice) {
        request<Unit>(ChatRequest.ChooseInReview(choice))
    }

    override fun reviewPage(): ReviewPage? = request<ReviewPage?>(ChatRequest.ReviewPage).getOrNull()

    override fun reviewAnchor(from: Int, to: Int): ReviewAnchor? {
        if (from < 0 || to < 0) return null
        return request<ReviewAnchor?>(ChatRequest.ReviewAnchor(from = from, to = to)).getOrNull()
    }

    override fun closeReview() {
        request<Unit>(ChatRequest.CloseReview)
    }

    override suspend fun reviewRound(sent: SentReviewRef): ReviewPage? =
        act<ReviewPage?>(ChatAct.ReviewRound(sent)).getOrNull()

    // --- Attachment bytes ----------------------------------------------------

    /** Stores an attachment's bytes; a call of its own, not a `ChatAct`, because the bytes cross as bytes. */
    override suspend fun putBlob(data: ByteArray, name: String, mime: String): Result<BlobRef> =
        ticketed { live -> NativeBridge.sessionPutBlob(live, data, name, mime) }
            .fold({ Bridge.decodeAnswer(it) }, { Result.failure(it) })

    /** An attachment's bytes once fetched; a call of its own, not a `ChatRequest`, because the bytes cross as bytes. */
    override fun blob(hash: List<Int>): ByteArray? {
        val hashJson = AmuxJson.json.encodeToString(hash)
        return withOpen(null) { live -> NativeBridge.sessionBlob(live, hashJson) }
    }

    private suspend fun ticketed(start: (Long) -> Long): Result<String> = try {
        Result.success(loop.awaitAct { withOpen(0L, start) })
    } catch (c: CancellationException) {
        throw c
    } catch (t: Throwable) {
        Result.failure(RuntimeFailure(t.failureDescription))
    }
}
