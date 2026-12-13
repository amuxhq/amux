package sh.amux.shell

import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalContext
import androidx.lifecycle.compose.LifecycleResumeEffect
import kotlinx.coroutines.launch
import sh.amux.core.runtime.FilesOf
import sh.amux.core.runtime.HostId
import sh.amux.core.runtime.StoreBundle
import sh.amux.features.HostPage
import sh.amux.features.HostPageAction
import sh.amux.features.HostsAction
import sh.amux.features.HostsTab

/** The Devices tab: the paired ones, the ones ready to pair, and the ignored. */
@Composable
internal fun HostsRoute(
    stores: StoreBundle,
    router: Router,
    onAction: (ShellAction) -> Unit,
) {
    val hosts by stores.hosts.state.collectAsState()
    val state = remember(hosts) { HostsMappers.toHostsTabState(hosts = hosts, nowMs = stores.hosts.nowMs) }
    // Looked at only while it is really in front of somebody, which a
    // composed screen is not while the app is away.
    LifecycleResumeEffect(stores) {
        stores.lookAtDevices(true)
        onPauseOrDispose { stores.lookAtDevices(false) }
    }
    HostsTab(
        state = state,
        onAction = { action ->
            when (action) {
                is HostsAction.Open -> {
                    HostId.fromBytes(action.hostId)?.let { id -> router.push(Route.Host(id)) }
                }
                is HostsAction.Pair -> {
                    HostId.fromBytes(action.hostId)?.let { id -> router.presentPairing(PairingModal.Device(id)) }
                }
                is HostsAction.Ignore -> {
                    HostId.fromBytes(action.hostId)?.let { id -> stores.ignore(id, action.ignored) }
                }
                HostsAction.Subscribe -> {
                    router.push(Route.Paywall(Tab.Hosts))
                    onAction(ShellAction.Subscribe)
                }
            }
        },
    )
}

/** One device's page: how it stands with this phone, and pairing, ignoring or unpairing it. */
@Composable
internal fun HostRoute(
    host: HostId,
    stores: StoreBundle,
    router: Router,
    onAction: (ShellAction) -> Unit,
) {
    val context = LocalContext.current
    val hosts by stores.hosts.state.collectAsState()
    val offers by stores.offers.state.collectAsState()

    // The page shows the computer's fingerprint, which comes with the roster.
    LaunchedEffect(stores) {
        if (stores.hosts.snapshot.roster == null) {
            stores.refreshRoster()
        }
    }

    val routeScope = rememberCoroutineScope()
    var unpairFailure by remember(host) { mutableStateOf<String?>(null) }
    val state = remember(host, hosts, offers, unpairFailure) {
        HostsMappers.toHostPageState(
            hostId = host,
            hosts = hosts,
            offers = offers,
            nowMs = stores.hosts.nowMs,
            unpairFailure = unpairFailure,
        )
    }
    HostPage(
        state = state,
        onAction = { action ->
            when (action) {
                HostPageAction.Back -> router.pop()
                is HostPageAction.Pair -> {
                    HostId.fromBytes(action.hostId)?.let { id -> router.presentPairing(PairingModal.Device(id)) }
                }
                is HostPageAction.Ignore -> {
                    HostId.fromBytes(action.hostId)?.let { id ->
                        stores.ignore(id, action.ignored)
                        if (action.ignored) router.pop()
                    }
                }
                // The page leaves once it is done, or stays to say why not.
                is HostPageAction.Revoke -> {
                    HostId.fromBytes(action.hostId)?.let { id ->
                        routeScope.launch {
                            stores.unpair(id, othersToo = action.othersToo)
                                .onSuccess { router.pop() }
                                .onFailure { unpairFailure = it.message.orEmpty() }
                        }
                    }
                }
                is HostPageAction.BrowseFiles -> router.push(Route.Folder(FilesOf(host.bytes)))
                HostPageAction.DismissFailure -> unpairFailure = null
                HostPageAction.Subscribe -> {
                    router.push(Route.Paywall(router.snapshot.tab))
                    onAction(ShellAction.Subscribe)
                }
                is HostPageAction.OfferSignIn -> {
                    HostId.fromBytes(action.hostId)?.let { id ->
                        stores.hosts.snapshot.host(id)?.let { hostView ->
                            stores.offerAccount(hostView)
                        }
                    }
                }
                is HostPageAction.CopyAddress -> {
                    ShellPlatform.copyToClipboard(context, action.address)
                }
                is HostPageAction.CopyFingerprint -> {
                    ShellPlatform.copyToClipboard(context, action.fingerprint)
                }
            }
        },
    )
}
