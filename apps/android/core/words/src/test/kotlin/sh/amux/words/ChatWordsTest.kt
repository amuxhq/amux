package sh.amux.words

import sh.amux.wire.ByteKey

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import sh.amux.uistate.ActivityKind
import sh.amux.uistate.AgentKey
import sh.amux.wire.AgentNameProblem
import sh.amux.uiview.AnswerView
import sh.amux.uiview.AskBody
import sh.amux.uiview.AskCard
import sh.amux.uiview.AttachmentView
import sh.amux.uistate.Attention
import sh.amux.wire.BlobRef
import sh.amux.wire.BoundaryKind
import sh.amux.uiview.CallPhase
import sh.amux.uiview.CardState
import sh.amux.uiview.Changeability
import sh.amux.uiview.Choice
import sh.amux.uiview.ChoiceOutcome
import sh.amux.uiview.CommandView
import sh.amux.uistate.Composer
import sh.amux.uiview.ContextView
import sh.amux.uiview.ControlsSummary
import sh.amux.uiview.Decision
import sh.amux.uiview.DecisionView
import sh.amux.uistate.ExitCause
import sh.amux.uiview.ExploreVerb
import sh.amux.uiview.FieldProblem
import sh.amux.uiview.FileChangeView
import sh.amux.uiview.FileRow
import sh.amux.wire.Filing
import sh.amux.uiview.FleetCard
import sh.amux.uiview.GroupState
import sh.amux.uiview.JobRow
import sh.amux.uistate.JobStop
import sh.amux.wire.Kind
import sh.amux.uiview.LineKind
import sh.amux.uiview.ModeChoice
import sh.amux.uiview.Offline
import sh.amux.uiview.OpenedAgent
import sh.amux.uiview.PermissionChoice
import sh.amux.uiview.PermissionGrant
import sh.amux.uistate.PhaseView
import sh.amux.uiview.Placement
import sh.amux.uiview.QueuedRow
import sh.amux.uiview.Reach
import sh.amux.uiview.Resolution
import sh.amux.uiview.ReviewBanner
import sh.amux.uiview.ReviewChip
import sh.amux.uiview.ReviewContextAsk
import sh.amux.uiview.ReviewGap
import sh.amux.uiview.ReviewHeader
import sh.amux.appvalues.ReviewOutcome
import sh.amux.uiview.ReviewView
import sh.amux.wire.ReviewStatus
import sh.amux.wire.RouteKind
import sh.amux.uiview.Row
import sh.amux.uiview.RowKind
import sh.amux.uiview.RowState
import sh.amux.uiview.Run
import sh.amux.uiview.RunCounts
import sh.amux.uiview.TurnEnding
import sh.amux.uiview.TurnLine
import sh.amux.uiview.Scope
import sh.amux.uiview.Markdown
import sh.amux.uiview.ProsePart
import sh.amux.uiview.Segment
import sh.amux.uiview.SentReviewRef
import sh.amux.uiview.ServerView
import sh.amux.uiview.SettingsView
import sh.amux.wire.SignInState
import sh.amux.uiview.SignInView
import sh.amux.uiview.TaskLine
import sh.amux.uiview.TaskMark
import sh.amux.uiview.TasksView
import sh.amux.uiview.TerminalCard
import sh.amux.uiview.Underway
import sh.amux.uiview.UsageLabel
import sh.amux.wire.UsageState
import sh.amux.uiview.UsageView
import sh.amux.uiview.UsageWindowView
import sh.amux.uistate.Waiting
import sh.amux.wire.BackgroundKind
import java.time.Instant
import java.time.ZoneOffset
import java.util.Locale

class ChatWordsTest {
    private fun row(
        kind: RowKind,
        id: String = "k",
        attention: Boolean = false,
        decision: Decision? = null,
        run: Run? = null,
    ): Row = Row(
        id = id,
        order = 1uL,
        atMs = 0L,
        kind = kind,
        placement = Placement.Own,
        attention = attention,
        decision = decision,
        group = null,
        opens = null,
        run = run,
    )

    @Test
    fun durationsAndCountsReadTheWayTheVocabularyWritesThem() {
        assertEquals("1m 42s", ChatWords.duration(102_000L))
        assertEquals("8s", ChatWords.duration(8_000L))
        assertEquals("4s", ChatWords.duration(3_300L))
        assertEquals("1s", ChatWords.duration(120L))
        assertEquals("0s", ChatWords.duration(0L))
        assertEquals("1m", ChatWords.duration(59_400L))
        assertEquals("2h", ChatWords.duration(7_200_000L))
        assertEquals("2h 5m", ChatWords.duration(7_500_000L))
        assertEquals("148k", ChatWords.tokens(148_000L))
        assertEquals("812", ChatWords.tokens(812L))
        assertEquals("1.2M", ChatWords.tokens(1_200_000L))
        assertEquals("900 B", ChatWords.bytes(900L))
        assertEquals("12 KB", ChatWords.bytes(12L * 1_024L))
        assertEquals("3.5 MB", ChatWords.bytes((3.5 * 1_048_576.0).toLong()))
        assertEquals(
            "Compacted · 148k \u2192 22k",
            ChatWords.compaction(before = 148_000L, after = 22_000L, automatic = false),
        )
        assertEquals(
            "Compacted while idle · 248k \u2192 31k",
            ChatWords.compaction(before = 248_000L, after = 31_000L, automatic = false, idle = true),
        )
        assertEquals(
            "Compacted while idle",
            ChatWords.compaction(before = null, after = null, automatic = true, idle = true),
        )
        assertEquals(
            "Compacted · automatic",
            ChatWords.compaction(before = null, after = null, automatic = true, idle = false),
        )
        assertEquals("Thought for 8s", ChatWords.thinking(open = false, durationMs = 8_000L))
        assertEquals("Thinking", ChatWords.thinking(open = true, durationMs = 8_000L))
        assertEquals("Thought", ChatWords.thinking(open = false, durationMs = null))
    }

