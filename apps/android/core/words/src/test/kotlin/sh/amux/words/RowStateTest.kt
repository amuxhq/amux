package sh.amux.words

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import sh.amux.values.AgentKey
import sh.amux.values.Attention
import sh.amux.values.ExitCause
import sh.amux.values.Filing
import sh.amux.values.FleetCard
import sh.amux.values.FleetRow
import sh.amux.values.Kind
import sh.amux.values.Reach
import sh.amux.values.RouteKind
import sh.amux.values.RowState
import sh.amux.values.SecondLine
import java.time.Instant

class RowStateTest {
    private val hostBytes = List(16) { it }
    private val agentBytes = List(16) { it + 16 }

    private fun row(
        attention: Attention,
        state: RowState,
        exitCause: ExitCause? = null,
        filing: Filing = Filing.Open,
        native: Boolean = false,
        topLevel: Boolean = true,
        name: String = "refactor-auth",
        phaseSinceMs: Long = 0L,
    ): FleetRow = FleetRow(
        card = FleetCard(
            agent = AgentKey(host = hostBytes, agent = agentBytes),
            name = name,
            handle = name,
            kind = Kind.Claude,
            provider = "claude",
            providerName = "Claude",
            attention = attention,
            state = state,
            cwd = "~/src/amux",
            phaseSinceMs = phaseSinceMs,
            host = "Studio.local",
            hostReach = Reach.Online(RouteKind.Direct),
            children = 0,
            familyAttention = attention,
            members = 1,
            descendants = 0,
            backgroundJobs = 0,
            closeHeld = false,
            filing = filing,
            topLevel = topLevel,
            native = native,
            branch = null,
            exitCause = exitCause,
            repository = null,
        ),
        depth = 0,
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
        val settled = row(Attention.Exited, RowState.Settled, exitCause = ExitCause.Finished, filing = Filing.Closed)
        assertTrue(settled.deletable)
        val nativeSettled = settled.copy(card = settled.card.copy(native = true, topLevel = false))
        assertFalse(nativeSettled.deletable)
        assertTrue(nativeSettled.native)

        val live = row(Attention.Working, RowState.Working)
        assertTrue(live.pinnable)
        val nativeLive = live.copy(card = live.card.copy(native = true))
        assertFalse(nativeLive.pinnable)

        val nameless = row(Attention.Idle, RowState.Idle, name = "", phaseSinceMs = 1_000L)
        assertEquals("agent", nameless.name)
        assertEquals("5m", nameless.age(Instant.ofEpochMilli(1_000L + 5L * 60_000L)))
        assertEquals("0s", nameless.age(Instant.ofEpochMilli(500L)))
    }
}
