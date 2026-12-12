package sh.amux.core.runtime

import sh.amux.uistate.AgentKey
import sh.amux.wire.Filing
import sh.amux.uiview.FleetRow
import sh.amux.appvalues.HostView
import sh.amux.appvalues.PairedPeer

val HostView.id: HostId?
    get() = HostId.fromBytes(hostId)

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