    @Test
    fun aRunSaysWhatItDidAndThatItContinuesBelow() {
        val run = Run(
            last = "b",
            steps = 6u,
            live = false,
            openBelow = false,
            gapBelow = false,
            recent = null,
        )
        val counts = RunCounts(
            commands = 0u,
            edits = 0u,
            reads = 4u,
            searches = 2u,
            lists = 0u,
            fetches = 0u,
            subagents = 0u,
            other = 0u,
            denied = 0u,
        )
        assertEquals("Read 4 files, searched 2 times", ChatWords.run(run, counts = counts))
        assertEquals("Read 1 file, searched once", ChatWords.run(run, counts = RunCounts(0u, 0u, 1u, 1u, 0u, 0u, 0u, 0u, 0u)))

        val open = run.copy(steps = 41u, openBelow = true)
        assertEquals("Read 40+ files, used 1+ tools", ChatWords.run(open, counts = RunCounts(0u, 0u, 40u, 0u, 0u, 0u, 0u, 1u, 0u)))
        assertEquals("Took 41+ steps", ChatWords.run(open, counts = null))

        // Cut by the running turn's unread earlier work: what it did, no numbers.
        val cut = run.copy(gapBelow = true)
        assertEquals("Read files, ran commands, searched", ChatWords.run(cut, counts = RunCounts(3u, 0u, 1u, 1u, 0u, 0u, 0u, 0u, 0u)))
        assertEquals("Took steps", ChatWords.run(cut, counts = null))
    }

    @Test
    fun aBackgroundTasksNotificationSaysHowItEnded() {
        assertEquals("Background task finished", ChatWords.task(CallPhase.SUCCEEDED))
        assertEquals("Background task failed", ChatWords.task(CallPhase.FAILED))
        assertEquals("Background task stopped", ChatWords.task(CallPhase.CANCELLED))
    }

    @Test
    fun theTurnLineSaysHowEachTurnEnded() {
        fun line(outcome: TurnEnding, durationMs: Long? = 91_000L) = TurnLine(
            turn = 1uL,
            outcome = outcome,
            work = true,
            open = false,
            loading = false,
            unreachable = false,
            failed = false,
            durationMs = durationMs,
        )
        assertEquals("Worked for 1m 31s", ChatWords.turnLine(line(TurnEnding.COMPLETED)))
        assertEquals("Stopped after 1m 31s", ChatWords.turnLine(line(TurnEnding.STOPPED)))
        assertEquals("Failed after 40s", ChatWords.turnLine(line(TurnEnding.FAILED, 40_000L)))
        assertEquals("Ended after 3m", ChatWords.turnLine(line(TurnEnding.EXITED, 180_000L)))
        assertEquals("Ended after 3m", ChatWords.turnLine(line(TurnEnding.ENDED, 180_000L)))
        assertEquals("Worked", ChatWords.turnLine(line(TurnEnding.COMPLETED, null)))
        assertNull(ChatWords.turnLineState(line(TurnEnding.COMPLETED), host = "desk"))
        assertEquals(
            "Loading…",
            ChatWords.turnLineState(line(TurnEnding.COMPLETED).copy(open = true, loading = true), host = "desk"),
        )
        assertEquals(
            "Can’t reach desk",
            ChatWords.turnLineState(line(TurnEnding.COMPLETED).copy(unreachable = true), host = "desk"),
        )
        assertEquals(
            "Couldn’t load this turn",
            ChatWords.turnLineState(line(TurnEnding.COMPLETED).copy(failed = true), host = "desk"),
        )
    }

    @Test
    fun aDescribedCommandReadsAsTheAgentsWordsOverTheCommand() {
        assertEquals("Run the quick checks", ChatWords.described("Run the quick checks\nand more"))
        assertNull("Codex says nothing of the kind", ChatWords.described("  "))
        assertEquals("$ just premerge", ChatWords.commandLine("just premerge\n| tail"))
        assertEquals("running", ChatWords.describedState(CallPhase.RUNNING, decided = false))
        assertNull("the exit code says it", ChatWords.describedState(CallPhase.FAILED, decided = false))
        assertNull(ChatWords.describedState(CallPhase.SUCCEEDED, decided = false))
    }

    @Test
    fun aCallsVerbSaysWhetherItAsksRunsWasRefusedOrRan() {
        fun words(phase: CallPhase, row: Row): String =
            ChatWords.verb(phase, row, wants = "Wants to run", doing = "Running", done = "Ran")

        assertEquals("Wants to run", words(CallPhase.ASKING, row(RowKind.Hidden, attention = true)))
        assertEquals("Running", words(CallPhase.PENDING, row(RowKind.Hidden)))
        assertEquals("Running", words(CallPhase.RUNNING, row(RowKind.Hidden)))
        assertEquals("Ran", words(CallPhase.SUCCEEDED, row(RowKind.Hidden)))
        assertEquals("Cancelled", words(CallPhase.CANCELLED, row(RowKind.Hidden)))
        val denied = Decision(outcome = DecisionView.DENIED, granted = null, note = "Use cargo clean")
        assertEquals("Denied", words(CallPhase.DENIED, row(RowKind.Hidden, decision = denied)))
        val allowed = Decision(outcome = DecisionView.ALLOWED, granted = PermissionGrant.Session, note = null)
        assertEquals("Allowed", words(CallPhase.SUCCEEDED, row(RowKind.Hidden, decision = allowed)))
        assertEquals("Running", words(CallPhase.RUNNING, row(RowKind.Hidden, decision = allowed)))
        assertEquals("Ran", words(CallPhase.FAILED, row(RowKind.Hidden, decision = allowed)))
        val autoApproved = Decision(outcome = DecisionView.AUTO_APPROVED)
        assertEquals("Auto-approved", words(CallPhase.SUCCEEDED, row(RowKind.Hidden, decision = autoApproved)))
    }

    @Test
    fun aVerbThatNamesTheOutcomeLeavesItOutOfTheMeta() {
        val allowed = Decision(outcome = DecisionView.ALLOWED, granted = PermissionGrant.Session, note = null)
        assertEquals(
            "12s · this session",
            ChatWords.meta(listOf("12s"), row(RowKind.Hidden, decision = allowed), verbPhase = CallPhase.SUCCEEDED),
        )
        val denied = Decision(outcome = DecisionView.DENIED, granted = null, note = "Use cargo clean")
        assertEquals(
            "",
            ChatWords.meta(emptyList(), row(RowKind.Hidden, decision = denied), verbPhase = CallPhase.DENIED, note = false),
        )
        assertNull("the decision says it", ChatWords.state(CallPhase.DENIED, decided = true))
        assertEquals("waiting", ChatWords.state(CallPhase.ASKING, decided = false))
    }

