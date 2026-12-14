package sh.amux.core.runtime

import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test
import sh.amux.uiview.FileBody
import sh.amux.uiview.FileLink
import sh.amux.uiview.FilePage
import sh.amux.uiview.FileTree
import sh.amux.uiview.FilesDelta
import sh.amux.uiview.FilesFound
import sh.amux.uiview.FilesProblem
import sh.amux.uiview.FolderPage
import sh.amux.uiview.FolderRow
import sh.amux.uiview.FolderRowOf
import sh.amux.wire.ByteKey

/** A device's files as its runtime tells of them: each read waits on [file]. */
internal class ScriptedLook : FilesSource {
    var file: CompletableDeferred<FileRead> = CompletableDeferred(FileRead.Problem(FilesProblem.Gone))
    val filesRead = mutableListOf<FileLink>()
    val chosen = mutableListOf<Pair<String, String?>>()
    val searched = mutableListOf<Pair<String?, String?>>()
    var begun = 0
    var closed = false
    private lateinit var listener: (FilesDelta) -> Unit

    fun tell(delta: FilesDelta) = listener(delta)

    override fun follow(listener: (FilesDelta) -> Unit) {
        this.listener = listener
    }

    override suspend fun begin() {
        begun += 1
    }

    override fun browse(path: String) {}
    override suspend fun refresh() {}
    override fun search(words: String?) {
        searched += null to words
    }

    override fun searchFrom(path: String, words: String) {
        searched += path to words
    }

    override fun showAllFound(path: String) {}
    override suspend fun readFile(link: FileLink, fromTop: Boolean): FileRead {
        filesRead += link
        return file.await()
    }

    override suspend fun saveFile(path: String, to: String): FilesProblem? = null
    override fun chooseFolder(words: String, inside: String?) {
        chosen += words to inside
    }

    override fun stopChoosing() {}
    override fun close() {
        closed = true
    }
}

@OptIn(ExperimentalCoroutinesApi::class)
class FilesModelTest {
    private val link = FileLink(path = "src/main.rs", line = 2u)

    private fun page(text: String) = FilePage(
        path = "/app/src/main.rs", name = "main.rs", place = "src/main.rs", crumbs = emptyList(), size = text.length.toULong(),
        cut = false, line = 2u, scopes = emptyList(), body = FileBody.Text(text),
    )

    private fun read(text: String): CompletableDeferred<FileRead> = CompletableDeferred(FileRead.Page(page(text)))
    private fun refused(problem: FilesProblem): CompletableDeferred<FileRead> = CompletableDeferred(FileRead.Problem(problem))

    private fun tree(root: String, rows: List<FolderRow> = emptyList()) =
        FileTree(root = root, name = "app", shown = root, repository = true, rows = rows)

    private fun folder(path: String, rows: List<FolderRow> = emptyList()) = FolderPage(
        asked = path, path = path, name = path, shown = path, crumbs = emptyList(), repository = true, rows = rows,
    )

    @Test
    fun aFileIsReadAsItsLinkWasWrittenAndAgainWhenAsked() = runTest {
        val look = ScriptedLook()
        val session = FileSession(link, FilesModel(look, backgroundScope), backgroundScope)

        look.file = CompletableDeferred()
        session.read()
        runCurrent()
        assertTrue(session.state.value.reading)
        assertNull(session.state.value.page)
        look.file.complete(FileRead.Page(page("one")))
        runCurrent()
        assertEquals(FileSessionState(page = page("one")), session.state.value)

        // The page read before stays while it is read again.
        look.file = CompletableDeferred()
        session.read()
        runCurrent()
        assertEquals(FileSessionState(page = page("one"), reading = true), session.state.value)
        look.file.complete(FileRead.Page(page("two")))
        runCurrent()
        assertEquals(FileSessionState(page = page("two")), session.state.value)
        assertEquals(listOf(link, link), look.filesRead)
    }

    @Test
    fun aFailedReadSaysWhyAndKeepsThePageReadBeforeIt() = runTest {
        val look = ScriptedLook()
        val session = FileSession(link, FilesModel(look, backgroundScope), backgroundScope)

        look.file = refused(FilesProblem.Offline)
        session.read()
        runCurrent()
        assertEquals(FileSessionState(problem = FilesProblem.Offline), session.state.value)

        look.file = read("one")
        session.read()
        runCurrent()
        assertEquals(FileSessionState(page = page("one")), session.state.value)

        look.file = refused(FilesProblem.Offline)
        session.read()
        runCurrent()
        assertEquals(FileSessionState(page = page("one"), problem = FilesProblem.Offline), session.state.value)
    }

