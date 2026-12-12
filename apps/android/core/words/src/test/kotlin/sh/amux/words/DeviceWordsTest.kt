package sh.amux.words

import java.time.LocalDateTime
import java.time.ZoneId
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test
import sh.amux.appvalues.HostView
import sh.amux.fixtures.deviceFixture
import sh.amux.uiview.DeviceLine
import sh.amux.uiview.DevicePlace
import sh.amux.uiview.Offline
import sh.amux.uiview.Reach
import sh.amux.wire.ByteKey
import sh.amux.wire.Platform
import sh.amux.wire.RouteKind

class DeviceWordsTest {
    private fun at(month: Int, day: Int, year: Int = 2026): Long =
        LocalDateTime.of(year, month, day, 12, 0).atZone(ZoneId.systemDefault()).toInstant().toEpochMilli()

    private val now = at(12, 12)

    private fun host(
        place: DevicePlace = DevicePlace.PAIRED,
        reach: Reach = Reach.Online(RouteKind.LOCAL),
        lastSeenMs: Long? = null,
        introducedBy: String? = null,
        platform: Platform = Platform.MACOS,
    ): HostView = deviceFixture(
        hostId = ByteKey(ByteArray(16) { 1 }),
        name = "studio.local",
        place = place,
        reach = reach,
        fresh = introducedBy != null,
        pairedAtMs = at(11, 6),
        lastSeenMs = lastSeenMs,
        introducedBy = introducedBy,
        platform = platform,
    )

    @Test
    fun aRowSaysWhatItRunsAndHowItIsReached() {
        assertEquals("macOS · Local", DeviceWords.line(host(), now))
        assertEquals("Connected · Local", DeviceWords.status(host(), now))
        assertEquals("Nearby", DeviceWords.line(host(DevicePlace.READY).copy(line = DeviceLine.Nearby), now))
        assertEquals("Added by laptop · Local", DeviceWords.line(host(introducedBy = "laptop.local"), now))
    }

    @Test
    fun aDeviceOutOfReachSaysWhenItWasSeen() {
        val gone = host(reach = Reach.Offline(Offline.PLAIN), lastSeenMs = at(12, 11))
        assertEquals("macOS · seen yesterday", DeviceWords.line(gone, now))
        assertEquals("Offline · seen yesterday", DeviceWords.status(gone, now))
        assertEquals("Offline", DeviceWords.status(gone.copy(lastSeenMs = null), now))
        assertEquals("seen 6 Nov", DeviceWords.line(gone.copy(lastSeenMs = at(11, 6), platform = null), now))
        assertEquals("seen 30 Dec 2025", DeviceWords.line(gone.copy(lastSeenMs = at(12, 30, 2025), platform = null), now))
    }

    @Test
    fun unpairingLeadsWithWhatTheOtherDeviceLoses() {
        assertEquals(
            "Paired 6 Nov, connected now. studio can no longer reach this phone, and its agents leave your list. " +
                "To undo this, pair again.",
            DeviceWords.unpairing(host(), now),
        )
        assertEquals(
            "Paired 6 Nov. studio can no longer reach this phone. To undo this, pair again.",
            DeviceWords.unpairing(host(reach = Reach.Offline(Offline.PLAIN), platform = Platform.IOS), now),
        )
    }

    @Test
    fun aPhoneOutOfReachHasNoAgentsToSpeakOf() {
        assertNull(DeviceWords.meaning(host(reach = Reach.Offline(Offline.PLAIN), platform = Platform.ANDROID)))
        assertEquals(
            "Its agents’ status updates when it’s back online.",
            DeviceWords.meaning(host(reach = Reach.Offline(Offline.PLAIN))),
        )
    }
}
