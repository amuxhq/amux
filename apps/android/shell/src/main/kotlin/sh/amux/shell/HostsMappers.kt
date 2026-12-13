package sh.amux.shell

import sh.amux.core.runtime.HostId
import sh.amux.core.runtime.HostsState
import sh.amux.core.runtime.PairingInvitation
import sh.amux.core.runtime.PairingState
import sh.amux.core.runtime.PairingStore
import sh.amux.core.runtime.SignInOffersState
import sh.amux.features.HostPageState
import sh.amux.features.HostsTabState
import sh.amux.features.PairingPhaseUi
import sh.amux.features.PairingSheetState
import sh.amux.appvalues.AccountBinding
import sh.amux.appvalues.HostView
import sh.amux.words.label
import sh.amux.words.name
import sh.amux.words.online

/** Pure mappers from the hosts and pairing stores to the Computers tab, a computer's page and the pairing sheet. */
object HostsMappers {
    fun toHostsTabState(hosts: HostsState, nowMs: Long): HostsTabState = HostsTabState(
        hosts = hosts.hosts,
        ready = hosts.ready,
        ignored = hosts.ignored,
        accountPro = hosts.account?.pro,
        awayHostName = hosts.awayHost?.name,
        nowMs = nowMs,
    )

    fun toHostPageState(
        hostId: HostId,
        hosts: HostsState,
        offers: SignInOffersState,
        nowMs: Long,
        unpairFailure: String? = null,
    ): HostPageState {
        val host = hosts.known(hostId)
        val fingerprint = hosts.roster?.peers?.firstOrNull { it.hostId == hostId.bytes }?.fingerprint
        val canOffer = hosts.account?.binding == AccountBinding.SIGNED_IN &&
            host != null &&
            host.signedIn == false &&
            host.online
        return HostPageState(
            host = host,
            fingerprint = fingerprint,
            unpairFailure = unpairFailure,
            nowMs = nowMs,
            canOfferSignIn = canOffer,
            offeringSignIn = offers.answering == hostId.bytes,
        )
    }

    /**
     * An addressless QR invitation (e.g. from an IPv6-only LAN) can still dial
     * directly without an account once this network has shown the device.
     */
    fun invitationNeedsAccount(
        invitation: PairingInvitation,
        found: List<HostView>,
    ): Boolean =
        invitation.needsAnAccount && found.none { it.hostId == invitation.host.bytes && it.addrs.isNotEmpty() }

    fun toPairingSheetState(
        pairing: PairingState,
        modal: PairingModal,
        signedIn: Boolean,
        signingIn: Boolean,
        known: HostView? = null,
    ): PairingSheetState {
        val invitation = (modal as? PairingModal.Link)?.invitation
        val phase: PairingPhaseUi = when (val at = pairing.phase) {
            null, PairingStore.Phase.Connecting ->
                if (invitation != null && !signedIn && invitationNeedsAccount(invitation, listOfNotNull(known))) {
                    PairingPhaseUi.NeedsAccount(signingIn = signingIn)
                } else {
                    PairingPhaseUi.Connecting
                }
            is PairingStore.Phase.Comparing -> PairingPhaseUi.Comparing(at.digits, at.others)
            is PairingStore.Phase.Waiting -> PairingPhaseUi.Waiting(at.digits)
            PairingStore.Phase.Paired -> PairingPhaseUi.Paired(pairing.introducing)
            is PairingStore.Phase.Ended -> PairingPhaseUi.Ended(at.end)
        }
        return PairingSheetState(
            phase = phase,
            name = pairing.name ?: known?.name ?: invitation?.name?.takeIf { it.isNotBlank() },
            platform = pairing.platform ?: known?.platform,
            scanned = invitation != null,
        )
    }

}
