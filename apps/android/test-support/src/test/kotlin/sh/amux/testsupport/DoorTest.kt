package sh.amux.testsupport

import kotlinx.serialization.SerializationException
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test

class DoorTest {
    @Test
    fun roundTripsAllRequestVariants() {
        val requests = listOf(
            DoorRequest.Ping,
            DoorRequest.Ready,
            DoorRequest.Query,
            DoorRequest.Tap(name = "Devices"),
            DoorRequest.Tap(name = "They Match", nth = 1, after = 0.25),
            DoorRequest.Type(name = "Name", text = "123456"),
            DoorRequest.Back,
            DoorRequest.Pair(qr = "https://amux.sh/p#abc"),
            DoorRequest.Discovered(
                found = listOf(
                    DoorFound(
                        hostId = "d6e6b93c-114e-4d20-b29a-6fac10bfb78d",
                        name = "desk",
                        addrs = listOf("10.0.2.2:53990"),
                        scope = "phone-reach",
                        os = "macos",
                    ),
                ),
            ),
            DoorRequest.Open(screen = "hosts"),
            DoorRequest.Open(screen = "conversation", fixture = "desk-work"),
            DoorRequest.Settle,
            DoorRequest.Connect(
                relay = "http://10.0.2.2:53212",
                token = "refresh-ada",
                user = "ada",
                tier = "pro",
            ),
            DoorRequest.Cloud(
                cloud = CloudScript(
                    signIn = "refused",
                    reason = "Account locked.",
                    entitlement = "none",
                    token = null,
                ),
            ),
            DoorRequest.Appearance("dark"),
            DoorRequest.FontScale(1.3f),
            DoorRequest.AwaitReconciled(15.0),
            DoorRequest.AwaitAgent(agent = "desk-work", seconds = 30.0),
            DoorRequest.HpkeSelfCheck,
            DoorRequest.Shutdown,
        )

        for (request in requests) {
            val encoded = DoorCodec.encodeRequest(request)
            assertTrue("NDJSON line must not contain newlines: $encoded", '\n' !in encoded)
            val decoded = DoorCodec.decodeRequest(encoded)
            assertEquals("round-trip mismatch for $request", request, decoded)
        }
    }

    @Test
    fun acceptsShortAliasesInRequests() {
        assertEquals(
            DoorRequest.Pair(qr = "https://amux.sh/p#xyz"),
            DoorCodec.decodeRequest("""{"kind":"pair","link":"https://amux.sh/p#xyz"}"""),
        )
        assertEquals(
            DoorRequest.Open(screen = "hosts"),
            DoorCodec.decodeRequest("""{"kind":"open","route":"hosts"}"""),
        )
    }

    @Test
    fun roundTripsAllReplyVariants() {
        val replies = listOf(
            DoorReply.Ack,
            DoorReply.Ready(pid = 4242, reconciled = true),
            DoorReply.State(
                VisibleState(
                    screen = "hosts",
                    width = 411.0,
                    fontScale = 1.0f,
                    appearance = "light",
                    elements = listOf(
                        VisibleElement(
                            name = "desk, macOS · Local",
                            value = null,
                            role = "button",
                            frame = VisibleFrame(x = 16.0, y = 120.0, width = 380.0, height = 56.0),
                            enabled = true,
                            selected = false,
                            open = false,
                            actions = listOf("Unpair"),
                        ),
                    ),
                    reconciled = true,
                    unconfirmed = 0,
                ),
            ),
            DoorReply.Paired(host = "desk"),
            DoorReply.Error(message = "no element named missing"),
        )

        for (reply in replies) {
            val encoded = DoorCodec.encodeReply(reply)
            assertTrue("NDJSON reply must not contain newlines: $encoded", '\n' !in encoded)
            val decoded = DoorCodec.decodeReply(encoded)
            assertEquals("round-trip mismatch for $reply", reply, decoded)
        }
    }

    @Test
    fun rejectsUnknownRequestKind() {
        try {
            DoorCodec.decodeRequest("""{"kind":"doesNotExist"}""")
            fail("expected SerializationException")
        } catch (expected: SerializationException) {
            assertTrue(expected.message.orEmpty().contains("doesNotExist"))
        }
    }

    @Test
    fun roundTripsStartConfig() {
        val config = DoorStartConfig(
            dataDir = "door-run",
            deviceName = "amux-android-1",
            discoveryScope = "phone-reach",
            lan = true,
            lanBind = "0.0.0.0:0",
            relayTcp = "10.0.2.2:53213",
            relayQuic = "10.0.2.2:53214",
            relayRoot = "3082",
            scriptedCloud = true,
            useSystemDiscovery = false,
            freshStart = true,
        )
        val encoded = DoorCodec.encodeStartConfig(config)
        val decoded = DoorCodec.decodeStartConfig(encoded)
        assertEquals(config, decoded)
    }

    @Test
    fun extractsDoorAuthTokenWithoutCollidingWithConnectToken() {
        val (token1, req1) = DoorCodec.decodeEnvelope("""{"kind":"ping","door_token":"secret-1"}""")
        assertEquals("secret-1", token1)
        assertEquals(DoorRequest.Ping, req1)

        val (token2, req2) = DoorCodec.decodeEnvelope(
            """{"kind":"connect","relay":"http://10.0.2.2:1","token":"refresh-tok","user":"ada","door_token":"secret-2"}""",
        )
        assertEquals("secret-2", token2)
        assertEquals(
            DoorRequest.Connect(relay = "http://10.0.2.2:1", token = "refresh-tok", user = "ada"),
            req2,
        )

        val (missingToken, _) = DoorCodec.decodeEnvelope(
            """{"kind":"connect","relay":"http://10.0.2.2:1","token":"refresh-tok","user":"ada"}""",
        )
        assertEquals(null, missingToken)
    }
}
