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
import sh.amux.words.isBlank

/**
 * The new-agent screens' stores the screen comes back to: ones whose agent
 * was not made, with the reason, since the screen goes as the person presses
 * start; and ones left with a first message written and not sent. Several
 * starts can be under way, so each refused one waits its turn, oldest first,
 * ahead of what was only left.
 */
internal class NewAgentHold(val scope: CoroutineScope) {
    private val refused = ArrayDeque<Pair<NewAgentSource?, NewAgentStore>>()
    private val left = ArrayDeque<Pair<NewAgentSource?, NewAgentStore>>()

    fun keepRefused(source: NewAgentSource?, store: NewAgentStore) {
        refused.addLast(source to store)
    }

    fun keepLeft(source: NewAgentSource?, store: NewAgentStore) {
        left.addLast(source to store)
    }

    /** The store reading [source] for the screen to come back to, if one waits. */
    fun take(source: NewAgentSource?): NewAgentStore? {
        for (kept in listOf(refused, left)) {
            val at = kept.indexOfFirst { it.first === source }
            if (at >= 0) return kept.removeAt(at).second
        }
        return null
    }
}

/** Starting a new agent: choosing a computer, a provider and a folder. */
@Composable
internal fun NewAgentRoute(
    route: Route.NewAgent,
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
        if (store === returned) {
            // Asked for in a folder, what was left unsent goes there.
            route.host?.let(store::selectHost)
            route.folder?.let { store.chooseDirectory(it.path, it.inRepository) }
            return@LaunchedEffect
        }
        store.open(
            hosts = hosts.hosts,
            initialHost = route.host,
            rows = fleet.rows,
            folder = route.folder,
        )
    }
    LaunchedEffect(store, hosts.hosts) {
        store.syncHosts(hosts.hosts)
    }
    LaunchedEffect(store, fleet.rows) {
        store.remember(fleet.rows)
    }
    // The screen goes as its agent is sent for, which leaves nothing unsent.
    var sent by remember(store) { mutableStateOf(false) }
    DisposableEffect(store) {
        onDispose {
            store.close()
            if (!sent && !store.state.value.message.isBlank) hold.keepLeft(source, store)
        }
    }

    val state by store.state.collectAsState()

    // The chat opens at the press, the first message drawn as sent, while
    // the agent is made behind it. If it is not, the person comes back here
    // with everything as they left it, and why.
    fun start() {
        val agent = store.start() ?: return
        sent = true
        val chat = Route.Conversation(agent)
        var refused = false
        stores.awaitStart(agent, made = store::started) {
            refused = true
            hold.keepRefused(source, store)
            val shown = router.close(chat)
            if (shown || router.snapshot.topRoute == null) router.push(Route.NewAgent())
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
            if (!refused && router.close(route)) router.push(chat)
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

    val screenState = remember(state) { NewAgentMappers.toNewAgentScreenState(state = state, nowMs = stores.hosts.nowMs) }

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
                is NewAgentAction.ChooseDirectory -> store.chooseDirectory(action.path, action.inRepository)
                is NewAgentAction.SearchFolders -> store.searchFolders(action.words)
                is NewAgentAction.WalkTo -> store.walkTo(action.path)
                is NewAgentAction.PinFolder -> store.pinFolder(action.path, action.pinned)
                is NewAgentAction.RemoveFolder -> store.removeFolder(action.path)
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
