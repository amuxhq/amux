package sh.amux.core.runtime

import java.util.concurrent.locks.ReentrantLock
import kotlin.concurrent.withLock
import kotlinx.coroutines.CancellationException
import sh.amux.bridge.AmuxChat
import sh.amux.appvalues.ActOutcome
import sh.amux.appvalues.ActResult
import sh.amux.wire.BlobRef
import sh.amux.wire.ByteKey
import sh.amux.appvalues.ChatDelta
import sh.amux.appvalues.CommandOutcome
import sh.amux.uiview.Comparison
import sh.amux.appvalues.Draft
import sh.amux.uiview.FileLink
import sh.amux.uiview.FilePage
import sh.amux.uiview.FormValue
import sh.amux.appvalues.KeysMoved
import sh.amux.uiview.Overview
import sh.amux.appvalues.PageFile
import sh.amux.appvalues.PageOutcome
import sh.amux.uiview.QuestionResponse
import sh.amux.uiview.ReviewAnchor
import sh.amux.appvalues.ReviewChange
import sh.amux.appvalues.ReviewChoice
import sh.amux.uiview.ReviewContextAsk
import sh.amux.appvalues.ReviewOutcome
import sh.amux.uiview.ReviewPage
import sh.amux.uiview.Row
import sh.amux.appvalues.SendOutcome
import sh.amux.uiview.SentReviewRef
import sh.amux.uiview.SettingChange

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
    fun toggleTurn(turn: ULong)
    suspend fun withdraw(inputId: ByteKey): ActOutcome?
    fun draftOf(inputId: ByteKey): Draft?
    suspend fun sendNow(inputId: ByteKey): ActOutcome?
    suspend fun resend(inputId: ByteKey): SendOutcome?
    fun discard(inputId: ByteKey)
    suspend fun interrupt(): ActOutcome?
    suspend fun stopJob(key: String): ActOutcome?
    suspend fun changeSetting(setting: SettingChange): ActOutcome?
    suspend fun resume(draft: Draft): ActOutcome?

    /** Reads older history below the held window; how much is the runtime's to say. */
    suspend fun pageOlder(): PageOutcome?
    suspend fun putBlob(data: ByteArray, name: String, mime: String): Result<BlobRef>
    fun blob(hash: ByteKey): ByteArray?
    fun blobFailed(hash: ByteKey): Boolean = false
    fun fetchBlob(hash: ByteKey) {}
    suspend fun openOverview(comparison: Comparison): Result<Overview>

    /** Reads the file [link] names off the agent's host, as it is now. */
    suspend fun readFile(link: FileLink): Result<FilePage>

    /** A file a page opened from the chat asks for, by its absolute path on the agent's device. */
    suspend fun pageFile(path: String): Result<PageFile> =
        Result.failure(RuntimeFailure("This chat reads no pages."))
    suspend fun command(draft: Draft): CommandOutcome? = CommandOutcome.Send
    fun keptDraft(): Draft? = null

    fun attachmentRefusal(name: String, mime: String, size: Long): String? = null
    fun keep(draft: Draft) {}

    suspend fun sendWithReview(draft: Draft): Result<SendOutcome> =
        Result.failure(RuntimeFailure("This agent has no review to send."))

    suspend fun openReview(baseBranch: String?, refresh: Boolean): ReviewOutcome? = ReviewOutcome.Unavailable
    suspend fun reviewFiles(paths: List<String>): ReviewOutcome? = ReviewOutcome.Unavailable
    suspend fun reviewContext(ask: ReviewContextAsk): ReviewOutcome? = ReviewOutcome.Unavailable
    suspend fun editReview(changes: List<ReviewChange>): ReviewOutcome? = ReviewOutcome.Unavailable
    fun chooseInReview(choice: ReviewChoice) {}
    fun reviewPage(): ReviewPage? = null
    fun reviewAnchor(from: Int, to: Int): ReviewAnchor? = null
    fun closeReview() {}
    suspend fun reviewRound(sent: SentReviewRef): ReviewPage? = null
}

/** An open chat session tracked by [StoreBundle]. */
interface OpenChat : ChatSource, AutoCloseable {
    val id: ULong
}

