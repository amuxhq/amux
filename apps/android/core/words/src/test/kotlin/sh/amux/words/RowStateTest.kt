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
import sh.amux.appcore.FleetCard
import sh.amux.appcore.FleetRow
import sh.amux.wire.Kind
import sh.amux.appcore.Reach
import sh.amux.wire.RouteKind
import sh.amux.appcore.RowState
import sh.amux.appcore.SecondLine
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
            place = "amux",
            placeAndDevice = "amux",
            familyAttention = attention,
            members = 1u,
            descendants = 0u,
            backgroundJobs = 0u,
            unseen = false,
            done = false,
            closeHeld = false,
            draft = false,
            filing = filing,
            topLevel = topLevel,
            native = native,
            branch = null,
            exitCause = exitCause,
            repository = null,
        ),
        secondLine = SecondLine.Blank,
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
        assertEquals("New agent", nameless.name)
    }

    /** Bright is for what is new: an agent that asks, or stopped with something nobody has seen. */
    @Test
    fun onlyAnAskOrAnUnseenTurnReadsBrightAndOnlyOneWithNothingLeftRunningIsDone() {
        val now = Instant.ofEpochMilli(1_000L)
        fun face(attention: Attention, state: RowState, unseen: Boolean = false, done: Boolean = false): FleetCardFace {
            val row = row(attention, state)
            return FleetCardFace.of(row.copy(card = row.card.copy(unseen = unseen, done = done)), now)
        }
        val asks = face(Attention.NEEDS_YOU, RowState.NeedsYou)
        assertEquals(FleetCardFace.Mark.NeedsYou, asks.status?.mark)
        assertFalse(asks.dimmed)
        val finished = face(Attention.IDLE, RowState.Idle, unseen = true, done = true)
        assertEquals(FleetCardFace.Mark.Done, finished.status?.mark)
        assertFalse(finished.dimmed)
        val leftRunning = face(Attention.IDLE, RowState.Idle, unseen = true)
        assertEquals(null, leftRunning.status)
        assertFalse(leftRunning.dimmed)
        val read = face(Attention.IDLE, RowState.Idle)
        assertEquals(null, read.status)
        assertTrue(read.dimmed)
        val working = face(Attention.WORKING, RowState.Working)
        assertEquals(FleetCardFace.Mark.Working, working.status?.mark)
        assertTrue(working.dimmed)
        val failed = face(Attention.EXITED, RowState.Exited(ExitCause.Failed("no rustup")))
        assertEquals(FleetCardFace.Mark.Failed, failed.status?.mark)
        assertTrue(failed.dimmed)
    }

    /** What waits in its message box is said only where nothing else is to say. */
    @Test
    fun anUnsentMessageIsMarkedWhereNoStatusStands() {
        val now = Instant.ofEpochMilli(1_000L)
        fun mark(attention: Attention, state: RowState, done: Boolean = false): FleetCardFace.Mark? {
            val row = row(attention, state)
            return FleetCardFace.of(row.copy(card = row.card.copy(draft = true, done = done)), now).status?.mark
        }
        assertEquals(FleetCardFace.Mark.Draft, mark(Attention.IDLE, RowState.Idle))
        assertEquals(FleetCardFace.Mark.Done, mark(Attention.IDLE, RowState.Idle, done = true))
        assertEquals(FleetCardFace.Mark.Working, mark(Attention.WORKING, RowState.Working))
    }
}
