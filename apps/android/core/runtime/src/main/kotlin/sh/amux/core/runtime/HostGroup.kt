package sh.amux.core.runtime

import sh.amux.uistate.AgentKey
import sh.amux.wire.Filing
import sh.amux.uiview.FleetRow
import sh.amux.appvalues.HostView
import sh.amux.appvalues.PairedPeer
import sh.amux.wire.Platform
import sh.amux.uiview.Reach

val Reach.online: Boolean
    get() = this is Reach.Online

val Platform.displayName: String?
    get() = when (this) {
        Platform.MACOS -> "macOS"
        Platform.LINUX -> "Linux"
        Platform.WINDOWS -> "Windows"
        Platform.IOS -> "iOS"
        Platform.ANDROID -> "Android"
        Platform.UNSPECIFIED -> null
    }

val HostView.id: HostId?
    get() = HostId.fromBytes(hostId)

val HostView.online: Boolean
    get() = reach.online

/** Found on this network with an open pairing window: a PIN can work now. */
val HostView.windowOpen: Boolean
    get() = candidate && pairingOpen && addrs.isNotEmpty()

/** Found on this network without an open pairing window. */
val HostView.windowClosed: Boolean
    get() = candidate && !pairingOpen && addrs.isNotEmpty()

val PairedPeer.host: HostId?
    get() = HostId.fromBytes(hostId)

val FleetRow.id: AgentKey
    get() = card.agent

val FleetRow.hostId: HostId?
    get() = card.agent.hostId

val FleetRow.closed: Boolean
    get() = card.filing == Filing.CLOSED

val FleetRow.lastActivityMs: Long
    get() = card.phaseSinceMs
