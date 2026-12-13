package sh.amux.core.runtime

import sh.amux.wire.ByteKey

import java.util.Base64
import java.util.UUID
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import sh.amux.appvalues.PairOthers
import sh.amux.appvalues.PairProgress
import sh.amux.appvalues.PairTarget
import sh.amux.appvalues.PairingDevice
import sh.amux.uiview.PairEnd
import sh.amux.wire.Platform

class PairingStoreTest {
    private val hostId = HostId(UUID.fromString("01020304-0506-0708-090a-0b0c0d0e0f10"))

    private fun buildInvitationLink(
        base: String = "https://amux.sh/p",
        version: Byte = 2,
        host: HostId = hostId,
        port: Int = 41999,
        name: String = "Ada's Mac",
        ipv4s: List<ByteArray> = listOf(byteArrayOf(192.toByte(), 168.toByte(), 1, 42)),
    ): String {
        val secret = ByteArray(32) { i -> (i + 1).toByte() }
        val named = name.toByteArray(Charsets.UTF_8)
        val total = 1 + 16 + 32 + 2 + 1 + named.size + ipv4s.size * 4
        val bytes = ByteArray(total)
        bytes[0] = version
        host.byteArray.copyInto(bytes, destinationOffset = 1)
        secret.copyInto(bytes, destinationOffset = 17)
        bytes[49] = ((port ushr 8) and 0xFF).toByte()
        bytes[50] = (port and 0xFF).toByte()
        bytes[51] = named.size.toByte()
        named.copyInto(bytes, destinationOffset = 52)
        var offset = 52 + named.size
        for (ip in ipv4s) {
            ip.copyInto(bytes, destinationOffset = offset)
            offset += 4
        }
        val payload = Base64.getUrlEncoder().withoutPadding().encodeToString(bytes)
        return "$base#$payload"
    }

    @Test
    fun parsesValidQrLinksAndRejectsMalformedOnes() {
        val lanLink = buildInvitationLink()
        val parsed = PairingInvitation.parse(lanLink)
        assertNotNull(parsed)
        assertEquals(hostId, parsed!!.host)
        assertEquals(listOf("192.168.1.42:41999"), parsed.addrs)
        assertEquals("Ada's Mac", parsed.name)
        assertFalse(parsed.needsAnAccount)
        assertEquals("invitation from $hostId", parsed.toString())

        val relayOnlyLink = buildInvitationLink(
            base = "https://cloud.example.com/p",
            port = 0,
            ipv4s = emptyList(),
        )
        val relayParsed = PairingInvitation.parse(relayOnlyLink)
        assertNotNull(relayParsed)
        assertTrue(relayParsed!!.needsAnAccount)

        // Malformed links must be rejected cleanly.
        assertNull(PairingInvitation.parse("https://amux.sh/p"))
        assertNull(PairingInvitation.parse("https://amux.sh/p#"))
        assertNull(PairingInvitation.parse("https://amux.sh/p/extra#abc"))
        assertNull(PairingInvitation.parse("ftp://amux.sh/p#abc"))
        assertNull(PairingInvitation.parse("https://amux.sh/p#not-base64!!"))
        assertNull(PairingInvitation.parse(buildInvitationLink(version = 1)))
        assertNull(PairingInvitation.parse(buildInvitationLink(port = 0))) // port 0 with addrs
    }

    private val laptop = PairingDevice(hostId = hostId.bytes, name = "Laptop", platform = Platform.MACOS)
    private val others = PairOthers(names = listOf("winvm"), on = true)

    @Test
    fun aPairingWaitsForThePersonThenForTheOtherDevice() {
        val store = PairingStore()
        store.ask(PairTarget.Device(hostId.bytes), name = "laptop")
        assertEquals(PairingStore.Phase.Connecting, store.snapshot.phase)
        assertEquals("laptop", store.snapshot.name)
        assertNull("there is nothing to agree to yet", store.agree(introduce = true))

        store.moved(PairProgress.Compare(token = ByteKey.of(1, 2), device = laptop, digits = "482 913", others = others))
        assertEquals(PairingStore.Phase.Comparing("482 913", others), store.snapshot.phase)
        assertEquals("the device said its own name", "Laptop", store.snapshot.name)

        assertEquals(ByteKey.of(1, 2), store.agree(introduce = true))
        assertEquals(PairingStore.Phase.Waiting("482 913"), store.snapshot.phase)
        assertNull("they said it once", store.agree(introduce = true))

        store.moved(PairProgress.Paired(laptop))
        assertEquals(PairingStore.Phase.Paired, store.snapshot.phase)
        assertEquals(listOf("winvm"), store.snapshot.introducing)
    }

    @Test
    fun aScannedCodeHasNoNumberToCompare() {
        val store = PairingStore()
        store.ask(PairTarget.Link("https://amux.sh/p#abc"), name = null)
        assertTrue(store.snapshot.scanned)
        store.moved(PairProgress.Compare(token = ByteKey.of(1), device = laptop, digits = null, others = others))
        assertEquals(PairingStore.Phase.Comparing(null, others), store.snapshot.phase)
    }

    @Test
    fun aPairingThatWasLeftHearsNothingMore() {
        val store = PairingStore()
        store.ask(PairTarget.Device(hostId.bytes), name = "laptop")
        store.leave()
        store.moved(PairProgress.Ended(PairEnd.Unanswered))
        assertEquals(PairingState(), store.snapshot)
    }
}