    @Test
    fun theRailRunsBetweenGridRowsAndBreaksAtProse() {
        val tool = row(RowKind.Background(command = "npm run dev", description = "", running = true, durationMs = null))
        val prose = row(RowKind.Prose(text = listOf(ProsePart.Text(Markdown("Done.", emptyList()))), streaming = false, workingNote = false))
        assertEquals(RailJoin(continues = true), RailJoin.of(tool, next = tool))
        assertEquals(RailJoin(continues = false), RailJoin.of(tool, next = prose))
        assertEquals(RailJoin(continues = false), RailJoin.of(tool, next = null))
        assertEquals(RailJoin.NONE, RailJoin.of(prose, next = tool))
    }

    @Test
    fun aDecisionIsMetaWithScopeNoteAndWhereItWasAnswered() {
        val allowed = Decision(outcome = DecisionView.ALLOWED, granted = PermissionGrant.Session, note = null)
        assertEquals(
            "12s · allowed · this session",
            ChatWords.meta(listOf("12s"), row(RowKind.Hidden, decision = allowed)),
        )
        val denied = Decision(outcome = DecisionView.DENIED, granted = null, note = "Use cargo clean\nplease")
        assertEquals(
            "\u201CUse cargo clean\u201D",
            ChatWords.meta(emptyList(), row(RowKind.Hidden, decision = denied), verbPhase = CallPhase.DENIED),
        )
    }

    @Test
    fun aDecidedPermissionSaysWhatWasGranted() {
        val always = Decision(
            outcome = DecisionView.ALLOWED,
            granted = PermissionGrant.Claude(
                subjects = listOf("cargo test"),
                directories = emptyList(),
                mode = "",
                modeName = "",
                destination = Scope.Project,
            ),
            note = null,
        )
        assertEquals("allowed · always cargo test in this project", ChatWords.decision(always))
        val switched = Decision(
            outcome = DecisionView.ALLOWED,
            granted = PermissionGrant.Claude(
                subjects = emptyList(),
                directories = emptyList(),
                mode = "acceptEdits",
                modeName = "Accept edits",
                destination = Scope.Session,
            ),
            note = null,
        )
        assertEquals("allowed · switched to Accept edits", ChatWords.decision(switched))
        val prefix = Decision(
            outcome = DecisionView.ALLOWED,
            granted = PermissionGrant.CommandPrefix(words = listOf("curl", "-s")),
            note = null,
        )
        assertEquals("allowed · commands starting with curl -s", ChatWords.decision(prefix))
        val hosts = Decision(
            outcome = DecisionView.ALLOWED,
            granted = PermissionGrant.NetworkHosts(hosts = listOf("example.com")),
            note = null,
        )
        assertEquals("allowed · network access to example.com", ChatWords.decision(hosts))
    }

    @Test
    fun permissionsAndModesAreWordedFromTheCatalogue() {
        fun permission(
            value: String,
            name: String,
            custom: Boolean = false,
            unlisted: Boolean = false,
            neverAsks: Boolean = false,
            settable: Boolean = true,
            current: Boolean = false,
        ) = PermissionChoice(
            value = value,
            displayName = name,
            custom = custom,
            current = current,
            unlisted = unlisted,
            normal = false,
            neverAsks = neverAsks,
            settable = settable,
        )
        assertEquals("Accept edits", ChatWords.permission(permission("acceptEdits", "Accept edits")))
        assertEquals("Custom", ChatWords.permission(permission("", "", custom = true)))
        assertEquals("", ChatWords.permissionDetail(permission("auto", "Auto")))
        assertEquals("Acts without asking", ChatWords.permissionDetail(permission("full", "Full", neverAsks = true)))
        assertEquals("Reported by the agent", ChatWords.permissionDetail(permission("odd", "odd", unlisted = true)))
        assertEquals("Can\u2019t be picked from here", ChatWords.permissionDetail(permission("auto", "Auto", settable = false)))
        assertEquals(
            "Plan",
            ChatWords.mode(ModeChoice("plan", "Plan", current = true, unlisted = false, normal = false)),
        )
        val switching = Choice(
            outcome = ChoiceOutcome.AllowAlways(
                subjects = emptyList(),
                directories = emptyList(),
                mode = "acceptEdits",
                modeName = "Accept edits",
                scope = Scope.Session,
            ),
            primary = false,
            takesNote = false,
            refuses = false,
        )
        assertEquals("Switch to Accept edits", ChatWords.choice(switching))
        assertEquals("Switch to Accept edits", ChatWords.scopeRow(switching).title)
        assertEquals(
            "Permissions · Accept edits",
            ChatWords.permissionsItem(
                SettingsView(
                    models = emptyList(),
                    efforts = emptyList(),
                    permissions = listOf(permission("acceptEdits", "Accept edits", current = true)),
                    modes = emptyList(),
                    changeable = Changeability(true, true, true, false),
                    commands = emptyList(),
                ),
            ),
        )
    }

    @Test
    fun choicesAreStatedAsOutcomes() {
        val always = Choice(
            outcome = ChoiceOutcome.AllowAlways(
                subjects = listOf("cargo test"),
                directories = emptyList(),
                mode = "",
                modeName = "",
                scope = Scope.Project,
            ),
            primary = false,
            takesNote = false,
            refuses = false,
        )
        assertEquals("Always allow cargo test in this project", ChatWords.choice(always))
        assertEquals(
            "Allow commands starting with curl -s",
            ChatWords.choice(Choice(ChoiceOutcome.AllowSimilar(listOf("curl", "-s")), primary = false, takesNote = false, refuses = false)),
        )
        assertEquals(
            "Deny\u2026",
            ChatWords.choice(Choice(ChoiceOutcome.Deny, primary = false, takesNote = true, refuses = true)),
        )
        assertEquals(
            "Allow network access to localhost",
            ChatWords.choice(Choice(ChoiceOutcome.AllowNetwork(listOf("localhost")), primary = false, takesNote = false, refuses = false)),
        )
        assertEquals(
            "Allow",
            ChatWords.button(Choice(ChoiceOutcome.AllowOnce, primary = true, takesNote = false, refuses = false)),
        )
        assertEquals(
            "Deny",
            ChatWords.button(Choice(ChoiceOutcome.Deny, primary = false, takesNote = true, refuses = true)),
        )
        val approveSwitch = Choice(ChoiceOutcome.ApprovePlan("auto", "Auto"), primary = true, takesNote = false, refuses = false)
        assertEquals("Approve and switch to Auto", ChatWords.choice(approveSwitch))
        assertEquals("Switch to Auto", ChatWords.planSwitch(approveSwitch))
        assertEquals("I\u2019m done", ChatWords.choice(Choice(ChoiceOutcome.OpenLink, primary = true, takesNote = false, refuses = false)))
    }

