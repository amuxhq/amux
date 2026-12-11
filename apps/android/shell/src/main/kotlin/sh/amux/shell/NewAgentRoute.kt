package sh.amux.shell

import android.net.Uri
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.runtime.Composable
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalContext
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.launch
import sh.amux.core.runtime.RuntimeFailure
import sh.amux.core.runtime.Bridge
import sh.amux.features.AttachChoice
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import sh.amux.core.runtime.HostId
import sh.amux.core.runtime.NewAgentBridge
import sh.amux.core.runtime.NewAgentSource
import sh.amux.core.runtime.NewAgentStore
import sh.amux.core.runtime.StoreBundle
import sh.amux.core.runtime.asNewAgentSource
import sh.amux.features.NewAgentAction
import sh.amux.features.NewAgentScreen

/**
 * The new-agent screens' stores, kept while the agents they started are
 * made: the screen goes as the person presses start, and comes back as they
 * left it, with the reason, if the agent is not made. Several starts can be
 * under way, so each refused one waits its turn, oldest first.
 */
internal class NewAgentHold(val scope: CoroutineScope) {
    private val returning = ArrayDeque<Pair<NewAgentSource?, NewAgentStore>>()

    fun keep(source: NewAgentSource?, store: NewAgentStore) {
        returning.addLast(source to store)
    }

    /** The oldest store left for the screen to come back to that reads [source]. */
    fun take(source: NewAgentSource?): NewAgentStore? {
        val at = returning.indexOfFirst { it.first === source }
        if (at < 0) return null
        return returning.removeAt(at).second
    }
}

/** Starting a new agent: choosing a computer, a provider and a folder. */
@Composable
internal fun NewAgentRoute(
    stores: StoreBundle,
    router: Router,
    hold: NewAgentHold,
    sourceProvider: ((StoreBundle) -> NewAgentSource?)?,
    bridge: NewAgentBridge,
) {
    val coroutineScope = rememberCoroutineScope()
    val profileVersion by stores.profileVersion.collectAsState()
    val fleet by stores.fleet.state.collectAsState()
    val hosts by stores.hosts.state.collectAsState()
    val source = remember(stores, profileVersion, sourceProvider) {
        sourceProvider?.invoke(stores) ?: stores.profile?.asNewAgentSource()
    }
    val returned = remember(stores, source) { hold.take(source) }
    val store = remember(stores, source, bridge) {
        // Its scope is the shell's, for a store kept to come back to.
        returned ?: NewAgentStore(
            source = source,
            scope = hold.scope,
            bridge = bridge,
        )
    }

    LaunchedEffect(store) {
        if (store === returned) return@LaunchedEffect
        store.open(
            hosts = hosts.hosts,
            rows = fleet.rows,
        )
    }
    LaunchedEffect(store, hosts.hosts) {
        store.syncHosts(hosts.hosts)
    }
    LaunchedEffect(store, fleet.rows) {
        store.remember(fleet.rows)
    }
    DisposableEffect(store) {
        onDispose { store.close() }
    }

    val state by store.state.collectAsState()

    // The chat opens at the press, the first message drawn as sent, while
    // the agent is made behind it. If it is not, the person comes back here
    // with everything as they left it, and why.
    fun start() {
        val agent = store.start() ?: return
        val chat = Route.Conversation(agent)
        var refused = false
        stores.awaitStart(agent, made = store::started) {
            refused = true
            hold.keep(source, store)
            val shown = router.close(chat)
            if (shown || router.snapshot.topRoute == null) router.push(Route.NewAgent)
        }
        // Its chat is opened before the route shows, so the route draws the
        // first message from its first frame rather than an empty page.
        hold.scope.launch {
            val lease = try {
                stores.acquireChat(agent)
            } catch (_: RuntimeFailure) {
                null
            }
            // A refusal that came first already brought the person back
            // here, and one who went elsewhere meanwhile stays there.
            if (!refused && router.close(Route.NewAgent)) router.push(chat)
            lease?.release()
        }
    }

    val context = LocalContext.current
    // Where the picked photo or file goes in the message: the caret as the
    // picker opened, counted as the message's text counts.
    var attachAt by remember { mutableStateOf<Int?>(null) }
    fun take(uri: Uri?, isPhoto: Boolean) {
        if (uri == null) return
        coroutineScope.launch(start = CoroutineStart.UNDISPATCHED) {
            ShellPlatform.readPicked(
                context = context,
                uri = uri,
                isPhoto = isPhoto,
                refuses = { name, _, size -> size > Bridge.attachmentLimit && store.refuse(name) },
                notRead = store::notRead,
            )?.let { picked -> store.take(picked, attachAt) }
        }
    }
    val photoPicker = rememberLauncherForActivityResult(ActivityResultContracts.PickVisualMedia()) { take(it, isPhoto = true) }
    val filePicker = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { take(it, isPhoto = false) }

    val screenState = remember(state) { NewAgentMappers.toNewAgentScreenState(state = state) }

    NewAgentScreen(
        state = screenState,
        pastesAsAttachment = store::pastesAsAttachment,
        onAction = { action ->
            when (action) {
                NewAgentAction.Back -> router.pop()
                is NewAgentAction.SelectHost -> {
                    HostId.fromBytes(action.hostId)?.let(store::selectHost)
                }
                is NewAgentAction.SelectProvider -> store.selectProvider(action.provider)
                is NewAgentAction.SetBrowsing -> store.setBrowsing(action.open)
                is NewAgentAction.ChooseDirectory -> store.chooseDirectory(action.path)
                is NewAgentAction.UpdateQuery -> store.updateQuery(action.query)
                is NewAgentAction.UpdateTypedPath -> store.updateTypedPath(action.path)
                is NewAgentAction.PinFolder -> store.pinFolder(action.directory, action.pinned)
                is NewAgentAction.RemoveFolder -> store.removeFolder(action.directory)
                is NewAgentAction.PickSetting -> store.pick(action.pick)
                is NewAgentAction.SetNewWorktree -> store.setNewWorktree(action.enabled)
                is NewAgentAction.UpdateName -> store.updateName(action.name)
                is NewAgentAction.Compose -> store.compose(action.message)
                is NewAgentAction.Attach -> {
                    attachAt = action.at
                    when (action.choice) {
                        AttachChoice.Photo -> photoPicker.launch(
                            PickVisualMediaRequest(ActivityResultContracts.PickVisualMedia.ImageOnly),
                        )
                        AttachChoice.File -> filePicker.launch(arrayOf("*/*"))
                    }
                }
                NewAgentAction.Start -> start()
            }
        },
    )
}
