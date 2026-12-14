package sh.amux.shell

import androidx.activity.compose.BackHandler
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.RememberObserver
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch
import sh.amux.core.runtime.FilesLease
import sh.amux.core.runtime.FilesOf
import sh.amux.core.runtime.FilesState
import sh.amux.core.runtime.HostId
import sh.amux.core.runtime.RuntimeFailure
import sh.amux.core.runtime.StoreBundle
import sh.amux.core.runtime.failureDescription
import sh.amux.features.FilesSearchAction
import sh.amux.features.FilesSearchScreen
import sh.amux.features.FilesSearchState
import sh.amux.features.FolderAction
import sh.amux.features.FolderScreen
import sh.amux.features.FolderScreenState
import sh.amux.uiview.FileLink
import sh.amux.uiview.FilesProblem
import sh.amux.uiview.FolderChoice

/**
 * One route's hold on a look through files, taken when remembered and
 * released when forgotten. Every folder page, search and file of one agent
 * or device shares the look, so one already open is there in the first frame.
 */
private class FilesHold(
    private val stores: StoreBundle,
    private val of: FilesOf,
    private val scope: CoroutineScope,
) : RememberObserver {
    var held: Result<FilesLease>? by mutableStateOf(stores.leaseCachedFiles(of)?.let { Result.success(it) })
        private set

    private var opening: Job? = null

    override fun onRemembered() {
        if (held != null) return
        opening = scope.launch {
            held = try {
                Result.success(stores.acquireFiles(of))
            } catch (f: RuntimeFailure) {
                Result.failure(f)
            }
        }
    }

    override fun onForgotten() = release()

    override fun onAbandoned() = release()

    private fun release() {
        opening?.cancel()
        opening = null
        held?.getOrNull()?.release()
    }
}

/** The look through [of]'s files, null until it is open; [retryNonce] opens it again after a failure. */
@Composable
internal fun rememberFilesLease(stores: StoreBundle, of: FilesOf, retryNonce: Int = 0): Result<FilesLease>? {
    val profileReady by stores.profileReady.collectAsState()
    val profileVersion by stores.profileVersion.collectAsState()
    val scope = rememberCoroutineScope()
    val hold = remember(stores, of, profileReady, profileVersion, retryNonce) {
        FilesHold(stores = stores, of = of, scope = scope)
    }
    return hold.held
}

/** Why a look could not be opened, as its page says any other problem. */
internal val Result<FilesLease>.problem: FilesProblem?
    get() = exceptionOrNull()?.let { FilesProblem.Failed(it.failureDescription) }

/** What to call the device whose files these are. */
@Composable
internal fun deviceName(stores: StoreBundle, of: FilesOf): String {
    val host = remember(of) { HostId.fromBytes(of.host) }
    val name by stores.hosts.state.collectPart(host) { hosts -> host?.let(hosts::host)?.name }
    return name.orEmpty()
}

/** Goes to the folder at [path]: back to its page when it is under this one, else on to it. */
internal fun Router.toFolder(of: FilesOf, path: String, root: String?) {
    val page = Route.Folder(of, path)
    val top = Route.Folder(of)
    returnTo(if (path == root && page !in snapshot.currentStack) top else page)
}

/** One folder of an agent's files, or of a device's; the top one when [path] is null. */
@Composable
internal fun FolderRoute(of: FilesOf, path: String?, stores: StoreBundle, router: Router) {
    val scope = rememberCoroutineScope()
    var opens by remember { mutableIntStateOf(0) }
    val lease = rememberFilesLease(stores, of, retryNonce = opens)
    val files = lease?.getOrNull()?.model
    val look = files?.state?.collectAsState()?.value ?: FilesState()
    val asked = path ?: look.root
    LaunchedEffect(files, asked) { if (asked != null) files?.browse(asked) }
    val branch by stores.fleet.state.collectPart(of) { fleet -> of.agent?.let(fleet::row)?.card?.branch }
    val page = asked?.let(look.folders::get)
    val device = deviceName(stores, of)
    FolderScreen(
        state = FolderScreenState(
            device = device,
            page = page,
            branch = branch,
            problem = lease?.problem ?: look.problem,
            startsAgents = of.agent == null,
        ),
        onAction = { action ->
            when (action) {
                FolderAction.Back -> router.pop()
                FolderAction.Search -> page?.let { router.push(Route.FilesSearch(of, it.path)) }
                FolderAction.Refresh -> if (files == null) opens += 1 else scope.launch { files.refresh() }
                is FolderAction.OpenFolder -> router.toFolder(of, action.path, look.root)
                is FolderAction.OpenFile -> router.push(Route.File(of, FileLink(action.path, line = null, lastLine = null)))
                is FolderAction.NewAgentHere -> HostId.fromBytes(of.host)?.let { host ->
                    val row = page?.rows?.firstOrNull { it.path == action.path }
                    router.push(
                        Route.NewAgent(
                            host = host,
                            folder = FolderChoice(
                                path = action.path,
                                shown = if (row == null && page != null) page.shown else action.path,
                                name = emptyList(),
                                takes = true,
                                inRepository = page?.repository == true || row?.repository == true,
                                mark = null,
                            ),
                        ),
                    )
                }
            }
        },
    )
}

/** The search over an agent's or a device's files, from the folder it was opened on. */
@Composable
internal fun FilesSearchRoute(of: FilesOf, folder: String, stores: StoreBundle, router: Router) {
    val lease = rememberFilesLease(stores, of)
    val files = lease?.getOrNull()?.model
    val look = files?.state?.collectAsState()?.value ?: FilesState()
    var words by rememberSaveable { mutableStateOf("") }
    LaunchedEffect(files, words) { files?.search(folder, words) }
    val close = {
        files?.stopSearching()
        router.pop()
        Unit
    }
    BackHandler(onBack = close)
    FilesSearchScreen(
        state = FilesSearchState(
            device = deviceName(stores, of),
            words = words,
            repository = look.folders.values.firstOrNull { it.path == folder }?.repository ?: true,
            // What an earlier search found is not this one's, before anything is typed.
            found = look.found?.takeIf { words.isNotBlank() || it.words.isBlank() },
        ),
        onAction = { action ->
            when (action) {
                FilesSearchAction.Close -> close()
                is FilesSearchAction.Type -> words = action.words
                is FilesSearchAction.OpenFolder -> router.push(Route.Folder(of, action.path))
                is FilesSearchAction.OpenFile -> router.push(Route.File(of, FileLink(action.path, action.line, lastLine = null)))
                is FilesSearchAction.ShowAll -> files?.showAllFound(action.path)
            }
        },
    )
}
