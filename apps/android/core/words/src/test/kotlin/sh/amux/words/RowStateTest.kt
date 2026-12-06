package sh.amux.words

import sh.amux.wire.ByteKey

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import sh.amux.uistate.AgentKey
import sh.amux.uistate.Attention
import sh.amux.uistate.ExitCause
import sh.amux.wire.Filing
import sh.amux.uiview.FleetCard
import sh.amux.uiview.FleetRow
import sh.amux.wire.Kind
import sh.amux.uiview.Reach
import sh.amux.wire.RouteKind
import sh.amux.uiview.RowState
import sh.amux.uiview.SecondLine
import java.time.Instant

class RowStateTest {
    private val hostBytes = ByteKey(ByteArray(16) { it.toByte() })
    private val agentBytes = ByteKey(ByteArray(16) { (it + 16).toByte() })

    private fun row(
        attention: Attention,
        state: RowState,
        exitCause: ExitCause? = null,
        filing: Filing = Filing.OPEN,
        native: Boolean = false,
        topLevel: Boolean = true,
        name: String = "refactor-auth",
        phaseSinceMs: Long = 0L,
    ): FleetRow = FleetRow(
        card = FleetCard(
            agent = AgentKey(host = hostBytes, agent = agentBytes),
            name = name,
            handle = name,
            kind = Kind.CLAUDE,
            provider = "claude",
            providerName = "Claude",
            attention = attention,
            state = state,
            folder = "~/src/amux",
            phaseSinceMs = phaseSinceMs,
            host = "Studio.local",
            hostReach = Reach.Online(RouteKind.DIRECT),
            children = 0u,
            familyAttention = attention,
            members = 1u,
            descendants = 0u,
            backgroundJobs = 0u,
            closeHeld = false,
            filing = filing,
            topLevel = topLevel,
            native = native,
            branch = null,
            exitCause = exitCause,
            repository = null,
        ),
        depth = 0u,
        expanded = false,
        secondLine = SecondLine.Blank,
        loud = null,
    )

    @Test
    fun eachStateSpeaksInWords() {
        assertEquals("Working", RowState.Working.word("Studio"))
        assertEquals("Starting", RowState.Starting.word("Studio"))
        assertEquals("Idle", RowState.Idle.word("Studio"))
        assertEquals("Finished", RowState.Exited(ExitCause.Finished).word("Studio"))
        assertNull(RowState.Exited(ExitCause.Finished).elaboration)
        assertEquals("Stopped", RowState.Exited(ExitCause.Ended).word("Studio"))
        assertEquals("Ended", RowState.Exited(ExitCause.Failed("Claude exited: code 1")).word("Studio"))
        assertNull(RowState.Exited(ExitCause.Failed("code 1")).elaboration)
    }

    @Test
    fun needingYouSaysSoAndIsTheOnlyMark() {
        val state = RowState.NeedsYou
        assertEquals("Needs you", state.word("Studio"))
        assertTrue(state.needsYou)
        assertEquals("Needs you", state.spoken("Studio"))
    }

    @Test
    fun aKindThisBuildCannotOpenSaysToUpdate() {
        assertEquals("update amux to open it", RowState.Unsupported.elaboration)
    }

    @Test
    fun anOfflineHostIsNamed() {
        assertEquals("Studio offline", RowState.HostOffline.word("Studio"))
        assertTrue(RowState.HostOffline.namesTheHost)
    }

    @Test
    fun anAwayHostIsNotLive() {
        assertEquals("not live", RowState.HostAway.elaboration)
        assertEquals("Studio is away, not live", RowState.HostAway.spoken("Studio"))
    }

    @Test
    fun aSettledAgentSaysSettledAndAFailureLeavesItToTheSecondLine() {
        assertEquals("Settled", RowState.Settled.spoken("Studio"))
        assertNull(RowState.Exited(ExitCause.Failed("code 1")).spoken("Studio"))
    }

    @Test
    fun everyStateHasADistinctName() {
        val states = listOf(
            RowState.NeedsYou,
            RowState.Working,
            RowState.Starting,
            RowState.HostOffline,
            RowState.HostAway,
            RowState.Unsupported,
            RowState.Exited(ExitCause.Ended),
            RowState.Settled,
            RowState.Idle,
        )
        assertEquals(states.size, states.map { it.name }.toSet().size)
    }

    @Test
    fun aSubagentIsNeverPinnedOrDeletedOnItsOwnAndFleetRowExtensionsWork() {
        val settled = row(Attention.EXITED, RowState.Settled, exitCause = ExitCause.Finished, filing = Filing.CLOSED)
        assertTrue(settled.deletable)
        val nativeSettled = settled.copy(card = settled.card.copy(native = true, topLevel = false))
        assertFalse(nativeSettled.deletable)
        assertTrue(nativeSettled.native)

        val live = row(Attention.WORKING, RowState.Working)
        assertTrue(live.pinnable)
        val nativeLive = live.copy(card = live.card.copy(native = true))
        assertFalse(nativeLive.pinnable)

        val nameless = row(Attention.IDLE, RowState.Idle, name = "", phaseSinceMs = 1_000L)
        assertEquals("agent", nameless.name)
        assertEquals("5m", nameless.age(Instant.ofEpochMilli(1_000L + 5L * 60_000L)))
        assertEquals("0s", nameless.age(Instant.ofEpochMilli(500L)))
    }
}