    @Test
    fun theActivityLineNamesWhatIsHappeningAndForHowLong() {
        assertEquals(
            "Running cargo test · 12s",
            ChatWords.activity(ActivityKind.Running(key = "k"), elapsedMs = 12_400L, subject = "cargo test"),
        )
        assertEquals("Working · 24s", ChatWords.activity(ActivityKind.Working, elapsedMs = 24_000L, subject = null))
        assertEquals("Thinking", ChatWords.activity(ActivityKind.Thinking, elapsedMs = 24_000L, subject = null))
        assertEquals(
            "3 subagents working",
            ChatWords.activity(ActivityKind.Subagents(count = 3u), elapsedMs = 5_000L, subject = null),
        )
        val waiting = GroupState(
            agents = 3u,
            running = 2u,
            needsYou = 1u,
            idle = 0u,
            finished = 0u,
            ended = 0u,
            failed = 0u,
            unknown = 0u,
            summary = sh.amux.uiview.SubagentGroupSummary(
                total = 3u,
                parts = listOf(
                    sh.amux.uiview.StandingCount(sh.amux.uiview.AgentStanding.RUNNING, 2u),
                    sh.amux.uiview.StandingCount(sh.amux.uiview.AgentStanding.NEEDS_YOU, 1u),
                ),
                standing = sh.amux.uiview.AgentStanding.NEEDS_YOU,
            ),
        )
        assertEquals(
            "3 subagents · 2 running · 1 waiting on you",
            ChatWords.activity(ActivityKind.Subagents(count = 3u), elapsedMs = 5_000L, subject = null, subagents = waiting),
        )
        val working = GroupState(
            agents = 3u,
            running = 3u,
            needsYou = 0u,
            idle = 0u,
            finished = 0u,
            ended = 0u,
            failed = 0u,
            unknown = 0u,
            summary = sh.amux.uiview.SubagentGroupSummary(
                total = 3u,
                parts = listOf(sh.amux.uiview.StandingCount(sh.amux.uiview.AgentStanding.RUNNING, 3u)),
                standing = sh.amux.uiview.AgentStanding.RUNNING,
            ),
        )
        assertEquals(
            "3 subagents working",
            ChatWords.activity(ActivityKind.Subagents(count = 3u), elapsedMs = 5_000L, subject = null, subagents = working),
        )
        assertEquals("Compacting", ChatWords.activity(ActivityKind.Compacting, elapsedMs = 5_000L, subject = null))
        assertEquals("Running safety checks", ChatWords.activity(ActivityKind.SafetyCheck, elapsedMs = 5_000L, subject = null))
        assertEquals(
            "Retrying · attempt 2 of 10",
            ChatWords.activity(ActivityKind.Retrying(2u, 10u, null), elapsedMs = 0L, subject = null),
        )
        assertEquals(
            "Retrying · attempt 2 of 10 · in 9s",
            ChatWords.activity(ActivityKind.Retrying(2u, 10u, 20_000L), elapsedMs = 1_000L, subject = null, sinceMs = 10_000L),
        )
    }

    @Test
    fun theActivityLineComesInWordsSubjectAndTime() {
        val parts = ChatWords.activityParts(ActivityKind.Running(key = "k"), elapsedMs = 12_400L, subject = "cargo test")
        assertEquals("Running", parts.words)
        assertEquals("cargo test", parts.subject)
        assertEquals("12s", parts.time)
        assertNull(ChatWords.activityParts(ActivityKind.Running(key = "k"), elapsedMs = 0L, subject = "").subject)
    }

    @Test
    fun theTaskChipNamesTheTaskInProgress() {
        val tasks = TasksView(
            done = 1u,
            total = 3u,
            current = "Splitting the lexer",
            entries = listOf(
                TaskLine(subject = "Read the parser", mark = TaskMark.DONE),
                TaskLine(subject = "Split the lexer", mark = TaskMark.CURRENT),
                TaskLine(subject = "Run the tests", mark = TaskMark.TODO),
            ),
        )
        assertEquals("Split the lexer", ChatWords.headTask(tasks))
        val waiting = tasks.copy(
            entries = listOf(
                TaskLine(subject = "Read the parser", mark = TaskMark.DONE),
                TaskLine(subject = "Split the lexer", mark = TaskMark.DONE),
                TaskLine(subject = "Run the tests", mark = TaskMark.TODO),
            ),
        )
        assertEquals("Run the tests", ChatWords.headTask(waiting))
    }

