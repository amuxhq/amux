package sh.amux.shell

import sh.amux.features.FileFindUi
import sh.amux.features.rememberHeldWords
import sh.amux.uiformat.FoundInFile
import sh.amux.appcore.FileFind
import androidx.activity.compose.BackHandler
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalUriHandler
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import sh.amux.appcore.Act
import sh.amux.appcore.FileAct
import sh.amux.appcore.FileShows
import sh.amux.appcore.FileView
import sh.amux.appcore.FilesAct
import sh.amux.appcore.FilesOf
import sh.amux.appcore.FindAct
import sh.amux.appcore.Finder
import sh.amux.appcore.Listing
import sh.amux.appcore.Offer
import sh.amux.appphone.PhoneIntent
import sh.amux.bridge.ReadFileInterface
import sh.amux.core.mirror.FilesMirror
import sh.amux.features.FileAction
import sh.amux.features.FilePick
import sh.amux.features.FileScreen
import sh.amux.features.FileScreenState
import sh.amux.features.FilesSearchAction
import sh.amux.features.FilesSearchScreen
import sh.amux.features.FilesSearchState
import sh.amux.features.FolderAction
import sh.amux.features.FolderScreen
import sh.amux.features.FolderScreenState
import sh.amux.features.act
import sh.amux.features.shown
import sh.amux.appcore.FileBody
import sh.amux.uiformat.FileLink
import sh.amux.appcore.FileMarks
import sh.amux.appcore.FilePage
import sh.amux.appcore.FolderPage
import sh.amux.wire.ByteKey

/**
 * A folder of an agent's or a device's files, by the path it was asked for,
 * as the core lists it; with its search over it while one is open.
 */
@Composable
internal fun CoreFolder(
    files: FilesMirror?,
    of: FilesOf,
    asked: String,
    device: String,
    send: (PhoneIntent) -> Unit,
    back: () -> Unit,
) {
    val at = Listing.Folder(asked)
    val folder = files?.folders?.value?.firstOrNull { it.at == at }
    val rows = files?.rows?.get(at)
    val act = { it: FilesAct -> send(PhoneIntent.Act(Act.Files(of, it))) }
    val press = { offer: Offer -> offer.act?.let { send(PhoneIntent.Act(it)) } ?: Unit }
    val find = files?.finds?.value?.firstOrNull { it.at == Finder.In(at) }
    if (find != null) {
        BackHandler { press(find.close) }
        val words = rememberHeldWords(find.words)
        FilesSearchScreen(
            state = FilesSearchState(device = device, words = find.words.words.text, repository = find.all, found = find.found),
            onAction = { action ->
                when (action) {
                    FilesSearchAction.Close -> press(find.close)
                    is FilesSearchAction.Type ->
                        words.typed(action.words)?.let { act(FilesAct.Find(find.at, FindAct.Typed(it))) }
                    is FilesSearchAction.OpenFolder -> act(FilesAct.Folder(action.path))
                    is FilesSearchAction.OpenFile -> act(FilesAct.Open(FileLink(action.path, action.line, null), aside = false))
                    is FilesSearchAction.ShowAll -> act(FilesAct.Find(find.at, FindAct.Whole(action.path)))
                }
            },
        )
        return
    }
    FolderScreen(
        state = FolderScreenState(
            device = device,
            page = if (folder != null && rows != null) {
                FolderPage(asked, folder.path, folder.name, folder.shown, folder.crumbs, folder.repository, rows.toList())
            } else {
                null
            },
            problem = folder?.notAgain,
            startsAgents = folder?.newAgent?.shown == true,
        ),
        onAction = { action ->
            when (action) {
                FolderAction.Back -> back()
                FolderAction.Search -> act(FilesAct.Find(Finder.In(at), FindAct.Open))
                FolderAction.Refresh -> files?.refresh?.value?.let { press(it.press) }
                is FolderAction.OpenFolder -> act(FilesAct.Folder(action.path))
                is FolderAction.OpenFile -> act(FilesAct.Open(FileLink(action.path, null, null), aside = false))
                is FolderAction.NewAgentHere -> act(FilesAct.NewAgent(action.path))
            }
        },
    )
}

/**
 * A file open in an agent's or a device's files. What was read of it is
 * taken from the core and made ready to draw off the main thread; the page
 * keeps showing what it last drew while the file is read again.
 */
