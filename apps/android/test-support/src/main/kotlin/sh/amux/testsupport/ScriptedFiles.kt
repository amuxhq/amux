package sh.amux.testsupport

import kotlinx.coroutines.CompletableDeferred
import sh.amux.core.runtime.FileRead
import sh.amux.core.runtime.FilesSource
import sh.amux.uiview.FileLink
import sh.amux.uiview.FilePage
import sh.amux.uiview.FileTree
import sh.amux.uiview.FilesDelta
import sh.amux.uiview.FilesFound
import sh.amux.uiview.FilesProblem
import sh.amux.uiview.FolderChoices
import sh.amux.uiview.FolderPage

/**
 * A look through files that answers from a script and keeps what it was
 * asked. Every call is on the test's main thread, as the app's are.
 */
class ScriptedFiles(
    /** The folder the look starts at, named by [begin]. */
    var root: String = FilesStory.REPOSITORY,
    /** What each folder lists, by the path asked for. */
    var folders: Map<String, FolderPage> = listOf(FilesStory.repository, FilesStory.deep, FilesStory.home).associateBy { it.asked },
    /** What reading a file answers, by its path as the link has it; one not here is gone. */
    var pages: Map<String, FilePage> = emptyMap(),
    /** What a search answers, given the folder and the words. */
    var finds: (String, String) -> FilesFound? = { _, words -> if (words.isEmpty()) FilesStory.lately else FilesStory.matches.copy(words = words) },
    /** What choosing a folder answers, given the words and the folder walked to. */
    var choices: (String, String?) -> FolderChoices? = { words, inside ->
        when {
            words.isNotEmpty() -> FilesStory.typed.copy(words = words)
            inside != null -> FilesStory.walked
            else -> FilesStory.used
        }
    },
) : FilesSource {
    val browsed = mutableListOf<String>()
    val searched = mutableListOf<Pair<String, String>>()
    val filesRead = mutableListOf<FileLink>()
    val saved = mutableListOf<Pair<String, String>>()
    val chosen = mutableListOf<Pair<String, String?>>()
    var refreshes = 0
        private set
    var closed = false
        private set

    /** What saving a file answers; null saves it. */
    var saveProblem: FilesProblem? = null

    /** Holds every read until [answerFile], for a test that watches one on its way. */
    var holdsFile = false
    private var heldFile: CompletableDeferred<Unit>? = null
    private var listener: ((FilesDelta) -> Unit)? = null

    /** Tells the screens something moved. */
    fun tell(delta: FilesDelta) {
        listener?.invoke(delta)
    }

    override fun follow(listener: (FilesDelta) -> Unit) {
        this.listener = listener
    }

    override suspend fun begin() = tell(
        FilesDelta(
            tree = FileTree(root = root, name = root.substringAfterLast('/'), shown = root, repository = true, rows = emptyList()),
            folders = emptyList(),
            marks = emptyList(),
        ),
    )

    override fun browse(path: String) {
        browsed += path
        folders[path]?.let { tell(FilesDelta(folders = listOf(it), marks = emptyList())) }
    }

    override suspend fun refresh() {
        refreshes += 1
    }

    override fun search(words: String?) = Unit

    override fun searchFrom(path: String, words: String) {
        searched += path to words
        finds(path, words)?.let { tell(FilesDelta(folders = emptyList(), found = it, marks = emptyList())) }
    }

    override fun showAllFound(path: String) = Unit

    override suspend fun readFile(link: FileLink, fromTop: Boolean): FileRead {
        filesRead += link
        if (holdsFile) CompletableDeferred<Unit>().also { heldFile = it }.await()
        val page = pages[link.path] ?: return FileRead.Problem(FilesProblem.Gone)
        return FileRead.Page(page.copy(line = link.line, lastLine = link.lastLine))
    }

    /** Lets the held read through. */
    fun answerFile() {
        heldFile?.complete(Unit)
        heldFile = null
    }

    override suspend fun saveFile(path: String, to: String): FilesProblem? {
        saved += path to to
        return saveProblem
    }

    override fun chooseFolder(words: String, inside: String?) {
        chosen += words to inside
        choices(words, inside)?.let { tell(FilesDelta(folders = emptyList(), marks = emptyList(), choices = it)) }
    }

    override fun stopChoosing() = Unit

    override fun close() {
        closed = true
    }
}
