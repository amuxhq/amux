package sh.amux.words

import java.time.LocalDateTime
import java.time.ZoneId
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test
import sh.amux.appvalues.HostView
import sh.amux.fixtures.deviceFixture
import sh.amux.appcore.DeviceLine
import sh.amux.appcore.DevicePlace
import sh.amux.appcore.Offline
import sh.amux.appcore.Reach
import sh.amux.wire.ByteKey
import sh.amux.wire.Platform
import sh.amux.wire.RouteKind

class DeviceWordsTest {
    private fun at(month: Int, day: Int, year: Int = 2026): Long =
        LocalDateTime.of(year, month, day, 12, 0).atZone(ZoneId.systemDefault()).toInstant().toEpochMilli()

    private val now = at(12, 12)

    /** One device and several each read as a sentence, without a Mac's `.local`. */
    @Test
    fun theOthersAreNamedInOneSentence() {
        val (one, two) = listOf(listOf("studio.local"), listOf("iPhone", "winvm"))
        assertEquals("Also pair it with studio", OthersWords.Pair.offer(one))
        assertEquals("Also pair it with iPhone and winvm", OthersWords.Pair.offer(two))
        assertEquals("Unpair it from studio too", OthersWords.Unpair.offer(one))
        assertEquals("When studio is next on", OthersWords.whenNextOn(one))
        assertEquals("Each when it’s next on", OthersWords.whenNextOn(two))
        assertEquals("studio will pair with it when it’s next on.", OthersWords.Pair.will(one))
        assertEquals("iPhone and winvm will unpair it too when they’re next on.", OthersWords.Unpair.will(two))
    }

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