@Composable
internal fun CoreFile(
    files: FilesMirror?,
    of: FilesOf,
    id: ULong,
    device: String,
    send: (PhoneIntent) -> Unit,
    back: () -> Unit,
    file: (ByteKey) -> ReadFileInterface?,
) {
    val view = files?.open?.value?.firstOrNull { it.id == id }
    var page by remember { mutableStateOf<FilePage?>(null) }
    LaunchedEffect(view?.shows, view?.path) {
        val now = view ?: return@LaunchedEffect
        withContext(Dispatchers.Default) { pageOf(now, file) }?.let { page = it }
    }
    // What the search finds is worked out here, off the main thread, from
    // the text the core holds: a file can be megabytes.
    val search = view?.search
    val searched = search?.let { rememberHeldWords(it.words) }
    val words = search?.words?.words?.text.orEmpty()
    val content = (view?.shows as? FileShows.Lines)?.v1 ?: (view?.shows as? FileShows.Prose)?.v1
    var found by remember { mutableStateOf<FoundInFile?>(null) }
    LaunchedEffect(content, words, search != null) {
        found = null
        if (search == null || content == null || words.isEmpty()) return@LaunchedEffect
        found = withContext(Dispatchers.Default) { file(content)?.useFile { it.find(words) } }
    }
    val uris = LocalUriHandler.current
    val context = LocalContext.current
    val act = { it: FilesAct -> send(PhoneIntent.Act(Act.Files(of, it))) }
    val fileAct = { it: FileAct -> act(FilesAct.File(id, it)) }
    // The page picks lines itself; the core is told which when they are
    // named in the message.
    val picked = { lines: IntRange ->
        fileAct(FileAct.LetGo)
        fileAct(FileAct.Pick(lines.first.toUInt(), stretch = false))
        if (lines.last != lines.first) fileAct(FileAct.Pick(lines.last.toUInt(), stretch = true))
    }
    FileScreen(
        state = FileScreenState(
            link = FileLink(view?.path.orEmpty(), null, null),
            device = device,
            page = page,
            marks = view?.let { FileMarks(it.path, it.changed, it.marks) },
            problem = (view?.shows as? FileShows.Not)?.v1 ?: view?.notAgain,
            pick = if (view?.refer?.shown == true) FilePick.Message else FilePick.Copy,
            canFind = view?.find?.act != null,
            find = search?.let { FileFindUi(words, found) },
        ),
        onAction = { action ->
            when (action) {
                FileAction.Back -> back()
                FileAction.Refresh -> fileAct(FileAct.Again)
                is FileAction.OpenFolder -> act(FilesAct.Folder(action.path))
                is FileAction.Share -> fileAct(FileAct.Share)
                is FileAction.Review -> fileAct(FileAct.ShowChange)
                is FileAction.AddToMessage -> {
                    picked(action.lines)
                    fileAct(FileAct.Refer(null))
                }
                is FileAction.Copy -> ShellPlatform.copyToClipboard(context, action.text)
                is FileAction.OpenLink -> uris.openUri(action.link.url)
                is FileAction.OpenFile -> act(FilesAct.Open(action.link, aside = false))
                FileAction.Find -> fileAct(FileAct.Find(FileFind.Open))
                is FileAction.FindTyped -> searched?.typed(action.words)?.let { fileAct(FileAct.Find(FileFind.Typed(it))) }
                FileAction.FindClose -> search?.close?.act?.let { send(PhoneIntent.Act(it)) }
            }
        },
    )
}

/** The page for what the core read of a file, or null while there is nothing of it to draw. */
private fun pageOf(view: FileView, file: (ByteKey) -> ReadFileInterface?): FilePage? {
    val (body, scopes) = when (val shows = view.shows) {
        is FileShows.Lines -> file(shows.v1)?.useFile { FileBody.Text(it.text()) to it.scopes() }
        is FileShows.Prose -> file(shows.v1)?.useFile { FileBody.Prose(it.prose()) to it.scopes() }
        is FileShows.Picture -> file(shows.content)?.useFile { FileBody.Image(shows.mime, it.bytes()) to emptyList() }
        FileShows.Empty -> FileBody.Text("") to emptyList()
        FileShows.Nothing -> FileBody.Other to emptyList()
        FileShows.Reading, is FileShows.Not -> null
    } ?: return null
    return FilePage(
        path = view.path,
        name = view.name,
        place = view.path,
        crumbs = view.crumbs,
        size = view.size,
        cut = view.cut,
        line = view.opensAt?.first,
        lastLine = view.opensAt?.last,
        scopes = scopes,
        body = body,
    )
}

private inline fun <R> ReadFileInterface.useFile(block: (ReadFileInterface) -> R): R =
    if (this is AutoCloseable) this.use { block(this) } else block(this)
