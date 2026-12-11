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
import kotlinx.coroutines.launch
import sh.amux.core.runtime.FileSession
import sh.amux.core.runtime.StoreBundle
import sh.amux.core.runtime.failureDescription
import sh.amux.features.FileAction
import sh.amux.features.FileScreen
import sh.amux.features.FileScreenState
import sh.amux.uiview.FileLink
import sh.amux.uistate.AgentKey

/**
 * A file an agent named, pushed over its chat, or over another file that
 * links to it. It is read off the agent's computer as the page opens.
 *
 * The route holds its own lease on the chat, which carries the read and
 * stays open under the page, so going back finds it as it was left.
 */
@Composable
internal fun FileRoute(
    agent: AgentKey,
    link: FileLink,
    stores: StoreBundle,
    router: Router,
) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var opens by remember { mutableIntStateOf(0) }
    // Asked to read again while the chat would not open: read once it does.
    var owed by remember { mutableStateOf(false) }
    val opened = rememberChatLease(stores = stores, agent = agent, retryNonce = opens)
    val model = opened?.getOrNull()?.model
    val session = remember(link) { FileSession(link = link, scope = scope) }
    val read by session.state.collectAsState()
    // A chat opened again under the page, as after the runtime restarts,
    // leaves a file already read as it is.
    LaunchedEffect(session, model) {
        if (model != null && (owed || session.state.value.page == null)) {
            owed = false
            session.read(model)
        }
    }
    FileScreen(
        state = FileScreenState(
            link = link,
            page = read.page,
            reading = read.reading,
            failure = read.failure ?: opened?.exceptionOrNull()?.failureDescription,
        ),
        onAction = { action ->
            when (action) {
                FileAction.Back -> router.pop()
                FileAction.ReadAgain -> if (model != null) {
                    session.read(model)
                } else {
                    owed = true
                    opens += 1
                }
                is FileAction.Share -> scope.launch { ShellPlatform.sharePage(context, action.page) }
                is FileAction.OpenLink -> ShellPlatform.openExternalLink(context, action.link)
                is FileAction.OpenFile -> {
                    val page = PreviewEntry.forFile(action.link, sh.amux.core.runtime.Bridge::opensAsPage)
                    router.push(if (page != null) Route.Browser(agent, page) else Route.File(agent, action.link))
                }
            }
        },
    )
}
