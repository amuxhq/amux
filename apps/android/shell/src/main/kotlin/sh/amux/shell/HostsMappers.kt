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
        nowMs: Long,
        found: List<HostView> = emptyList(),
    ): PairingSheetState {
        val viaLink = modal is PairingModal.Link
        val alreadyConfirmedOrConfirming = pairing.phase is PairingStore.Phase.Confirming ||
            pairing.phase is PairingStore.Phase.Trusted
        val phase: PairingPhaseUi = when {
            modal is PairingModal.Link &&
                !alreadyConfirmedOrConfirming &&
                invitationNeedsAccount(modal.invitation, found) &&
                !signedIn -> {
                PairingPhaseUi.NeedsAccount(signingIn = signingIn)
            }
            else -> when (val raw = pairing.phase) {
                PairingStore.Phase.Entering -> {
                    if (viaLink) PairingPhaseUi.Checking(viaLink = true) else PairingPhaseUi.Entering
                }
                PairingStore.Phase.Checking -> PairingPhaseUi.Checking(viaLink = viaLink)
                is PairingStore.Phase.Confirming -> PairingPhaseUi.Confirming(
                    pending = raw.pending,
                    platformName = pairing.machine?.platform?.label,
                )
                is PairingStore.Phase.Trusted -> PairingPhaseUi.Trusted(raw.name)
                PairingStore.Phase.Refused -> PairingPhaseUi.Refused(
                    message = pairing.told,
                    viaLink = viaLink,
                )
                PairingStore.Phase.NeedsSubscription -> PairingPhaseUi.NeedsSubscription
                PairingStore.Phase.Unreachable -> PairingPhaseUi.Unreachable(
                    device = (modal as? PairingModal.Link)?.invitation?.name?.takeIf { it.isNotBlank() }
                        ?: pairing.machine?.name,
                    throughAccount = pairing.throughAccount,
                    signedIn = signedIn,
                    signingIn = signingIn,
                )
            }
        }
        return PairingSheetState(
            digits = pairing.digits,
            phase = phase,
            machine = pairing.machine,
            offerWindow = PairingStore.OFFER_WINDOW,
            nowMs = nowMs,
        )
    }

}