    @Test
    fun theEmptyFieldSaysReplyOrWhySendingWaits() {
        assertEquals(
            "Reply",
            ChatWords.placeholder(Composer.Send, host = "Studio", reach = Reach.Online(RouteKind.DIRECT), working = false),
        )
        assertEquals(
            "Queue a message",
            ChatWords.placeholder(Composer.Send, host = "Studio", reach = Reach.Online(RouteKind.DIRECT), working = true),
        )
        assertEquals(
            "Studio is out of reach · your draft is kept",
            ChatWords.placeholder(Composer.Waiting(Waiting.DETACHED), host = "Studio", reach = Reach.Away, working = false),
        )
        assertEquals(
            "Studio unpaired this phone · your draft is kept",
            ChatWords.placeholder(Composer.Waiting(Waiting.DETACHED), host = "Studio", reach = Reach.Offline(Offline.REVOKED), working = false),
        )
        assertEquals(
            "This phone is signed out · your draft is kept",
            ChatWords.placeholder(Composer.Waiting(Waiting.DETACHED), host = "Studio", reach = Reach.Offline(Offline.SIGNED_OUT), working = false),
        )
        assertEquals(
            "Catching up · your draft is kept",
            ChatWords.placeholder(Composer.Waiting(Waiting.CATCHING_UP), host = "Studio", reach = Reach.Online(RouteKind.DIRECT), working = false),
        )
        assertEquals(
            "Reconnecting · your draft is kept",
            ChatWords.placeholder(Composer.Waiting(Waiting.RECONNECTING), host = "Studio", reach = Reach.Online(RouteKind.DIRECT), working = false),
        )
        assertEquals(
            "Reply",
            ChatWords.placeholder(Composer.Waiting(Waiting.DETACHED), host = "Studio", reach = Reach.Away, connecting = true, working = false),
        )
        assertEquals(
            "Reply",
            ChatWords.placeholder(Composer.Resume, host = "Studio", reach = Reach.Online(RouteKind.DIRECT), working = false),
        )
    }

    @Test
    fun aSettledAgentsHeadSaysSettledUnlessItFailed() {
        assertEquals("Stopped", ChatWords.exited(ExitCause.Ended))
        assertEquals("Finished", ChatWords.exited(ExitCause.Finished))
        assertEquals("Settled", ChatWords.exited(ExitCause.Ended, settled = true))
        assertEquals("Settled", ChatWords.exited(ExitCause.Finished, settled = true))
        assertEquals("Claude exited: code 1", ChatWords.exited(ExitCause.Failed("Claude exited: code 1"), settled = true))
        assertEquals("Could not start", ChatWords.exited(ExitCause.Failed("could not start")))
    }

    @Test
    fun closeCutsNamesWhatSettlingStops() {
        assertEquals(
            "desk-1 is working and has 2 background jobs and 1 subagent.",
            ChatWords.closeCuts("desk-1", Attention.WORKING, jobs = 2, subAgents = 1),
        )
        assertEquals(
            "desk-1 needs you mid-turn.",
            ChatWords.closeCuts("desk-1", PhaseView.NeedsYou, jobs = 0, subAgents = 0),
        )
        assertEquals(
            "desk-1 has 1 background job.",
            ChatWords.closeCuts("desk-1", PhaseView.Idle, jobs = 1, subAgents = 0),
        )
        assertNull(ChatWords.closeCuts("desk-1", Attention.IDLE, jobs = 0, subAgents = 0))
    }

    @Test
    fun aReachedLimitIsNamedWithItsResetInAComposerThatStillSends() {
        val nowMs = 1_800_000_000_000L
        val now = Instant.ofEpochMilli(nowMs)
        val usage = UsageView(
            blocked = true,
            windows = listOf(
                UsageWindowView(label = UsageLabel.FiveHour, state = UsageState.BLOCKED, resetsAtMs = nowMs + 7_200_000L, usedPercent = 100.0),
                UsageWindowView(label = UsageLabel.Weekly(null), state = UsageState.OK, resetsAtMs = nowMs + 259_200_000L, usedPercent = 64.0),
            ),
            credits = null,
        )
        val reached = ChatWords.limitReached(usage, now = now, zone = ZoneOffset.UTC, locale = Locale.US)
        assertTrue(reached, reached.startsWith("5-hour limit reached · resets "))
        assertEquals(
            reached,
            ChatWords.placeholder(
                Composer.Send,
                host = "Studio",
                reach = Reach.Online(RouteKind.DIRECT),
                working = false,
                limit = reached,
            ),
        )
        val past = usage.copy(
            windows = listOf(usage.windows[0].copy(resetsAtMs = nowMs - 1L), usage.windows[1]),
        )
        assertEquals(
            "5-hour limit reached",
            ChatWords.limitReached(past, now = now, zone = ZoneOffset.UTC, locale = Locale.US),
        )
        assertEquals(
            "Usage limit reached",
            ChatWords.limitReached(UsageView(blocked = true, windows = emptyList(), credits = null), now = now),
        )
    }

    @Test
    fun aWindowOfUnknownUseReadsADashAndIsNeverTheFullest() {
        val now = Instant.ofEpochMilli(1_800_000_000_000L)
        val known = UsageWindowView(label = UsageLabel.FiveHour, state = UsageState.NEAR_LIMIT, resetsAtMs = null, usedPercent = 60.0)
        val unknown = UsageWindowView(label = UsageLabel.Named("overage"), state = UsageState.UNSPECIFIED, resetsAtMs = null, usedPercent = null)
        assertEquals("\u2014", ChatWords.used(unknown))
        assertEquals(
            "5-hour limit reached",
            ChatWords.limitReached(UsageView(blocked = true, windows = listOf(unknown, known), credits = null), now = now),
        )
    }

    @Test
    fun signingInIsAskedForOnTheAgentsHost() {
        assertEquals("Claude needs you to sign in", ChatWords.needsSignIn("Claude"))
        assertEquals(
            "Run claude and sign in with /login on desk.",
            ChatWords.signInSteps("Run claude and sign in with /login.", host = "desk"),
        )
        assertEquals("OpenCode needs you to sign in", ChatWords.needsSignIn("OpenCode"))
        assertEquals("Run codex login on desk.", ChatWords.signInSteps("Run codex login.", host = "desk"))
        // A host that gives no words for it still says where.
        assertEquals("Sign it in on desk.", ChatWords.signInSteps("", host = "desk"))
        assertEquals("Run codex login there.", ChatWords.signInStepsThere("Run codex login."))
    }

    @Test
    fun theSignInNoticeEndsSayingSendingTriesAgain() {
        val failed = SignInView(
            state = SignInState.FAILED,
            account = "ada@example.com",
            message = "OAuth token has expired.",
            providerName = "Claude",
            hint = "Run claude and sign in with /login.",
        )
        assertEquals(
            "Sign-in failed · ada@example.com\n" +
                "OAuth token has expired.\n" +
                "Run claude and sign in with /login on desk.\n" +
                "Signed in elsewhere? Send a message to try again.",
            ChatWords.signInDetail(failed, host = "desk"),
        )
        val signedOut = SignInView(
            state = SignInState.SIGNED_OUT,
            account = "",
            message = "",
            providerName = "Codex",
            hint = "Run codex login.",
        )
        assertEquals(
            "Signed out\nRun codex login on desk.\nSigned in elsewhere? Send a message to try again.",
            ChatWords.signInDetail(signedOut, host = "desk"),
        )
    }

