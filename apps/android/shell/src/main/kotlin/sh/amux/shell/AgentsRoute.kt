package sh.amux.shell

import android.content.Context
import androidx.activity.compose.BackHandler
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalContext
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import sh.amux.core.runtime.AccountId
import sh.amux.core.runtime.AccountRegistry
import sh.amux.core.runtime.HostId
import sh.amux.core.runtime.StoreBundle
import sh.amux.features.NetworkSight
import sh.amux.features.AgentsHome
import sh.amux.features.HomeAction
import sh.amux.features.HomeScope
import sh.amux.uiview.FleetFilter
import sh.amux.appvalues.RelayLink

private val NO_FILTER = FleetFilter(words = "", only = null)
private const val FLEET_PREFS = "fleet"
private const val SHOWS_WORKING = "showsWorking"

/**
 * The agents list: the fleet on the Agents tab, or its settled agents on a
 * page of their own when [scope] is [HomeScope.Closed].
 *
 * [backEnabled] is false while a sheet over the list takes the back gesture.
 */
@Composable
internal fun AgentsRoute(
    scope: HomeScope,
    stores: StoreBundle,
    accounts: AccountRegistry,
    router: Router,
    offerNotifications: Boolean,
    signingIn: Boolean,
    dismissed: Set<String> = emptySet(),
    backEnabled: Boolean,
    networkSight: NetworkSight = NetworkSight.Looking,
    onAction: (ShellAction) -> Unit,
) {
    val coroutineScope = rememberCoroutineScope()
    val fleet by stores.fleet.state.collectAsState()
    // Ages and working times count while the list is on screen, a second at
    // a time as on the iPhone and the Mac; otherwise they stood still until
    // some row changed.
    LaunchedEffect(stores.fleet) {
        while (true) {
            delay(1_000L)
            stores.fleet.refreshOrder()
        }
    }
    val hosts by stores.hosts.state.collectAsState()
    val usage by stores.usage.state.collectPart { it.usage }
    ReadsUsage(stores)
    val registry by accounts.state.collectAsState()
    // Whether the agents at work are listed, kept across launches: they are
    // not news until they stop, so the list leaves them out until asked.
    val prefs = LocalContext.current.getSharedPreferences(FLEET_PREFS, Context.MODE_PRIVATE)
    var showsWorking by remember { mutableStateOf(prefs.getBoolean(SHOWS_WORKING, false)) }
    val state = remember(fleet, hosts, usage, registry, offerNotifications, signingIn, scope, networkSight, showsWorking, dismissed) {
        AgentsMappers.toAgentsHomeState(
            fleet = fleet,
            hosts = hosts,
            registry = registry,
            nowMs = stores.hosts.nowMs,
            offerNotifications = offerNotifications,
            signingIn = signingIn,
            scope = scope,
            networkSight = networkSight,
        ).copy(showsWorking = showsWorking, dismissed = dismissed, usage = usage)
    }
    var searchExpanded by rememberSaveable { mutableStateOf(false) }
    val filtered = fleet.filter != NO_FILTER

    // Back closes the search and clears what it filtered before it leaves the list.
    BackHandler(enabled = backEnabled && scope == HomeScope.Fleet && (searchExpanded || filtered)) {
        searchExpanded = false
        if (stores.fleet.snapshot.filter != NO_FILTER) {
            stores.filterFleet(NO_FILTER)
        }
    }

    val handle = remember(stores, accounts, router, coroutineScope, onAction) {
        val rest = homeActions(stores, accounts, router, coroutineScope, onAction)
        val each: (HomeAction) -> Unit = { action ->
            if (action is HomeAction.ShowWorking) {
                showsWorking = action.shown
                prefs.edit().putBoolean(SHOWS_WORKING, action.shown).apply()
            } else {
                rest(action)
            }
        }
        each
    }
    AgentsHome(
        state = state,
        onAction = handle,
        searchExpanded = searchExpanded,
        onSearchExpandedChange = { searchExpanded = it },
        onPreviewDelete = { agent -> stores.deleteWarning(agent) },
        validateAgentName = ::validateAgentName,
    )
}

private fun homeActions(
    stores: StoreBundle,
    accounts: AccountRegistry,
    router: Router,
    coroutineScope: CoroutineScope,
    onAction: (ShellAction) -> Unit,
): (HomeAction) -> Unit = { action ->
    when (action) {
        is HomeAction.Open -> router.push(Route.Conversation(action.agent))
        is HomeAction.Filter -> stores.filterFleet(action.filter)
        is HomeAction.Pin -> {
            coroutineScope.launch { stores.pin(action.agent) }
        }
        is HomeAction.Unfile -> {
            coroutineScope.launch { stores.unfile(action.agent) }
        }
        is HomeAction.Settle -> {
            coroutineScope.launch { stores.close(action.agent) }
        }
        is HomeAction.CancelSettle -> {
            coroutineScope.launch { stores.cancelClose(action.agent) }
        }
        is HomeAction.Rename -> {
            coroutineScope.launch { stores.rename(action.name, action.agent) }
        }
        is HomeAction.Delete -> {
            coroutineScope.launch { stores.delete(action.agent, action.discardingChanges) }
        }
        HomeAction.ShowSettled -> router.push(Route.Settled)
        HomeAction.NewAgent -> router.push(Route.NewAgent)
        HomeAction.OpenAccountMenu -> router.openAccountSheet()
        is HomeAction.SwitchAccount -> {
            router.dismissAccountSheet()
            onAction(ShellAction.SelectAccount(AccountId(action.accountId)))
        }
        HomeAction.AddAccount -> {
            router.dismissAccountSheet()
            onAction(ShellAction.AddAccount)
        }
        HomeAction.SignIn -> {
            val selectedEntry = accounts.state.value.selectedAccount
            val expired = stores.fleet.snapshot.relay == RelayLink.SIGN_IN_AGAIN
            if (selectedEntry != null && (!selectedEntry.signedIn || expired)) {
                onAction(ShellAction.SignInAgain(selectedEntry.id))
            } else {
                onAction(ShellAction.SignIn)
            }
        }
        is HomeAction.SignInAgain -> {
            router.dismissAccountSheet()
            onAction(ShellAction.SignInAgain(AccountId(action.accountId)))
        }
        HomeAction.Subscribe -> {
            router.push(Route.Paywall(router.snapshot.tab))
            onAction(ShellAction.Subscribe)
        }
        HomeAction.OpenSettings -> {
            router.dismissAccountSheet()
            router.push(Route.Settings)
        }
        HomeAction.OpenUsage -> router.push(Route.Usage())
        is HomeAction.Pair -> {
            HostId.fromBytes(action.hostId)?.let { id -> router.presentPairing(PairingModal.Device(id)) }
        }
        HomeAction.SendInstallLink -> onAction(ShellAction.SendInstallLink)
        HomeAction.OpenWifiSettings -> onAction(ShellAction.OpenWifiSettings)
        HomeAction.LookAgain -> onAction(ShellAction.LookOnNetworkAgain)
        HomeAction.TurnOnNotifications -> onAction(ShellAction.TurnOnNotifications)
        is HomeAction.Dismiss -> onAction(ShellAction.Dismiss(action.key))
        is HomeAction.Forget -> onAction(ShellAction.Forget(action.keys))
        HomeAction.OpenHosts -> router.selectTab(Tab.Hosts)
        HomeAction.Refresh -> stores.fleet.refreshOrder()
        HomeAction.Back -> router.pop()
        // The route keeps it, before this is reached.
        is HomeAction.ShowWorking -> Unit
    }
}