/** One open chat session backed by the embedded Rust runtime via UniFFI. */
class Chat internal constructor(
    private val handle: AmuxChat,
    private val loop: CoreLoop,
) : OpenChat {
    override val id: ULong = handle.id()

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
        val delta = withOpen(null) { runCatching { it.opening() }.getOrNull() } ?: return
        if (delta.frame?.ended == null) {
            prefetchedDraft = withOpen(null) { it.keptDraft() }
            prefetchedDraftLoaded = true
        }
        prefetchedOpening = delta
    }

    override fun close() {
        lock.withLock {
            if (!open) return
            open = false
            handle.shutdown()
            handle.close()
        }
    }

    private inline fun <T> withOpen(closed: T, body: (AmuxChat) -> T): T = lock.withLock {
        if (open) body(handle) else closed
    }

    // --- The chat as a source ------------------------------------------------

    override fun opening(): ChatDelta {
        prefetchedOpening?.let {
            prefetchedOpening = null
            return it
        }
        val empty = ChatDelta(
            chat = id,
            keys = KeysMoved.Reload(emptyList()),
            rows = emptyList(),
            frame = null,
            ask = null,
            overview = null,
            settings = null,
            agents = null,
            review = null,
            keptDraft = null,
        )
        return withOpen(empty) { runCatching { it.opening() }.getOrDefault(empty) }
    }

    override fun follow(following: Boolean) {
        withOpen(Unit) { it.follow(following = following) }
    }

    override fun keptDraft(): Draft? {
        if (prefetchedDraftLoaded) {
            val draft = prefetchedDraft
            prefetchedDraft = null
            prefetchedDraftLoaded = false
            return draft
        }
        return withOpen(null) { it.keptDraft() }
    }

    override fun attachmentRefusal(name: String, mime: String, size: Long): String? =
        withOpen(null) { it.attachmentRefusal(name = name, mime = mime, size = size.coerceAtLeast(0L).toULong()) }

    override fun keep(draft: Draft) {
        withOpen(Unit) { it.keepDraft(draft = draft) }
    }

    override fun rowsFor(keys: List<String>): List<Row> =
        withOpen(emptyList()) { it.rowsFor(keys = keys) }

    override fun toggleRun(member: String) {
        withOpen(Unit) { it.toggleRun(member = member) }
    }

    override fun toggleGroup(member: String) {
        withOpen(Unit) { it.toggleGroup(member = member) }
    }

    override fun toggleTurn(turn: ULong) {
        withOpen(Unit) { it.toggleTurn(turn = turn) }
    }

    override suspend fun send(draft: Draft): Result<SendOutcome> =
        Bridge.expectSendOutcome(ticketed { it.send(draft = draft) })

    override suspend fun answer(ask: String, choice: Int, note: String?): ActOutcome? =
        Bridge.expectActOutcome(
            ticketed { it.answer(ask = ask, choice = choice.toUInt(), note = note.orEmpty()) },
        ).getOrNull()

    override suspend fun answerQuestions(
        ask: String,
        responses: List<QuestionResponse>,
    ): ActOutcome? =
        Bridge.expectActOutcome(
            ticketed { it.answerQuestions(ask = ask, responses = responses) },
        ).getOrNull()

    override suspend fun replyInstead(
        ask: String,
        text: String,
        soFar: List<QuestionResponse>,
    ): ActOutcome? =
        Bridge.expectActOutcome(
            ticketed { it.replyInstead(ask = ask, reply = text, soFar = soFar) },
        ).getOrNull()

    override suspend fun answerForm(ask: String, values: List<FormValue>): ActOutcome? =
        Bridge.expectActOutcome(
            ticketed { it.answerForm(ask = ask, values = values) },
        ).getOrNull()

    override suspend fun withdraw(inputId: ByteKey): ActOutcome? =
        Bridge.expectActOutcome(ticketed { it.withdraw(inputId = inputId) }).getOrNull()

    override suspend fun sendNow(inputId: ByteKey): ActOutcome? =
        Bridge.expectActOutcome(ticketed { it.sendNow(inputId = inputId) }).getOrNull()

    override suspend fun resend(inputId: ByteKey): SendOutcome? =
        Bridge.expectOptionalSendOutcome(ticketed { it.resend(inputId = inputId) }).getOrNull()

    override fun draftOf(inputId: ByteKey): Draft? =
        withOpen(null) { it.draftOf(inputId = inputId) }

    override fun discard(inputId: ByteKey) {
        withOpen(Unit) { it.discard(inputId = inputId) }
    }

    override suspend fun interrupt(): ActOutcome? =
        Bridge.expectActOutcome(ticketed { it.interrupt() }).getOrNull()

    override suspend fun stopJob(key: String): ActOutcome? =
        Bridge.expectActOutcome(ticketed { it.stopJob(key = key) }).getOrNull()

    override suspend fun command(draft: Draft): CommandOutcome? =
        Bridge.expectCommandOutcome(ticketed { it.command(draft = draft) }).getOrNull()

    override suspend fun changeSetting(setting: SettingChange): ActOutcome? =
        Bridge.expectActOutcome(ticketed { it.changeSetting(change = setting) }).getOrNull()

    override suspend fun resume(draft: Draft): ActOutcome? =
        Bridge.expectActOutcome(ticketed { it.resume(draft = draft) }).getOrNull()

    override suspend fun pageOlder(): PageOutcome? =
        Bridge.expectPageOutcome(ticketed { it.pageOlder() }).getOrNull()

    override suspend fun openOverview(comparison: Comparison): Result<Overview> =
        Bridge.expectOverview(ticketed { it.openOverview(comparison = comparison) })

    override suspend fun readFile(link: FileLink): Result<FilePage> =
        Bridge.expectFile(ticketed { it.readFile(link = link) })

    override suspend fun pageFile(path: String): Result<PageFile> =
        Bridge.expectPageFile(ticketed { it.pageFile(path = path) })

    override fun blobFailed(hash: ByteKey): Boolean =
        withOpen(false) { it.blobFailed(hash = hash) }

    override fun fetchBlob(hash: ByteKey) {
        withOpen(Unit) { it.fetchBlob(hash = hash) }
    }

    override suspend fun sendWithReview(draft: Draft): Result<SendOutcome> =
        Bridge.expectSendOutcome(ticketed { it.sendWithReview(draft = draft) })

    override suspend fun openReview(baseBranch: String?, refresh: Boolean): ReviewOutcome? =
        Bridge.expectReviewOutcome(
            ticketed { it.openReview(baseBranch = baseBranch, refresh = refresh) },
        ).getOrNull()

    override suspend fun reviewFiles(paths: List<String>): ReviewOutcome? =
        Bridge.expectReviewOutcome(ticketed { it.reviewFiles(paths = paths) }).getOrNull()

    override suspend fun reviewContext(ask: ReviewContextAsk): ReviewOutcome? =
        Bridge.expectReviewOutcome(ticketed { it.reviewContext(ask = ask) }).getOrNull()

    override suspend fun editReview(changes: List<ReviewChange>): ReviewOutcome? =
        Bridge.expectReviewOutcome(ticketed { it.editReview(changes = changes) }).getOrNull()

    override fun chooseInReview(choice: ReviewChoice) {
        withOpen(Unit) { it.chooseInReview(choice = choice) }
    }

    override fun reviewPage(): ReviewPage? =
        withOpen(null) { it.reviewPage() }

    override fun reviewAnchor(from: Int, to: Int): ReviewAnchor? {
        if (from < 0 || to < 0) return null
        return withOpen(null) { it.reviewAnchor(from = from.toUInt(), to = to.toUInt()) }
    }

    override fun closeReview() {
        withOpen(Unit) { it.closeReview() }
    }

    override suspend fun reviewRound(sent: SentReviewRef): ReviewPage? =
        Bridge.expectReviewPage(ticketed { it.reviewRound(sent = sent) }).getOrNull()

    // --- Attachment bytes ----------------------------------------------------

    override suspend fun putBlob(data: ByteArray, name: String, mime: String): Result<BlobRef> =
        Bridge.expectBlobRef(ticketed { it.putBlob(bytes = data, name = name, mime = mime) })

    override fun blob(hash: ByteKey): ByteArray? =
        withOpen(null) { it.blob(hash = hash) }

    private suspend fun ticketed(start: (AmuxChat) -> ULong): ActResult = try {
        loop.awaitAct { withOpen(0UL, start) }
    } catch (c: CancellationException) {
        throw c
    } catch (t: Throwable) {
        ActResult.Err(t.failureDescription)
    }
}