    @Test
    fun aQueuedPromptSaysWhetherItWasSteered() {
        val queued = QueuedRow(
            inputId = ByteKey.of(1),
            text = emptyList(),
            steered = false,
            canWithdraw = true,
            canSendNow = true,
            fromAgent = null,
        )
        assertEquals("queued", ChatWords.queued(queued))
        assertEquals("steered", ChatWords.queued(queued.copy(steered = true)))
        assertEquals("queued from worker", ChatWords.queued(queued.copy(fromAgent = "worker")))
        assertEquals("may not have arrived", ChatWords.underway(Underway.MayNotHaveArrived, host = "Studio"))
        assertEquals("waiting for Studio\u2026", ChatWords.underway(Underway.Sending(waiting = true), host = "Studio"))
        assertEquals("sending", ChatWords.underway(Underway.Sending(waiting = false), host = "Studio"))
    }

    @Test
    fun aSecretAnswerIsNeverShownAndSkippedReadsSkipped() {
        assertEquals(
            "answered (hidden)",
            ChatWords.answer(AnswerView(emptyList(), emptyList(), hidden = true, skipped = false, note = null, other = null)),
        )
        assertEquals(
            "macOS, \u201CBSD\u201D",
            ChatWords.answer(AnswerView(listOf("macOS"), emptyList(), hidden = false, skipped = false, note = null, other = "BSD")),
        )
        assertEquals(
            "Skipped",
            ChatWords.answer(AnswerView(emptyList(), emptyList(), hidden = false, skipped = true, note = "later", other = null)),
        )
    }

    @Test
    fun everyFieldProblemAndNameProblemHasWords() {
        val problems = listOf(
            FieldProblem.Required,
            FieldProblem.NotANumber,
            FieldProblem.NotWholeNumber,
            FieldProblem.BelowMinimum(minimum = 1.0),
            FieldProblem.AboveMaximum(maximum = 2.5),
            FieldProblem.TooShort(minLength = 1u),
            FieldProblem.TooLong(maxLength = 80u),
            FieldProblem.TooFew(minItems = 2u),
            FieldProblem.TooMany(maxItems = 3u),
        )
        for (problem in problems) {
            assertTrue(problem.toString(), ChatWords.fieldProblem(problem).isNotEmpty())
        }
        assertEquals("At least 1", ChatWords.fieldProblem(FieldProblem.BelowMinimum(1.0)))
        assertEquals("At least 1 character", ChatWords.fieldProblem(FieldProblem.TooShort(1u)))
        assertEquals("At most 2.5", ChatWords.fieldProblem(FieldProblem.AboveMaximum(2.5)))
        for (problem in AgentNameProblem.entries) {
            assertTrue(problem.toString(), ChatWords.nameProblem(problem).isNotEmpty())
        }
    }

    @Test
    fun theReviewSaysHowMuchChangedAndWhatASentReviewCarries() {
        assertEquals("1 file, 18 added, 2 removed", ChatWords.changes(files = 1, added = 18, removed = 2))
        assertEquals("4 files, 0 added, 28 removed", ChatWords.changes(files = 4, added = 0, removed = 28))
        assertEquals("Comment on 1 line", ChatWords.commentOn(1))
        assertEquals("Comment on 5 lines", ChatWords.commentOn(5))
        assertEquals(
            "Review · 2 comments",
            ChatWords.chip(
                AttachmentView.SentReview(
                    comments = 2u,
                    review = SentReviewRef(reviewId = ByteKey.of(1), round = 1u, inputId = ByteKey.of(2)),
                    text = "see the review",
                ),
            ),
        )
    }

    @Test
    fun theReviewPageSaysWhatItIsAgainstAndWhatItsActsCameTo() {
        val header = ReviewHeader(
            baseBranch = "main", baseCommit = "b", snapshot = "s", view = ReviewView.ALL, comparedWith = "b",
            comparedBase = "", views = emptyList(), rounds = 0u, files = 3u, added = 9u, removed = 2u, drafts = 2u,
            sent = 1u, discardDrafts = true, startOver = true,
        )
        assertEquals("Since main", ChatWords.reviewAgainst(header))
        assertEquals("Uncommitted", ChatWords.reviewAgainst(header.copy(baseBranch = "")))
        assertEquals("Since your last review", ChatWords.reviewAgainst(header.copy(view = ReviewView.SINCE_LAST)))
        assertEquals("3 files · +9 \u22122 · 2 drafts · 1 sent", ChatWords.reviewCounts(header))
        assertEquals("Review · 1 comment", ChatWords.reviewChip(ReviewChip(comments = 1u, moved = false)))
        assertEquals("Discard 3 drafts?", ChatWords.discardDrafts(3))
        assertEquals("Done · 1 draft", ChatWords.reviewDone(1))
        assertEquals("Lines 41\u201342", ChatWords.reviewLines(41, 42))
        assertEquals("Line 7", ChatWords.reviewLines(7, 7))
        val ask = ReviewContextAsk(path = "a.rs", commit = "s", start = 46u, end = 65u, definition = null)
        assertEquals("20 lines down", ChatWords.reviewMore(ask, up = false))
        assertEquals("Up to impl Store", ChatWords.reviewMore(ask.copy(definition = "impl Store"), up = true))
        assertEquals("The rest of the file", ChatWords.reviewGap(ReviewGap(path = "a.rs", loading = false)))
        assertEquals("Refresh", ChatWords.reviewBannerAction(ReviewBanner.ChangedSince))
        assertNull(ChatWords.reviewBannerAction(ReviewBanner.NotOffered))
        assertNull(ChatWords.reviewNotice(ReviewOutcome.Done))
        assertNull(ChatWords.reviewNotice(ReviewOutcome.Unavailable))
        assertEquals("no space", ChatWords.reviewNotice(ReviewOutcome.Failed("no space")))
        assertEquals("This chat is closed.", ChatWords.reviewNotice(null))
    }

