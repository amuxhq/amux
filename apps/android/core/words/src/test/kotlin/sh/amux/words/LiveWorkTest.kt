package sh.amux.words

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test
import sh.amux.appvalues.TerminalItem
import sh.amux.appvalues.TerminalRunState
import sh.amux.uistate.AgentKey
import sh.amux.uistate.Attention
import sh.amux.uistate.JobStop
import sh.amux.appvalues.BranchView
import sh.amux.appcore.ChildStanding
import sh.amux.appcore.FamilyChild
import sh.amux.appcore.FamilyHeader
import sh.amux.appcore.FleetCard
import sh.amux.appcore.JobRow
import sh.amux.appcore.Overview
import sh.amux.uistate.PhaseView
import sh.amux.appcore.Reach
import sh.amux.appcore.RowState
import sh.amux.appcore.ServerView
import sh.amux.appcore.TaskLine
import sh.amux.appcore.TaskMark
import sh.amux.appcore.TasksView
import sh.amux.wire.BackgroundKind
import sh.amux.wire.ByteKey
import sh.amux.wire.ChangeTotals
import sh.amux.wire.Filing
import sh.amux.wire.Kind
import sh.amux.wire.RouteKind

/** What the overview's tab says is live, and when there is no tab at all. */
class LiveWorkTest {
    private fun card(
        tasks: Pair<Int, Int>? = null,
        jobs: List<BackgroundKind> = emptyList(),
        servers: List<ServerView> = emptyList(),
        children: List<Pair<String, ChildStanding>> = emptyList(),
        changes: ChangeTotals? = null,
        terminals: List<TerminalItem> = emptyList(),
        git: BranchView? = BranchView(name = "main", base = null),
        native: Boolean = false,
    ): ChatCard = ChatCard.of(
        git = git,
        folder = "/src/amux",
        native = native,
        changes = changes,
        overview = Overview(
            tasks = tasks?.let { (done, total) ->
                TasksView(
                    done = done.toUInt(),
                    total = total.toUInt(),
                    current = "",
                    entries = List(total) { TaskLine("$it", if (it < done) TaskMark.DONE else TaskMark.TODO) },
                )
            },
            jobs = jobs.map { JobRow(step = null, command = "job", startedAtMs = 0L, kind = it, stop = JobStop.Unavailable) },
            failedServers = servers,
            limitReached = null,
        ),
        family = FamilyHeader(
            parent = null,
            children = children.map { (name, standing) -> FamilyChild(card = agent(name), standing = standing) },
            attention = Attention.WORKING,
            needYou = 0u,
        ),
        terminals = terminals,
    )

    private fun live(card: ChatCard, phase: PhaseView = PhaseView.Working): LiveWork? = LiveWork.of(card, phase)

    private fun agent(name: String) = FleetCard(
        agent = AgentKey(host = ByteKey(byteArrayOf(1)), agent = ByteKey(name.encodeToByteArray())),
        name = name,
        handle = name,
        kind = Kind.CLAUDE,
        provider = "claude",
        providerName = "Claude",
        attention = Attention.WORKING,
        state = RowState.Working,
        folder = "",
        phaseSinceMs = 0L,
        host = "studio",
        hostReach = Reach.Online(RouteKind.DIRECT),
        place = "amux",
        placeAndDevice = "amux",
        familyAttention = Attention.WORKING,
        members = 1u,
        descendants = 0u,
        backgroundJobs = 0u,
        unseen = false,
        done = false,
        closeHeld = false,
        draft = false,
        filing = Filing.OPEN,
        topLevel = false,
        native = false,
    )

    private fun terminal(command: String, state: TerminalRunState, exitCode: Int? = null) = TerminalItem(
        id = "a",
        name = "zsh",
        state = state,
        command = command,
        exitCode = exitCode,
        lastLine = "",
        cwd = "",
        views = 1u,
        runningSinceMs = 0uL,
        usedAtMs = 0uL,
    )

