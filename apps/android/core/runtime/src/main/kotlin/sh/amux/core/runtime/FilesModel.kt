package sh.amux.core.runtime

import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import sh.amux.uiview.FileLink
import sh.amux.uiview.FileMarks
import sh.amux.uiview.FilePage
import sh.amux.uiview.FilesDelta
import sh.amux.uiview.FilesFound
import sh.amux.uiview.FilesProblem
import sh.amux.uiview.FolderChoices
import sh.amux.uiview.FolderPage
import sh.amux.uiview.FolderRowOf

/** A look through a device's files, each part as it last moved. */
data class FilesState(
    /** The folder the look starts at: the top of the agent's repository, or home. Null until its device has said. */
    val root: String? = null,
    /** The folders shown on pages, by the path each was asked for as. */
    val folders: Map<String, FolderPage> = emptyMap(),
    val found: FilesFound? = null,
    /** Where files differ from what the agent started on, by path. */
    val marks: Map<String, FileMarks> = emptyMap(),
    val choices: FolderChoices? = null,
    /** Why the folder the look starts at can't be listed. */
    val problem: FilesProblem? = null,
)

/**
 * A look through the files of one agent's folder, or of a device, which its
 * folder pages, its search and its open files share, so going back shows
 * what was there. Called on the main thread.
 */
class FilesModel(
    private val source: FilesSource,
    private val scope: CoroutineScope,
) {
    private val _state = MutableStateFlow(FilesState())
    val state: StateFlow<FilesState> = _state.asStateFlow()

    init {
        source.follow(::apply)
        scope.launch { source.begin() }
    }

    private fun apply(delta: FilesDelta) = _state.update { held ->
        held.copy(
            root = delta.tree?.root?.ifEmpty { null } ?: held.root,
            folders = held.folders + delta.folders.associateBy { it.asked },
            found = delta.found ?: held.found,
            marks = held.marks + delta.marks.associateBy { it.path },
            choices = delta.choices ?: held.choices,
            problem = when (val tree = delta.tree) {
                null -> held.problem
                else -> tree.rows.firstNotNullOfOrNull { (it.of as? FolderRowOf.Problem)?.problem }
            },
        )
    }

    fun browse(path: String) = source.browse(path)

    /** Reads the folders, what the agent changed and the names again. */
    suspend fun refresh() = source.refresh()

    /** Searches from the folder at [folder]; what it finds is the state's. */
    fun search(folder: String, words: String) = source.searchFrom(folder, words)

    fun stopSearching() {
        source.search(null)
        _state.update { it.copy(found = null) }
    }

    fun showAllFound(path: String) = source.showAllFound(path)

    /** The files read last, the latest last, for a page come back to. A file can be megabytes, so only a few. */
    private val pages = LinkedHashMap<Pair<FileLink, Boolean>, FilePage>()

    /** The file at [link] as it was last read, without asking. */
    fun kept(link: FileLink, fromTop: Boolean = false): FilePage? = pages[link to fromTop]

    /** Reads the file at [link], which is from the top of the agent's repository when [fromTop]. */
    suspend fun read(link: FileLink, fromTop: Boolean = false): FileRead = source.readFile(link, fromTop).also { read ->
        pages.remove(link to fromTop)
        if (read is FileRead.Page) pages[link to fromTop] = read.page
        if (pages.size > PAGES_KEPT) pages.remove(pages.keys.first())
    }

    suspend fun save(path: String, to: String): FilesProblem? = source.saveFile(path, to)

    fun chooseFolder(words: String, inside: String?) = source.chooseFolder(words, inside)

    fun stopChoosing() {
        source.stopChoosing()
        _state.update { it.copy(choices = null) }
    }

    private companion object {
        const val PAGES_KEPT = 4
    }
}

/** A file as far as it has been read. */
data class FileSessionState(
    /** The file as it was last read; null until a read lands. */
    val page: FilePage? = null,
    val reading: Boolean = false,
    /** Why the last read came to nothing; the page read before it stays. */
    val problem: FilesProblem? = null,
)

/**
 * One file on its page, as it was last read until it is read again: as the
 * page opens, and when the person asks. A read still on its way goes with the page, whose [scope] this is.
 */
class FileSession(
    private val link: FileLink,
    private val files: FilesModel,
    private val scope: CoroutineScope,
    private val fromTop: Boolean = false,
) {
    private val _state = MutableStateFlow(FileSessionState(page = files.kept(link, fromTop)))
    val state: StateFlow<FileSessionState> = _state.asStateFlow()

    private var latest: Job? = null

    /** Reads the file. A read asked for again replaces the one on its way. */
    fun read(): Job {
        latest?.cancel()
        _state.update { it.copy(reading = true) }
        return scope.launch {
            _state.value = when (val read = files.read(link, fromTop)) {
                is FileRead.Page -> FileSessionState(page = read.page)
                is FileRead.Problem -> _state.value.copy(reading = false, problem = read.problem)
            }
        }.also { latest = it }
    }
}

/** A screen's hold on a look through files; released when the screen goes. */
class FilesLease internal constructor(val model: FilesModel, private val onRelease: () -> Unit) {
    private var released = false

    fun release() {
        if (released) return
        released = true
        onRelease()
    }
}

/**
 * The looks through files that are open, one for each agent or device,
 * shared by every screen showing a part of it. One nobody shows stays for
 * [retentionMs], so the files opened lately are still listed after a visit
 * to the chat.
 */
internal class OpenFiles(
    private val scope: CoroutineScope,
    private val retentionMs: Long,
    private val open: suspend (FilesOf) -> FilesSource,
) {
    private class Held(val source: FilesSource, val model: FilesModel) {
        var leases = 0
        var expiry: Job? = null
    }

    private val held = mutableMapOf<FilesOf, Held>()

    fun leaseCached(of: FilesOf): FilesLease? = held[of]?.let { lease(of, it) }

    suspend fun acquire(of: FilesOf): FilesLease {
        leaseCached(of)?.let { return it }
        val source = open(of)
        // Two screens can open one look at once; the first to land keeps it.
        leaseCached(of)?.let { cached ->
            source.close()
            return cached
        }
        val opened = Held(source, FilesModel(source, scope))
        held[of] = opened
        return lease(of, opened)
    }

    private fun lease(of: FilesOf, look: Held): FilesLease {
        look.leases += 1
        look.expiry?.cancel()
        look.expiry = null
        return FilesLease(look.model) {
            look.leases -= 1
            if (look.leases == 0 && held[of] === look) {
                look.expiry = scope.launch {
                    delay(retentionMs)
                    if (held.remove(of, look)) look.source.close()
                }
            }
        }
    }

    fun closeAll() {
        val open = held.values.toList()
        held.clear()
        for (look in open) {
            look.expiry?.cancel()
            look.source.close()
        }
    }
}
