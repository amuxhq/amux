package sh.amux.core.runtime

import java.util.concurrent.locks.ReentrantLock
import kotlin.concurrent.withLock
import kotlinx.coroutines.CancellationException
import sh.amux.appvalues.ActResult
import sh.amux.bridge.AmuxFiles
import sh.amux.uistate.AgentKey
import sh.amux.uiview.FileLink
import sh.amux.uiview.FilePage
import sh.amux.uiview.FilesDelta
import sh.amux.uiview.FilesProblem
import sh.amux.wire.ByteKey

/**
 * Whose files are looked through: an agent's, from the top of its folder
 * with what it changed marked, or with no agent the device's own, from home.
 */
data class FilesOf(val host: ByteKey, val agent: AgentKey? = null) {
    constructor(agent: AgentKey) : this(host = agent.host, agent = agent)
}

/** What reading a file came to. */
sealed interface FileRead {
    data class Page(val page: FilePage) : FileRead
    data class Problem(val problem: FilesProblem) : FileRead
}

/**
 * What the Files screens read and ask: a look through a device's files on
 * the embedded runtime, or a scripted one in tests. What moves comes to the
 * listener of [follow], on the main thread.
 */
interface FilesSource : AutoCloseable {
    fun follow(listener: (FilesDelta) -> Unit)

    /** Lists the folder the look starts at; the tree that names it comes to the listener. */
    suspend fun begin()
    fun browse(path: String)
    suspend fun refresh()
    fun search(words: String?)

    /** Searches from the folder a page shows: all of its repository, or outside one what it lists. */
    fun searchFrom(path: String, words: String)
    fun showAllFound(path: String)

    /** Reads a file; [fromTop] when the link names it from the top of the agent's repository, as a review does. */
    suspend fun readFile(link: FileLink, fromTop: Boolean): FileRead

    /** Writes the whole file at [path] to [to] on this phone; null once it is there. */
    suspend fun saveFile(path: String, to: String): FilesProblem?
    fun chooseFolder(words: String, inside: String?)
    fun stopChoosing()
}

/** A live look through a device's files, opened by [Profile.openFiles]. */
class Files internal constructor(
    private val handle: AmuxFiles,
    private val loop: CoreLoop,
) : FilesSource {
    private val id: ULong = handle.id()
    private val lock = ReentrantLock()
    private var open = true

    override fun follow(listener: (FilesDelta) -> Unit) = loop.watchFiles(id, listener)

    override fun close() {
        lock.withLock {
            if (!open) return
            open = false
            handle.shutdown()
            handle.close()
        }
        loop.unwatchFiles(id)
    }

    private inline fun <T> withOpen(closed: T, body: (AmuxFiles) -> T): T = lock.withLock {
        if (open) body(handle) else closed
    }

    override suspend fun begin() {
        ticketed { it.begin() }
    }

    override fun browse(path: String) = withOpen(Unit) { it.browse(path = path) }

    override suspend fun refresh() {
        ticketed { it.refresh() }
    }

    override fun search(words: String?) = withOpen(Unit) { it.search(words = words) }

    override fun searchFrom(path: String, words: String) =
        withOpen(Unit) { it.searchFrom(path = path, words = words) }

    override fun showAllFound(path: String) = withOpen(Unit) { it.showAllFound(path = path) }

    override suspend fun readFile(link: FileLink, fromTop: Boolean): FileRead =
        when (val read = ticketed { if (fromTop) it.readFromTop(link = link) else it.readFile(link = link) }) {
            is ActResult.File -> FileRead.Page(read.v1)
            else -> FileRead.Problem(problemOf(read))
        }

    override suspend fun saveFile(path: String, to: String): FilesProblem? =
        when (val saved = ticketed { it.saveFile(path = path, to = to) }) {
            is ActResult.Unit -> null
            else -> problemOf(saved)
        }

    override fun chooseFolder(words: String, inside: String?) =
        withOpen(Unit) { it.chooseFolder(words = words, inside = inside) }

    override fun stopChoosing() = withOpen(Unit) { it.stopChoosing() }

    private fun problemOf(result: ActResult): FilesProblem = when (result) {
        is ActResult.FileProblem -> result.v1
        else -> FilesProblem.Failed(Bridge.expectUnit(result).exceptionOrNull()?.failureDescription.orEmpty())
    }

    private suspend fun ticketed(start: (AmuxFiles) -> ULong): ActResult = try {
        loop.awaitAct { withOpen(0UL, start) }
    } catch (c: CancellationException) {
        throw c
    } catch (t: Throwable) {
        ActResult.Err(t.failureDescription)
    }
}