    @Test
    fun theModelChipSaysTheSummaryTheViewHandsOver() {
        val permission = PermissionChoice(
            value = "acceptEdits",
            displayName = "Accept edits",
            custom = false,
            current = true,
            unlisted = false,
            normal = false,
            neverAsks = false,
            settable = true,
        )
        val plan = ModeChoice(
            value = "plan",
            displayName = "Plan",
            current = true,
            unlisted = false,
            normal = false,
        )
        val summary = ControlsSummary(effort = "high", mode = null, model = "Sonnet 5", permission = null)
        val chip = ChatWords.chip(summary)
        assertEquals("Sonnet 5", chip?.model)
        assertEquals("high", chip?.detail)
        assertEquals(emptyList<String>(), chip?.unusual)

        val unusual = summary.copy(permission = permission, mode = plan)
        assertEquals(listOf("Accept edits", "Plan"), ChatWords.chip(unusual)?.unusual)

        val custom = permission.copy(custom = true, value = "", displayName = "")
        assertEquals("Custom", ChatWords.permission(custom))
        assertNull(ChatWords.chip(ControlsSummary(effort = null, mode = null, model = null, permission = null)))
    }

    @Test
    fun aContextNearItsEndIsSaidOnTheModelPillAndOnlyThen() {
        val summary = ControlsSummary(effort = "high", mode = null, model = "Sonnet 5", permission = null)
        val full = ContextView(usedTokens = 184_000uL, nearFull = true, percent = 92uL, windowTokens = 200_000uL)
        assertEquals(listOf("92% context"), ChatWords.chip(summary, context = full)?.unusual)
        val roomy = full.copy(nearFull = false)
        assertEquals(emptyList<String>(), ChatWords.chip(summary, context = roomy)?.unusual)
        assertEquals("184k of 200k tokens", ChatWords.contextUsed(full))
        assertEquals("184k tokens", ChatWords.contextUsed(full.copy(windowTokens = null)))
    }

    @Test
    fun linesAreCountedInWords() {
        assertEquals("1 line", ChatWords.lines(1))
        assertEquals("3 lines", ChatWords.lines(3))
    }

    @Test
    fun anEditCardThatCreatesItsFileSaysSo() {
        fun card(created: Boolean?, files: Int = 1, count: Long = 1L) = AskCard(
            kind = Kind.CODEX,
            key = "ask:1",
            itemKey = "",
            position = 1u,
            count = count.toUInt(),
            body = AskBody.Edit(
                path = "/work/notes.txt",
                files = files.toUInt(),
                added = 1u,
                removed = 0u,
                patch = emptyList(),
                reason = "",
                created = created,
                line = 1u,
            ),
            choices = emptyList(),
            replyInstead = false,
            stopsTurn = false,
            defaultToNo = false,
            state = CardState.Open,
        )
        assertEquals("Wants to edit a file", ChatWords.headline(card(false)))
        assertEquals("Wants to create a file", ChatWords.headline(card(true)))
        assertEquals("Wants to edit 3 files", ChatWords.headline(card(false, files = 3)))
        assertNull(ChatWords.position(card(false, count = 1L)))
        assertEquals("1 of 3", ChatWords.position(card(false, count = 3L)))
    }

    @Test
    fun aSubagentStandsAsItsFleetRowSays() {
        fun opened(phase: PhaseView, standing: sh.amux.uiview.AgentStanding) = OpenedAgent(
            agent = AgentKey(host = ByteKey.of(1), agent = ByteKey.of(2)),
            name = "Survey",
            kind = Kind.CLAUDE,
            phase = phase,
            standing = standing,
        )
        assertEquals("running", agentStandingOf(opened(PhaseView.Working, sh.amux.uiview.AgentStanding.RUNNING), CallPhase.SUCCEEDED).words)
        assertTrue(agentStandingOf(opened(PhaseView.Working, sh.amux.uiview.AgentStanding.RUNNING), CallPhase.SUCCEEDED).live)
        assertEquals("waiting on you", agentStandingOf(opened(PhaseView.NeedsYou, sh.amux.uiview.AgentStanding.NEEDS_YOU), CallPhase.RUNNING).words)
        assertFalse(agentStandingOf(opened(PhaseView.NeedsYou, sh.amux.uiview.AgentStanding.NEEDS_YOU), CallPhase.RUNNING).live)
        assertEquals("done", agentStandingOf(opened(PhaseView.Exited(ExitCause.Finished), sh.amux.uiview.AgentStanding.DONE), CallPhase.RUNNING).words)
        assertEquals("stopped", agentStandingOf(opened(PhaseView.Exited(ExitCause.Ended), sh.amux.uiview.AgentStanding.STOPPED), CallPhase.FAILED).words)
        assertEquals("failed", agentStandingOf(opened(PhaseView.Exited(ExitCause.Failed("code 1")), sh.amux.uiview.AgentStanding.FAILED), CallPhase.SUCCEEDED).words)
        assertEquals("done", agentStandingOf(null, CallPhase.SUCCEEDED).words)
        assertEquals("running", agentStandingOf(null, CallPhase.PENDING).words)
    }