    @Test
    fun nothingUnderWayHasNoTab() {
        assertNull(live(card()))
        assertNull(
            "what the overview also lists is not work under way",
            live(
                card(
                    servers = listOf(ServerView(name = "github", error = "", needsAuth = false)),
                    children = listOf(
                        "over" to ChildStanding.OVER,
                        "broke" to ChildStanding.FAILED,
                        "gone" to ChildStanding.AWAY,
                    ),
                    changes = ChangeTotals(files = 5u, added = 56u, removed = 20u),
                    terminals = listOf(terminal("npm run dev", TerminalRunState.RUNNING)),
                ),
            ),
        )
        assertNull("a provider's subagent is an agent, not a command", live(card(jobs = listOf(BackgroundKind.SUBAGENT))))
    }

    @Test
    fun aTaskListIsLiveOnlyWhileTheAgentIsAtIt() {
        val list = card(tasks = 3 to 7)
        assertEquals("3 of 7 tasks", live(list)?.words)
        assertEquals("3 of 7 tasks", live(list, PhaseView.NeedsYou)?.words)
        assertNull(live(list, PhaseView.Idle))
        assertNull("a finished list is done with", live(card(tasks = 7 to 7)))
    }

    @Test
    fun theOneThingMostWorthKnowingIsSaid() {
        val shell = listOf(BackgroundKind.SHELL)
        val busy = listOf("docs-sweep" to ChildStanding.RUNNING, "store-code" to ChildStanding.RUNNING)
        assertEquals("1 in background", live(card(jobs = shell))?.words)
        assertEquals("2 subagents", live(card(jobs = shell, children = busy))?.words)
        assertEquals("0 of 2 tasks", live(card(tasks = 0 to 2, jobs = shell, children = busy))?.words)
        val waiting = card(tasks = 0 to 2, jobs = shell, children = listOf("pairing-tests" to ChildStanding.WAITING) + busy)
        assertEquals("pairing-tests needs you", live(waiting)?.words)
        assertEquals(
            "2 subagents need you",
            live(card(children = listOf("a" to ChildStanding.WAITING, "b" to ChildStanding.WAITING)))?.words,
        )
        assertEquals("A subagent needs you", live(card(children = listOf("" to ChildStanding.WAITING)))?.words)
    }

    @Test
    fun onlyASubagentWaitingOnThePersonIsTheirTurn() {
        assertEquals(true, live(card(children = listOf("a" to ChildStanding.WAITING)))?.needsYou)
        assertEquals(false, live(card(tasks = 3 to 7), PhaseView.NeedsYou)?.needsYou)
        assertEquals(false, live(card(jobs = listOf(BackgroundKind.SHELL)))?.needsYou)
    }

    @Test
    fun theCardNamesThePlaceAndHasAReviewOnlyWhereItsAgentOwnsTheChanges() {
        assertEquals(ChatCard.Head.Branch("main", null), card().head)
        assertEquals(ChatCard.Head.Folder("amux"), card(git = null).head)
        assertEquals(listOf(true, false, false), listOf(card(), card(git = null), card(native = true)).map { it.reviews })
    }

    @Test
    fun aServerThatFailedIsOverOneWaitingToBeSignedInTo() {
        val servers = listOf(ServerView("github", "401", needsAuth = true), ServerView("linear", "boom", needsAuth = false))
        assertEquals(listOf("linear", "github"), card(servers = servers).servers.map { it.name })
    }

    @Test
    fun aTerminalIsItsCommandAndHowItWent() {
        fun said(item: TerminalItem) = card(terminals = listOf(item)).terminals.single().let { it.words to it.end }
        assertEquals("npm run dev" to null, said(terminal("npm run dev", TerminalRunState.RUNNING)))
        assertEquals("false" to ChatCard.Terminal.End.FAILED, said(terminal("false", TerminalRunState.PROMPT, 1)))
        assertEquals("zsh" to null, said(terminal("", TerminalRunState.PROMPT)))
        assertEquals("zsh" to ChatCard.Terminal.End.EXITED, said(terminal("", TerminalRunState.EXITED)))
    }
}
