package sh.amux.core.runtime

import java.util.UUID
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import sh.amux.fixtures.deviceFixture
import sh.amux.uiview.DevicePlace
import sh.amux.appvalues.HostView
import sh.amux.appvalues.Identity
import sh.amux.uiview.Offline
import sh.amux.appvalues.PairedPeer
import sh.amux.uiview.Reach
import sh.amux.appvalues.Roster
import sh.amux.wire.RouteKind

@OptIn(ExperimentalCoroutinesApi::class)
class HostsStoreTest {
    private val host1 = HostId(UUID.fromString("aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa"))
    private val host2 = HostId(UUID.fromString("bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb"))
    private val cand1 = HostId(UUID.fromString("cccccccc-cccc-cccc-cccc-cccccccccccc"))
    private val cand2 = HostId(UUID.fromString("dddddddd-dddd-dddd-dddd-dddddddddddd"))
    private val phone = HostId(UUID.fromString("eeeeeeee-eeee-eeee-eeee-eeeeeeeeeeee"))

    private fun hostView(
        id: HostId,
        name: String,
        place: DevicePlace = DevicePlace.PAIRED,
        reach: Reach = Reach.Online(RouteKind.DIRECT),
        addrs: List<String> = emptyList(),
        fresh: Boolean = false,
        lastDialError: String? = null,
        link: Long = 0L,
    ): HostView = deviceFixture(
        hostId = id.bytes,
        name = name,
        place = place,
        reach = reach,
        addrs = addrs,
        fresh = fresh,
        lastDialError = lastDialError,
        link = link.toULong(),
    )

    @Test
    fun keepsEachDeviceInItsPlaceAndTellsWhichAreConnecting() = runTest {
        val store = HostsStore(scope = this)
        val told = mutableListOf<Set<HostId>>()
        store.actions = telling(told)

        val self = hostView(phone, "Pixel", DevicePlace.THIS_DEVICE)
        store.show(
            listOf(
                self,
                hostView(host2, "zebra", reach = Reach.Offline(Offline.PLAIN)),
                hostView(host1, "alpha", reach = Reach.Online(RouteKind.RELAY)),
                hostView(cand1, "nearby-mac", DevicePlace.READY, addrs = listOf("192.168.1.5:4100")),
                hostView(cand2, "work", DevicePlace.IGNORED),
            ),
        )

        val s = store.snapshot
        assertEquals("Pixel", s.local?.name)
        // The runtime orders the list; the store keeps that order.
        assertEquals(listOf("zebra", "alpha"), s.hosts.map { it.name })
        assertEquals(listOf("nearby-mac"), s.ready.map { it.name })
        assertEquals(listOf("work"), s.ignored.map { it.name })
        assertEquals("work", s.known(cand2)?.name)

        // Host2 is offline without a dial error right after foreground ->
        // connecting, and the runtime is told so.
        assertEquals(setOf(host2), s.connecting)
        assertEquals(listOf(setOf(host2)), told)

        store.show(listOf(self, hostView(host1, "alpha", reach = Reach.Offline(Offline.PLAIN), lastDialError = "refused")))
        assertFalse(host1 in store.snapshot.connecting)
        assertEquals("host2 is no longer listed", listOf(setOf(host2), emptySet()), told)

        // Patience elapses -> connecting clears automatically.
        advanceTimeBy(HostsStore.CONNECTING_PATIENCE_MS + 1L)
        assertTrue(store.snapshot.connecting.isEmpty())
    }

    /**
     * Looking clears the dot at once, and what was new stays marked so until
     * the person leaves: a mark gone as it is looked at could never be read.
     */
    @Test
    fun whatWasNewStaysMarkedWhileTheListIsLookedAt() = runTest {
        val store = HostsStore(scope = this)
        fun listed(fresh: Boolean) = listOf(hostView(cand1, "studio", DevicePlace.READY, fresh = fresh))
        store.show(listed(fresh = true))
        assertTrue(store.snapshot.anyNew)

        store.look(true)
        store.show(listed(fresh = false))
        assertFalse(store.snapshot.anyNew)
        assertTrue(store.snapshot.ready.single().fresh)

        // Paired from the list, it is no news to the person who did it.
        store.show(listOf(hostView(cand1, "studio")))
        assertFalse(store.snapshot.hosts.single().fresh)

        store.show(listed(fresh = true))
        store.look(false)
        store.show(listed(fresh = false))
        assertFalse(store.snapshot.ready.single().fresh)
        store.stopWaiting()
    }