    @Test
    fun aGroupSaysWhatItsSubagentsComeTo() {
        val state = GroupState(
            agents = 4u,
            running = 2u,
            needsYou = 1u,
            idle = 0u,
            finished = 1u,
            ended = 0u,
            failed = 0u,
            unknown = 0u,
            summary = sh.amux.uiview.SubagentGroupSummary(
                total = 4u,
                parts = listOf(
                    sh.amux.uiview.StandingCount(sh.amux.uiview.AgentStanding.RUNNING, 2u),
                    sh.amux.uiview.StandingCount(sh.amux.uiview.AgentStanding.NEEDS_YOU, 1u),
                    sh.amux.uiview.StandingCount(sh.amux.uiview.AgentStanding.DONE, 1u),
                ),
                standing = sh.amux.uiview.AgentStanding.NEEDS_YOU,
            ),
        )
        assertEquals("4 subagents", ChatWords.subagentGroup(4))
        assertEquals("1 subagent", ChatWords.subagentGroup(1))
        assertEquals("2 running · 1 waiting on you · 1 done", ChatWords.subagentGroupState(state))
        assertEquals(sh.amux.uiview.AgentStanding.NEEDS_YOU, ChatWords.subagentGroupStanding(state))

        val ended = GroupState(
            agents = 3u,
            running = 0u,
            needsYou = 0u,
            idle = 0u,
            finished = 1u,
            ended = 1u,
            failed = 0u,
            unknown = 1u,
            summary = sh.amux.uiview.SubagentGroupSummary(
                total = 3u,
                parts = listOf(
                    sh.amux.uiview.StandingCount(sh.amux.uiview.AgentStanding.DONE, 1u),
                    sh.amux.uiview.StandingCount(sh.amux.uiview.AgentStanding.STOPPED, 1u),
                ),
                standing = sh.amux.uiview.AgentStanding.DONE,
            ),
        )
        assertEquals("1 done · 1 stopped", ChatWords.subagentGroupState(ended))
        assertEquals(sh.amux.uiview.AgentStanding.DONE, ChatWords.subagentGroupStanding(ended))
        assertEquals(0u, EMPTY_GROUP_STATE.agents)
    }

    @Test
    fun aSubagentsComposerNamesWhoRunsIt() {
        assertEquals("Claude runs this subagent", ChatWords.nativeRunner("Claude"))
        assertEquals("Codex runs this subagent", ChatWords.nativeRunner("Codex"))
        assertEquals("Its provider runs this subagent", ChatWords.nativeRunner(null))
        assertEquals("Its provider runs this subagent", ChatWords.nativeRunner(""))
        assertEquals("It takes no messages.", ChatWords.nativeTakesNoMessages)
        assertEquals(
            "",
            ChatWords.placeholder(
                Composer.Native(stop = JobStop.Unavailable),
                host = "desk",
                reach = Reach.Online(RouteKind.DIRECT),
                working = true,
            ),
        )
        assertEquals(JobStop.Unavailable, Composer.Native(JobStop.Unavailable).nativeStop)
        assertNull(Composer.Send.nativeStop)
    }

    @Test
    fun miscRowAndOverviewHelpersFormatCleanly() {
        assertEquals("Cleared · user", ChatWords.boundary(BoundaryKind.CLEARED, "user"))
        assertEquals("amux stopped", ChatWords.boundary(BoundaryKind.DAEMON_LOST, ""))
        assertEquals("Auto-approved", ChatWords.autoReview(ReviewStatus.APPROVED, ""))
        assertEquals("Auto-reviewed custom", ChatWords.autoReview(ReviewStatus.UNSPECIFIED, "custom"))
        assertEquals("Searched the web", ChatWords.explore(ExploreVerb.WEB_SEARCH))
        assertEquals("a.kt (new file)", ChatWords.fileHeader(FileRow("a.kt", FileChangeView.Created(10u), 10u, 0u)))
        assertEquals("a.kt \u2192 b.kt", ChatWords.fileHeader(FileRow("a.kt", FileChangeView.Moved("b.kt"), 0u, 0u)))
        assertEquals(
            "Stop cargo test?",
            ChatWords.stopJob(JobRow(command = "cargo test\n--all", startedAtMs = 0L, kind = BackgroundKind.SHELL, stop = JobStop.Unavailable)),
        )
        assertEquals("github needs sign-in", ChatWords.failed(ServerView("github", "401", needsAuth = true)))
        assertEquals("linear failed to start", ChatWords.failed(ServerView("linear", "boom", needsAuth = false)))
        assertEquals(
            "hello [img.png · 2 KB]",
            ChatWords.text(
                listOf(
                    Segment.Text("hello "),
                    Segment.Attachment(AttachmentView.Image(BlobRef(ByteKey.EMPTY, "img.png", "image/png", 2048uL))),
                ),
            ),
        )
        assertEquals(ChatWords.AttachmentKind.Empty, ChatWords.chipKind(AttachmentView.Empty))
        assertEquals("Replied instead", ChatWords.resolution(Resolution.REPLIED, "Done"))
        assertEquals("CODEX PERMISSIONS", ChatWords.permissionsHeading("Codex"))
        assertEquals("OPENCODE PERMISSIONS", ChatWords.permissionsHeading("OpenCode"))
        assertEquals("PERMISSIONS", ChatWords.permissionsHeading(null))
        assertEquals(
            "/review, from user",
            ChatWords.command(CommandView("/review", "Review code", "", "user", "/", false)),
        )
        val card = FleetCard(
            agent = AgentKey(ByteKey.of(1), ByteKey.of(2)),
            name = "child",
            handle = "child",
            kind = Kind.CODEX,
            provider = "codex",
            providerName = "Codex",
            attention = Attention.WORKING,
            state = RowState.HostAway,
            folder = "~/src",
            phaseSinceMs = 0L,
            host = "desk",
            hostReach = Reach.Away,
            place = "src",
            placeAndDevice = "src",
            familyAttention = Attention.WORKING,
            members = 1u,
            descendants = 0u,
            backgroundJobs = 0u,
            closeHeld = false,
            filing = Filing.OPEN,
            topLevel = false,
            native = false,
        )
        assertEquals("desk away", ChatWords.childState(card))
        assertEquals("Started 1 agent", ChatWords.started(1))
        assertEquals("Started 3 agents", ChatWords.started(3))
    }

    @Test
    fun aTerminalsOutputIsNamedByItsCommand() {
        fun chip(command: String, exit: Int?, text: String = "one\ntwo") = ChatWords.chip(
            AttachmentView.Terminal(
                TerminalCard(
                    name = "terminal-output.txt",
                    command = command,
                    exitCode = exit,
                    durationMs = null,
                    cwd = "",
                    text = text,
                    file = null,
                    tail = emptyList(),
                ),
            ),
        )

        assertEquals("$ cargo test · exit 101", chip("cargo test", 101))
        assertEquals("$ for f in *; do", chip("for f in *; do\n  echo \$f\ndone", 0))
        assertEquals("$ sleep 9", chip("sleep 9", null))
        assertEquals("terminal-output.txt · 2 lines", chip("", null))
    }
}
