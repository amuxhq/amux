package sh.amux.core.runtime

import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import sh.amux.appvalues.AccountView
import sh.amux.appvalues.HostView
import sh.amux.uiview.DeviceLine
import sh.amux.uiview.DevicePlace
import sh.amux.uiview.Offline
import sh.amux.appvalues.PairedPeer
import sh.amux.appvalues.PairingWindowView
import sh.amux.uiview.Reach
import sh.amux.appvalues.Roster
import sh.amux.words.local
import sh.amux.words.online

/** Delegate wired by [StoreBundle] for host management actions. */
interface HostActions {
    /**
     * The machines still being dialled since the app came forward, each time
     * they change: the runtime groups and orders the machines by them.
     */
    fun dialling(hosts: Set<HostId>)
    fun offerSignIn(host: HostView)
    suspend fun offerPairing(ttlSeconds: Long = 0L): Result<PairingWindowView>
}

/**
 * The devices this phone knows, as the shared list places them: itself, the
 * ones it is paired with, the ones ready to pair, and the ones the person
 * ignores.
 */
data class HostsState(
    /**
     * Paired devices, in the runtime's order: nearest route first, then the
     * ones out of reach, by name within each.
     */
    val hosts: List<HostView> = emptyList(),
    /** Running amux, not paired, and reachable to ask. */
    val ready: List<HostView> = emptyList(),
    /** Not paired, and put out of sight by the person, around or not. */
    val ignored: List<HostView> = emptyList(),
    /** Something on the list is new and the person has not looked: the dot. */
    val anyNew: Boolean = false,
    /** This phone, as the runtime lists it. */
    val local: HostView? = null,
    val roster: Roster? = null,
    val networkExplained: Boolean = true,
    val account: AccountView? = null,
    val heldAway: Set<HostId> = emptySet(),
    /**
     * The machines still being dialled since the app came forward, none of
     * whose dials has failed yet. The runtime is told them and lists them as
     * connecting, among the reachable machines, rather than away or offline.
     */
    val connecting: Set<HostId> = emptySet(),
) {
    val online: List<HostView>
        get() = hosts.filter { it.online }

    val offline: List<HostView>
        get() = hosts.filter { !it.online }

    val awayHost: HostView?
        get() = hosts.firstOrNull { host -> host.id?.let { it in heldAway } == true }

    val devices: List<PairedPeer>
        get() = roster?.peers.orEmpty()

    /** True if the roster has not been loaded or is missing any trusted host. */
    val rosterBehind: Boolean
        get() {
            val currentRoster = roster ?: return true
            val known = currentRoster.peers.map { it.hostId }.toSet()
            return hosts.any { it.hostId !in known }
        }

    fun host(id: HostId): HostView? =
        hosts.firstOrNull { it.id == id } ?: local?.takeIf { it.id == id }

    /** Any other device on the list, paired or not. */
    fun known(id: HostId): HostView? = (hosts + ready + ignored).firstOrNull { it.id == id }
}

/**
 * Observable store of the device list, this phone's identity roster, and
 * which machines are still being dialled since the app came forward.
 */