    /** A page come back to opens on the file as it was read, and one gone since is not shown as if it were there. */
    @Test
    fun aFileReadBeforeOpensAtOnce() = runTest {
        val look = ScriptedLook()
        val files = FilesModel(look, backgroundScope)
        look.file = read("one")
        FileSession(link, files, backgroundScope).read()
        runCurrent()
        assertEquals(page("one"), FileSession(link, files, backgroundScope).state.value.page)

        look.file = refused(FilesProblem.Gone)
        FileSession(link, files, backgroundScope).read()
        runCurrent()
        assertNull(FileSession(link, files, backgroundScope).state.value.page)
    }

    /** A file can be megabytes, so only those read last are kept. */
    @Test
    fun onlyTheLastFilesReadAreKept() = runTest {
        val look = ScriptedLook()
        val files = FilesModel(look, backgroundScope)
        look.file = read("x")
        val links = (1..5).map { FileLink(path = "src/$it.rs") }
        for (one in links) files.read(one)
        assertNull(files.kept(links.first()))
        assertEquals(page("x"), files.kept(links.last()))
    }

    @Test
    fun whatMovesReplacesOnlyItsOwnPart() = runTest {
        val look = ScriptedLook()
        val files = FilesModel(look, backgroundScope)
        runCurrent()
        assertEquals(1, look.begun)
        look.tell(FilesDelta(tree = tree("/app"), folders = listOf(folder("/app"), folder("/app/src")), marks = emptyList()))
        look.tell(FilesDelta(folders = listOf(folder("/app/src", listOf(row(FolderRowOf.Empty)))), marks = emptyList()))
        val state = files.state.value
        assertEquals("/app", state.root)
        assertEquals(setOf("/app", "/app/src"), state.folders.keys)
        assertEquals(1, state.folders.getValue("/app/src").rows.size)
    }

    /** With nothing listed, the top row's problem is why; a folder that then lists says no more of it. */
    @Test
    fun whyTheTopFolderIsNotListedIsTheLooksProblem() = runTest {
        val look = ScriptedLook()
        val files = FilesModel(look, backgroundScope)
        look.tell(FilesDelta(tree = tree("", listOf(row(FolderRowOf.Problem(FilesProblem.Offline)))), folders = emptyList(), marks = emptyList()))
        assertNull("a root nobody named yet is none", files.state.value.root)
        assertEquals(FilesProblem.Offline, files.state.value.problem)
        look.tell(FilesDelta(tree = tree("/app"), folders = emptyList(), marks = emptyList()))
        assertEquals("/app", files.state.value.root)
        assertNull(files.state.value.problem)
    }

    @Test
    fun aSearchLeftTakesWhatItFoundWithIt() = runTest {
        val look = ScriptedLook()
        val files = FilesModel(look, backgroundScope)
        files.search("/app", "main")
        look.tell(FilesDelta(folders = emptyList(), marks = emptyList(), found = found("main")))
        assertEquals("main", files.state.value.found?.words)
        files.stopSearching()
        assertNull(files.state.value.found)
        assertEquals(listOf<Pair<String?, String?>>("/app" to "main", null to null), look.searched)
    }

    /** The screens of one agent share a look, which outlasts them a little so a search still lists what was opened. */
    @Test
    fun screensShareALookThatClosesSomeTimeAfterTheLast() = runTest {
        val opened = mutableListOf<ScriptedLook>()
        val files = OpenFiles(backgroundScope, retentionMs = 1_000) { ScriptedLook().also(opened::add) }
        val of = FilesOf(ByteKey.of(1))
        val first = files.acquire(of)
        val second = files.acquire(of)
        assertSame(first.model, second.model)
        first.release()
        first.release()
        second.release()
        advanceTimeBy(500)
        assertSame(first.model, files.leaseCached(of)?.also { it.release() }?.model)
        advanceTimeBy(1_500)
        runCurrent()
        assertTrue(opened.single().closed)
        assertNull(files.leaseCached(of))
    }

    private fun row(of: FolderRowOf) = FolderRow(
        path = "/app", name = "", depth = 0u, of = of, ignored = false, repository = false, changed = null, changedInside = false,
    )

    private fun found(words: String) = FilesFound(
        words = words, files = emptyList(), filesTotal = 0u, filesMore = false, lately = emptyList(), text = emptyList(),
        linesTotal = 0u, linesMore = false, searching = false, problem = null,
    )
}
