package sh.amux.shell

import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import sh.amux.appvalues.PairTarget
import sh.amux.core.runtime.HostId
import sh.amux.core.runtime.StoreBundle
import sh.amux.features.PairingAction
import sh.amux.features.PairingModalSheet

/** Closes the pairing sheet, withdrawing an ask still waiting. */
internal fun dismissPairing(stores: StoreBundle, router: Router) {
    stores.leavePairing()
    router.dismissPairing()
}

/**
 * Pairing over every screen: asking the device the sheet is for, or taking up
 * a pairing link once the account it needs is signed in. Putting the sheet
 * away withdraws a pairing still going on.
 */
@Composable
internal fun PairingHost(
    routerState: RouterState,
    router: Router,
    stores: StoreBundle,
    signedIn: Boolean,
    signingIn: Boolean,
    reportOpen: Boolean,
    onAction: (ShellAction) -> Unit,
) {
    val pairing by stores.pairing.state.collectAsState()
    val profileReady by stores.profileReady.collectAsState()
    val found by stores.hosts.state.collectPart { it.hosts + it.ready + it.ignored }
    val modal = routerState.pairing
    val known = modal?.let { wanted -> found.firstOrNull { it.hostId == wanted.device.bytes } }
    val needsAccount = modal is PairingModal.Link && !signedIn &&
        HostsMappers.invitationNeedsAccount(modal.invitation, listOfNotNull(known))

    LaunchedEffect(modal, stores, profileReady, needsAccount) {
        when {
            modal == null -> stores.leavePairing()
            // A sheet drawn again, as the phone turns, goes on with the
            // pairing it has.
            !needsAccount && pairing.target != modal.target -> ask(stores, modal)
        }
    }

    if (reportOpen || !routerState.showsPairing || modal == null) return
    PairingModalSheet(
        state = HostsMappers.toPairingSheetState(
            pairing = pairing,
            modal = modal,
            signedIn = signedIn,
            signingIn = signingIn,
            known = known,
        ),
        onAction = { action ->
            when (action) {
                is PairingAction.Agree -> stores.agreeToPair(introduce = action.introduce)
                PairingAction.Again -> ask(stores, modal)
                PairingAction.Close -> dismissPairing(stores, router)
                PairingAction.SignIn -> onAction(ShellAction.SignIn)
                // The device is paired from Devices once this phone is signed
                // in to the same account, where it shows as Relayed.
                PairingAction.PairThroughAccount -> {
                    dismissPairing(stores, router)
                    router.selectTab(Tab.Hosts)
                    if (!signedIn && !signingIn) onAction(ShellAction.SignIn)
                }
                PairingAction.Subscribe -> {
                    router.push(Route.Paywall(routerState.tab))
                    onAction(ShellAction.Subscribe)
                }
            }
        },
    )
}

private fun ask(stores: StoreBundle, modal: PairingModal) {
    when (modal) {
        is PairingModal.Device -> stores.pair(modal.host)
        is PairingModal.Link -> stores.pairLink(modal.invitation.link, modal.invitation.name)
    }
}

private val PairingModal.device: HostId
    get() = when (this) {
        is PairingModal.Device -> host
        is PairingModal.Link -> invitation.host
    }

private val PairingModal.target: PairTarget
    get() = when (this) {
        is PairingModal.Device -> PairTarget.Device(host.bytes)
        is PairingModal.Link -> PairTarget.Link(invitation.link)
    }