class HostsStore(
    private val scope: CoroutineScope? = null,
    private val clock: () -> Long = System::currentTimeMillis,
    private val connectingPatienceMs: Long = CONNECTING_PATIENCE_MS,
) {
    private val _state = MutableStateFlow(HostsState())
    val state: StateFlow<HostsState> = _state.asStateFlow()

    val snapshot: HostsState
        get() = _state.value

    internal var actions: HostActions? = null

    private var unsettled: MutableSet<HostId>? = null

    /**
     * The machines read linked as the app came forward, with the link each
     * was read on. Those links went while the app was away, but a listing
     * can still say they are up until the runtime has heard them go, so a
     * machine is settled by being read linked only on a newer link. The
     * listings in between are not all read, so one saying the old link went
     * may never be seen.
     */
    private var linkedBefore: MutableMap<HostId, ULong> = mutableMapOf()
    private var patienceJob: Job? = null

    /**
     * What was new when the list came on screen, or has turned up since,
     * still marked new until the person leaves it: looking clears the dot at
     * once, and a mark gone with it could never be read. Null while the list
     * is not on screen.
     */
    private var newWhileLooking: Set<HostId>? = null

    init {
        cameForward()
    }

    val nowMs: Long
        get() = clock()

    /**
     * Called whenever the app enters the foreground: links were dropped while
     * backgrounded, so previously offline hosts without a dial error settle
     * gracefully as "connecting" until they answer, fail, or patience elapses.
     *
     * The machines listed last are settled again at once, so what is drawn
     * as connecting never waits on the next listing: a machine stopped while
     * the app was away changes nothing the phone hears until its dial fails,
     * and nothing else may be listed before then. Whether such a machine
     * reads connecting or away then depends neither on the order the app
     * heard its link go and came forward in, nor on anything listed after.
     */
    fun cameForward() {
        unsettled = null
        val hosts = _state.value.hosts
        linkedBefore = hosts.filter { it.online }
            .mapNotNull { host -> host.id?.let { it to host.link } }
            .toMap(mutableMapOf())
        if (hosts.isNotEmpty()) {
            val connecting = settle(hosts)
            showConnecting { it.copy(connecting = connecting) }
        }
        patienceJob?.cancel()
        patienceJob = scope?.launch {
            delay(connectingPatienceMs)
            stopWaiting()
        }
    }

    /** Clears all pending "connecting" states immediately. */
    fun stopWaiting() {
        patienceJob?.cancel()
        patienceJob = null
        unsettled = mutableSetOf()
        linkedBefore = mutableMapOf()
        showConnecting { it.copy(connecting = emptySet()) }
    }

    /** Applies [change] and tells the runtime when it moved [HostsState.connecting]. */
    private fun showConnecting(change: (HostsState) -> HostsState) {
        val before = _state.value.connecting
        _state.update(change)
        val after = _state.value.connecting
        if (after != before) actions?.dialling(after)
    }

    /** What the runtime lists now. */
    fun show(listed: List<HostView>) {
        val marked = newWhileLooking?.let { it + listed.filter(HostView::fresh).mapNotNull { host -> host.id } }
        newWhileLooking = marked
        val views = if (marked == null) listed else listed.map { if (it.id in marked) it.copy(fresh = true) else it }
        val paired = views.filter { it.place == DevicePlace.PAIRED }
        val nextConnecting = settle(paired)
        val unreached = paired.filter { !it.online }.mapNotNull { it.id }.toSet()
        val awayNow = paired.filter { it.line == DeviceLine.Away }.mapNotNull { it.id }.toSet()
        showConnecting { current ->
            current.copy(
                local = views.firstOrNull { it.local },
                hosts = paired,
                ready = views.filter { it.place == DevicePlace.READY },
                ignored = views.filter { it.place == DevicePlace.IGNORED },
                anyNew = listed.any { it.fresh },
                heldAway = (current.heldAway intersect unreached) union awayNow,
                connecting = nextConnecting,
            )
        }
    }

    /** The list is in front of somebody. */
    val looking: Boolean
        get() = newWhileLooking != null

    /** The list came in front of somebody, or left. */
    fun look(looking: Boolean) {
        newWhileLooking = if (looking) {
            (snapshot.hosts + snapshot.ready).filter { it.fresh }.mapNotNull { it.id }.toSet()
        } else {
            null
        }
    }

    /**
     * Settles every machine a listing says is linked or out of reach for a
     * known reason: a failed dial, a revoked trust, a signed-out phone or a
     * free plan. Settled stays settled until the app next comes forward, so
     * a machine whose dial failed reads away while it is retried. Returns
     * the machines to draw as connecting.
     */
    private fun settle(trusted: List<HostView>): Set<HostId> {
        val ids = trusted.mapNotNull { it.id }.toSet()
        val currentUnsettled = unsettled ?: ids.toMutableSet()
        for (host in trusted) {
            val id = host.id ?: continue
            val before = linkedBefore[id]
            if (host.online && before != null && host.link <= before) continue
            linkedBefore.remove(id)
            val waiting = host.reach == Reach.Offline(Offline.PLAIN) && host.lastDialError == null
            if (!waiting) {
                currentUnsettled.remove(id)
            }
        }
        currentUnsettled.retainAll(ids)
        linkedBefore.keys.retainAll(ids)
        unsettled = currentUnsettled
        // One still read linked is drawn linked, whatever settles it.
        return currentUnsettled - linkedBefore.keys
    }

    fun explainedNetwork(explained: Boolean) {
        _state.update { it.copy(networkExplained = explained) }
    }

    fun showRoster(roster: Roster) {
        _state.update { it.copy(roster = roster) }
    }

    fun showAccount(account: AccountView?) {
        _state.update { it.copy(account = account) }
    }

    fun offerSignIn(host: HostView) {
        actions?.offerSignIn(host)
    }

    suspend fun offerPairing(ttlSeconds: Long = 0L): Result<PairingWindowView> =
        actions?.offerPairing(ttlSeconds)
            ?: Result.failure(RuntimeFailure("nothing is running"))

    companion object {
        const val CONNECTING_PATIENCE_MS: Long = 12_000L
    }
}
