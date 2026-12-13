package sh.amux.shell

import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalContext
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.launch
import sh.amux.core.runtime.Bridge
import sh.amux.core.runtime.ChatModel
import sh.amux.core.runtime.FileSession
import sh.amux.core.runtime.FileSessionState
import sh.amux.core.runtime.FilesState
import sh.amux.core.runtime.StoreBundle
import sh.amux.features.FileAction
import sh.amux.features.FilePick
import sh.amux.features.FileScreen
import sh.amux.features.FileScreenState
import sh.amux.features.ReviewPlace
import sh.amux.uiview.FilesProblem

/**
 * A file off an agent's folder or a device, opened from a folder, a search,
 * a chat that named it, the review, or another file that links to it. It is
 * read as the page opens; one read before is shown at once while it is read
 * again, so coming back finds it where it was left.
 */
@Composable
internal fun FileRoute(route: Route.File, stores: StoreBundle, router: Router) {
    val of = route.of
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var opens by remember { mutableIntStateOf(0) }
    val lease = rememberFilesLease(stores, of, retryNonce = opens)
    val files = lease?.getOrNull()?.model
    val look = files?.state?.collectAsState()?.value ?: FilesState()
    // The review names files from the top of the repository, which the look has to say first.
    val root = look.root
    val link = when {
        !route.fromTop -> route.link
        root == null -> null
        else -> route.link.copy(path = "${root.trimEnd('/')}/${route.link.path}")
    }
    val session = remember(link, files) { if (link == null || files == null) null else FileSession(link, files, scope) }
    val read = session?.state?.collectAsState()?.value ?: FileSessionState()
    LaunchedEffect(session) { session?.read() }
    var unshared by remember { mutableStateOf<FilesProblem?>(null) }

    val chat = of.agent?.let { rememberChatLease(stores = stores, agent = it)?.getOrNull()?.model }
    val takesReplies = takesReplies(chat)
    val page = read.page
    FileScreen(
        state = FileScreenState(
            link = route.link,
            device = deviceName(stores, of),
            page = page,
            marks = page?.let { look.marks[it.path] },
            problem = read.problem ?: lease?.problem ?: look.problem.takeIf { link == null },
            unshared = unshared,
            pick = if (takesReplies) FilePick.Message else FilePick.Copy,
            marksLink = !route.fromTop,
        ),
        onAction = { action ->
            when (action) {
                FileAction.Back -> router.pop()
                FileAction.Refresh -> when {
                    files == null -> opens += 1
                    session == null -> scope.launch { files.refresh() }
                    else -> session.read()
                }
                is FileAction.OpenFolder -> router.toFolder(of, action.path, root)
                is FileAction.Share -> scope.launch {
                    unshared = files?.let { ShellPlatform.sharePage(context, action.page, save = it::save) }
                }
                is FileAction.Review -> of.agent?.let { agent ->
                    if (route.fromTop) router.pop() else router.push(Route.Review(agent, ReviewPlace(action.page.place, action.line)))
                }
                is FileAction.AddToMessage -> {
                    val lines = action.lines
                    chat?.refer(Bridge.fileReference(action.page.place, lines.first.toUInt(), lines.last.toUInt()))
                    of.agent?.let { router.returnTo(Route.Conversation(it)) }
                }
                is FileAction.Copy -> ShellPlatform.copyToClipboard(context, action.text)
                is FileAction.OpenLink -> ShellPlatform.openExternalLink(context, action.link)
                is FileAction.OpenFile -> router.push(Route.File(of, action.link))
            }
        },
    )
}

@Composable
private fun takesReplies(chat: ChatModel?): Boolean {
    if (chat == null) return false
    val takes by remember(chat) { chat.state.map { it.takesReplies }.distinctUntilChanged() }
        .collectAsState(initial = chat.state.value.takesReplies)
    return takes
}