    @Test
    fun rosterBehindDetectsMissingTrustedPeers() = runTest {
        val store = HostsStore(scope = this)
        store.show(
            listOf(
                hostView(
                    host1,
                    "desk",
                    reach = Reach.Offline(Offline.PLAIN),
                    addrs = listOf("10.0.0.9:5000"),
                ),
            ),
        )
        assertTrue(store.snapshot.rosterBehind)

        store.showRoster(
            Roster(
                identity = Identity(hostId = phone.bytes, name = "Pixel", fingerprint = "abcd"),
                peers = listOf(PairedPeer(hostId = host1.bytes, name = "desk", fingerprint = "1234")),
            ),
        )
        assertFalse(store.snapshot.rosterBehind)
        store.stopWaiting()
    }

    /**
     * Coming forward, a machine the last listing read out of reach with no
     * failed dial is connecting at once: the next listing may not come until
     * its dial ends, as for a machine stopped while the app was away.
     */
    @Test
    fun comingForwardWaitsOnTheMachinesListedLast() {
        val hosts = HostsStore()
        val listed = listOf(
            hostView(host1, "studio", reach = Reach.Offline(Offline.PLAIN)),
            hostView(host2, "mini", reach = Reach.Offline(Offline.PLAIN), lastDialError = "connection refused"),
            hostView(cand1, "nova", reach = Reach.Online(RouteKind.DIRECT)),
        )
        hosts.show(listed)
        hosts.stopWaiting()
        assertEquals(emptySet<HostId>(), hosts.snapshot.connecting)

        hosts.cameForward()
        assertEquals("a failed dial is known already", setOf(host1), hosts.snapshot.connecting)
        hosts.show(listed)
        assertEquals("the same listing again changes nothing", setOf(host1), hosts.snapshot.connecting)
    }

    /**
     * A machine read linked as the app comes forward lost that link while the
     * app was away, though a listing may say it is linked until the runtime
     * hears it go: whichever comes first, the machine is connecting after
     * both, and a link read after it went settles it.
     */
    @Test
    fun aLinkFromBeforeComingForwardSettlesNothing() {
        val linked = listOf(hostView(host1, "studio", reach = Reach.Online(RouteKind.DIRECT)))
        val unlinked = listOf(hostView(host1, "studio", reach = Reach.Offline(Offline.PLAIN)))

        val first = HostsStore()
        first.show(linked)
        first.show(unlinked)
        first.cameForward()
        assertEquals("the link went first", setOf(host1), first.snapshot.connecting)

        val later = HostsStore()
        later.show(linked)
        later.cameForward()
        later.show(linked)
        assertEquals("drawn linked while it is read so", emptySet<HostId>(), later.snapshot.connecting)
        later.show(unlinked)
        assertEquals("the app came forward first", setOf(host1), later.snapshot.connecting)

        later.show(linked)
        assertEquals("linked again since", emptySet<HostId>(), later.snapshot.connecting)
        later.show(unlinked)
        assertEquals("a machine that answered and went is gone", emptySet<HostId>(), later.snapshot.connecting)
    }

    /**
     * The listing that says a link from before coming forward went can be
     * skipped, the runtime listing the machine linked again by the next one
     * the phone reads: a newer link settles it all the same, and when that
     * link goes the machine is gone, not connecting.
     */
    @Test
    fun aNewerLinkSettlesAMachineWhoseUnlinkedReadWasSkipped() {
        val hosts = HostsStore()
        hosts.show(listOf(hostView(host1, "studio", reach = Reach.Online(RouteKind.DIRECT), link = 1L)))
        hosts.cameForward()
        hosts.show(listOf(hostView(host1, "studio", reach = Reach.Online(RouteKind.DIRECT), link = 1L)))
        assertEquals("drawn linked while it is read so", emptySet<HostId>(), hosts.snapshot.connecting)

        hosts.show(listOf(hostView(host1, "studio", reach = Reach.Online(RouteKind.DIRECT), link = 2L)))
        assertEquals(emptySet<HostId>(), hosts.snapshot.connecting)
        hosts.show(listOf(hostView(host1, "studio", reach = Reach.Offline(Offline.PLAIN), link = 2L)))
        assertEquals("a machine that answered since and went is gone", emptySet<HostId>(), hosts.snapshot.connecting)
    }
}

/** Host actions that record each set of machines the runtime is told are being dialled. */
private fun telling(told: MutableList<Set<HostId>>): HostActions = object : HostActions {
    override fun dialling(hosts: Set<HostId>) {
        told.add(hosts)
    }

    override fun offerSignIn(host: HostView) = Unit
}
