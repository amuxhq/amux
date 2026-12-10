package sh.amux.shell

import android.net.Uri
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.runtime.Composable
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalContext
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.launch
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

/** Starting a new agent: choosing a computer, a provider and a folder. */
@Composable
internal fun NewAgentRoute(
    stores: StoreBundle,
    router: Router,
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
    val store = remember(stores, source, bridge) {
        NewAgentStore(
            source = source,
            scope = coroutineScope,
            bridge = bridge,
        )
    }

    LaunchedEffect(store) {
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

    LaunchedEffect(state.created) {
        val createdKey = state.created ?: return@LaunchedEffect
        // The first message went with the agent; one that did not go waits
        // in its composer, which says why.
        state.trouble?.let { trouble -> stores.firstMessageTrouble(createdKey, trouble) }
        router.pop()
        router.push(Route.Conversation(createdKey))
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
                NewAgentAction.Start -> store.start()
                is NewAgentAction.ContinueChat -> store.continueChat(
                    action.session?.let { session -> state.outsideChats.firstOrNull { it.session == session } },
                )
            }
        },
    )
}
