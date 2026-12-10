package sh.amux.testsupport

import sh.amux.features.ChatSubject
import sh.amux.wire.ByteKey
import sh.amux.uistate.Activity
import sh.amux.uiview.RowState
import sh.amux.uiview.TaskMark
import sh.amux.uiview.TaskLine
import sh.amux.uiview.TasksView
import sh.amux.uistate.ActivityKind
import sh.amux.uistate.AgentKey
import sh.amux.uiview.AskBody
import sh.amux.uiview.AskCard
import sh.amux.uiview.AskRow
import sh.amux.uistate.Attention
import sh.amux.wire.BackgroundKind
import sh.amux.uiview.CallPhase
import sh.amux.uiview.CardState
import sh.amux.wire.ChangeTotals
import sh.amux.uiview.ChangedFile
import sh.amux.uiview.Changeability
import sh.amux.uiview.Changes
import sh.amux.appvalues.ChatFrame
import sh.amux.uiview.Choice
import sh.amux.uiview.ChoiceOutcome
import sh.amux.uistate.Composer
import sh.amux.uiview.Decision
import sh.amux.uiview.DecisionView
import sh.amux.appvalues.Directory
import sh.amux.uiview.EffortChoice
import sh.amux.uistate.ExitCause
import sh.amux.uiview.ExploreVerb
import sh.amux.uiview.FamilyHeader
import sh.amux.uiview.FileChangeView
import sh.amux.uiview.FileRow
import sh.amux.uiview.FileStatus
import sh.amux.uiview.PatchHunk
import sh.amux.uiview.HunkStart
import sh.amux.uiview.FilePatch
import sh.amux.wire.Filing
import sh.amux.uiview.FleetCard
import sh.amux.uiview.Folder
import sh.amux.uiview.FormField
import sh.amux.uiview.FormFieldKind
import sh.amux.uiview.FormValue
import sh.amux.wire.Git
import sh.amux.uiview.GroupState
import sh.amux.uiview.HostGroup
import sh.amux.appvalues.HostProvider
import sh.amux.appvalues.HostView
import sh.amux.uiview.JobRow
import sh.amux.uistate.JobStop
import sh.amux.wire.Kind
import sh.amux.uiview.LineKind
import sh.amux.uiview.Markdown
import sh.amux.uiview.ModelChoice
import sh.amux.uiview.Offline
import sh.amux.uiview.OpenedAgent
import sh.amux.uiview.OptionView
import sh.amux.uiview.PatchLine
import sh.amux.appvalues.PendingPair
import sh.amux.uiview.PermissionChoice
import sh.amux.uiview.PermissionGrant
import sh.amux.uistate.PhaseView
import sh.amux.uiview.PlanVerdict
import sh.amux.wire.Platform
import sh.amux.uiview.QuestionView
import sh.amux.uiview.QueuedRow
import sh.amux.uiview.Reach
import sh.amux.uistate.Refusal
import sh.amux.uistate.RefusalReason
import sh.amux.wire.RouteKind
import sh.amux.uiview.Row
import sh.amux.uiview.ProsePart
import sh.amux.uiview.RowKind
import sh.amux.uiview.TurnClosing
import sh.amux.uiview.TurnEnding
import sh.amux.uiview.Scope
import sh.amux.uiview.Segment
import sh.amux.uiview.ServerView
import sh.amux.uiview.SettingsView
import sh.amux.wire.SignInState
import sh.amux.uiview.SignInView
import sh.amux.uiview.UsageLabel
import sh.amux.wire.UsageState
import sh.amux.uiview.UsageView
import sh.amux.uiview.UsageWindowView
import sh.amux.uiview.TokenKind
import sh.amux.uiview.SentReviewRef
import sh.amux.uiview.ReviewViewTab
import sh.amux.uiview.ReviewView
import sh.amux.uiview.ReviewRun
import sh.amux.uiview.ReviewRowOf
import sh.amux.uiview.ReviewRow
import sh.amux.uiview.ReviewPage
import sh.amux.uiview.ReviewHunkHead
import sh.amux.uiview.ReviewHeader
import sh.amux.uiview.ReviewGap
import sh.amux.uiview.ReviewFileHead
import sh.amux.uiview.ReviewFileFlag
import sh.amux.uiview.ReviewEmpty
import sh.amux.uiview.ReviewContextAsk
import sh.amux.uiview.ReviewCommentState
import sh.amux.uiview.ReviewCommentRow
import sh.amux.uiview.ReviewCommentAt
import sh.amux.uiview.ReviewCodeLine
import sh.amux.uiview.ReviewBanner
import sh.amux.uiview.ReviewAnchor

/**
 * The iOS catalogue's invented content, value for value: the chats, asks
 * and machines of `CatalogFixtures` in `apps/apple/Amux/Debug/ComponentCatalog.swift`.
 *
 * A story here and its namesake in the iOS catalogue are compared side by
 * side, so they must draw the same names, ages, words and rows; any
 * difference left in a picture is then the app's, not the data's. A change to
 * one side belongs in the other.
 */
internal object CatalogFixtures {
    /** The catalogue's clock: every age and reset is read against it. */
    const val NOW_MS: Long = 1_790_000_000_000L

    private const val MINUTE_MS: Long = 60_000L
    private const val DAY_MS: Long = 86_400_000L

    // --- Chat ---------------------------------------------------------------

    val subject = ChatSubject(
        name = "refactor-auth",
        host = "Studio",
        directory = "/Users/ada/src/amux",
        branch = "ada/refactor-auth",
        reach = Reach.Online(RouteKind.DIRECT),
    )
    val closedSubject = subject.copy(filing = Filing.CLOSED)
    val awaySubject = ChatSubject(
        name = "refactor-auth",
        host = "Studio",
        directory = "/Users/ada/src/amux",
        reach = Reach.Away,
    )

    val git = Git(
        baseBranch = "main",
        branch = "refactor-auth",
        onBranch = ChangeTotals(files = 6u, added = 120u, removed = 30u),
        uncommitted = ChangeTotals(files = 5u, added = 56u, removed = 20u),
    )

    val changes = Changes(
        totals = ChangeTotals(files = 5u, added = 56u, removed = 20u),
        folders = listOf(
            Folder(
                path = "",
                files = listOf(
                    ChangedFile(path = "README.md", name = "README.md", added = 2u, removed = 0u, status = FileStatus.MODIFIED, binary = false, language = "markdown"),
                ),
            ),
            Folder(
                path = "crates/amux-ui/src/",
                files = listOf(
                    ChangedFile(path = "crates/amux-ui/src/errors.rs", name = "errors.rs", added = 20u, removed = 0u, status = FileStatus.ADDED, binary = false, language = "rust"),
                    ChangedFile(path = "crates/amux-ui/src/pairing.rs", name = "pairing.rs", added = 25u, removed = 8u, status = FileStatus.MODIFIED, binary = false, language = "rust"),
                    ChangedFile(path = "crates/amux-ui/src/strip.rs", name = "strip.rs", added = 0u, removed = 12u, status = FileStatus.DELETED, binary = false, language = "rust"),
                ),
            ),
            Folder(
                path = "docs/",
                files = listOf(
                    ChangedFile(path = "docs/PAIRING.md", name = "PAIRING.md", added = 9u, removed = 0u, status = FileStatus.ADDED, binary = false, language = "markdown"),
                ),
            ),
        ),
    )

    /**
     * A busy chat's surroundings: two jobs, five changed files, a tool
     * server that needs signing in and three usage windows.
     */
    val surroundings: ScriptedChat.Surroundings = ScriptedChat.strip(
        usage = UsageView(
            blocked = false,
            windows = listOf(
                UsageWindowView(label = UsageLabel.FiveHour, state = UsageState.NEAR_LIMIT, resetsAtMs = null, usedPercent = 91.0),
                UsageWindowView(label = UsageLabel.Weekly(model = null), state = UsageState.OK, resetsAtMs = NOW_MS + 4 * DAY_MS, usedPercent = 40.0),
                UsageWindowView(label = UsageLabel.Weekly(model = "Fable"), state = UsageState.NEAR_LIMIT, resetsAtMs = NOW_MS + 4 * DAY_MS, usedPercent = 84.0),
            ),
            credits = null,
        ),
        failedServers = listOf(ServerView(name = "github", error = "The token expired.", needsAuth = true)),
        git = git,
        changes = changes,
    ).let { strip ->
        strip.copy(
            overview = strip.overview.copy(
                jobs = listOf(
                    JobRow(
                        command = "npm run dev -- --port 5173",
                        startedAtMs = NOW_MS - 14 * MINUTE_MS,
                        kind = BackgroundKind.SHELL,
                        stop = JobStop.Offered("b1"),
                    ),
                    JobRow(
                        command = "cargo watch -x 'test -p amux-ui'",
                        startedAtMs = NOW_MS - 40_000L,
                        kind = BackgroundKind.SHELL,
                        stop = JobStop.Stopping,
                    ),
                ),
                changes = changes,
            ),
        )
    }

    /**
     * Prompts behind a running turn: one that can be withdrawn or sent now,
     * one steering, one from another agent.
     */
    val queue = listOf(
        QueuedRow(ByteKey.of(1), listOf(Segment.Text("Then run the Windows check.")), steered = false, canWithdraw = true, canSendNow = true),
        QueuedRow(ByteKey.of(2), listOf(Segment.Text("Use the new error table instead.")), steered = true, canWithdraw = false, canSendNow = false),
        QueuedRow(ByteKey.of(3), listOf(Segment.Text("worker-2 finished the specs.")), steered = false, canWithdraw = false, canSendNow = true, fromAgent = "worker-2"),
    )

    val failedSignIn = SignInView(
        state = SignInState.FAILED,
        account = "ada@example.com",
        message = "OAuth token has expired.",
        providerName = "Claude",
        hint = "Run claude and sign in with /login.",
    )

    private fun r(
        id: String,
        order: Long,
        kind: RowKind,
        attention: Boolean = false,
        decision: Decision? = null,
    ): Row = ScriptedChat.row(id, order, kind, attention = attention, decision = decision)

    private fun command(
        command: String,
        state: CallPhase,
        exit: Int? = 0,
        ms: Long? = null,
        output: List<String> = emptyList(),
        more: Long = 0L,
        description: String = "",
    ): RowKind = RowKind.Command(
        command = command,
        description = description,
        state = state,
        outputTrimmed = false,
        outputTail = emptyList(),
        outputLines = (output.size + more.toInt()).toUInt(),
        durationMs = ms,
        exitCode = exit,
    )

    private fun edit(path: String, added: Int, removed: Int): RowKind = RowKind.FileChange(
        files = listOf(FileRow(path = path, change = FileChangeView.Edited, added = added.toUInt(), removed = removed.toUInt())),
        state = CallPhase.SUCCEEDED,
    )

    /** A prompt in words the markdown fixtures do not hold, drawn as plain text. */
    private fun said(text: String): RowKind =
        RowKind.Prompt(text = listOf(ProsePart.Text(plainMarkdown(text))), steered = false)

    /** The agent's words, drawn as plain text. */
    private fun says(text: String): RowKind =
        RowKind.Prose(text = listOf(ProsePart.Text(plainMarkdown(text))), streaming = false, workingNote = false)

    private fun prompt(text: String): RowKind = RowKind.Prompt(text = listOf(prosePart(text)), steered = false)

    private fun prose(text: String): RowKind =
        RowKind.Prose(text = listOf(prosePart(text)), streaming = false, workingNote = false)

    private fun explore(verb: ExploreVerb, subject: String, state: CallPhase = CallPhase.SUCCEEDED): RowKind =
        RowKind.Explore(verb = verb, subject = subject, state = state, result = "")

    /**
     * A finished turn: the prompt, its line, one run of steps the agent took
     * (a failed check it fixed, a lint it left failing, a command the person
     * refused) folded away under the line, and its answer.
     */
    val conversation: List<Row> = listOf(
        r("c02", 2, prompt("Collapse the pairing errors onto one string.")),
        ScriptedChat.turnLine(1L, order = 2, endedOrder = 15, durationMs = 102_000L),
    ) + ScriptedChat.finished(1L, ScriptedChat.run(
        listOf(
            r("c03", 3, RowKind.Thinking(text = "", open = false, durationMs = 8_000L)),
            r("c04", 4, explore(ExploreVerb.SEARCH, "INVALID_PIN")),
            r("c05", 5, explore(ExploreVerb.READ, "crates/wire/src/codes.rs")),
            r("c06", 6, explore(ExploreVerb.READ, "crates/amux-ui/src/pairing.rs")),
            r("c07", 7, edit("crates/amux-ui/src/pairing.rs", 9, 14)),
            r("c08", 8, command("cargo check -p amux-ui", CallPhase.FAILED, exit = 101, ms = 4_200L, output = listOf("error[E0308]: mismatched types"), more = 214L)),
            r("c09", 9, edit("crates/amux-ui/src/pairing.rs", 2, 1)),
            r("c10", 10, command("cargo check -p amux-ui", CallPhase.SUCCEEDED, ms = 3_900L)),
            r(
                "c11",
                11,
                RowKind.FileChange(
                    files = listOf(
                        FileRow(
                            path = "crates/amux-ui/tests/spec/pairing_copy.rs",
                            change = FileChangeView.Created(lines = 38u),
                            added = 38u,
                            removed = 0u,
                        ),
                    ),
                    state = CallPhase.SUCCEEDED,
                ),
            ),
            r(
                "c12",
                12,
                command("cargo test -p amux-ui", CallPhase.SUCCEEDED, ms = 12_000L),
                decision = Decision(outcome = DecisionView.ALLOWED, granted = PermissionGrant.Session),
            ),
            r("c13", 13, command("cargo clippy -p amux-ui", CallPhase.FAILED, exit = 1, ms = 6_100L, output = listOf("warning: unused import: `PinError`"), more = 12L)),
            r(
                "c14",
                14,
                command("rm -rf target", CallPhase.DENIED, exit = null),
                decision = Decision(outcome = DecisionView.DENIED, note = "Use cargo clean instead"),
            ),
        ),
        failed = setOf("c13"),
    )) + listOf(
        r("c15", 15, prose("Done. The three arms are one now, and the new test asserts on the single string. Clippy still flags an unused import I left for you to decide on.")),
    )

    /**
     * The finished turn, then one the person stopped, one that failed with
     * the provider's words, and one the provider exited under.
     */
    val endings: List<Row> = conversation + listOf(
        r("s01", 30, said("Soak the relay for an hour.")),
        ScriptedChat.turnLine(2L, order = 30, endedOrder = 31, outcome = TurnEnding.STOPPED, durationMs = 12_000L),
    ) + ScriptedChat.finished(2L, listOf(r("s02", 31, command("scripts/soak --for 1h", CallPhase.FAILED, exit = null, description = "Soak the relay")))) + listOf(
        r("f01", 40, said("Publish the notes.")),
        ScriptedChat.turnLine(
            3L,
            order = 40,
            endedOrder = 40,
            outcome = TurnEnding.FAILED,
            durationMs = 2_000L,
            closing = "Invalid API key \u00b7 Please run /login",
        ),
        r("x01", 50, said("Tidy the stale fixtures.")),
        ScriptedChat.turnLine(
            4L,
            order = 50,
            endedOrder = 52,
            outcome = TurnEnding.EXITED,
            durationMs = 180_000L,
        ),
    ) + ScriptedChat.finished(4L, listOf(r("x02", 51, explore(ExploreVerb.READ, "fixtures/stale.json")))) + listOf(
        r("x03", 52, says("Two fixtures are stale; removing them next."))
            .copy(closing = TurnClosing(words = "Claude exited: exit code 1", failed = false)),
    )

    /** The finished turn, then a second one the agent is still at: five steps in, its newest running. */
    val working: List<Row> = conversation + listOf(
        r("w01", 20, prompt("Drop the unused import and run the whole suite.")),
    ) + ScriptedChat.run(
        listOf(
            r("w02", 21, explore(ExploreVerb.READ, "crates/amux-ui/src/pairing.rs")),
            r(
                "w03",
                22,
                RowKind.FileChange(
                    files = listOf(FileRow(path = "crates/amux-ui/src/pairing.rs", change = FileChangeView.Edited, added = 0u, removed = 1u)),
                    state = CallPhase.SUCCEEDED,
                ),
            ),
            r("w04", 23, command("cargo clippy -p amux-ui", CallPhase.SUCCEEDED, ms = 5_800L)),
            r("w05", 24, explore(ExploreVerb.SEARCH, "pairing_copy")),
            r("w06", 25, command("cargo test --workspace", CallPhase.RUNNING, exit = null, description = "Run the whole suite")),
        ),
        live = true,
    )

    /** The turn's newest step, the command whose ask stands in the composer's place. */
    val askedCommand: Row = r("x6", 60, command("cargo test -p amux-ui", CallPhase.ASKING, exit = null), attention = true)

    /** The working turn's activity: the whole suite running for 33 seconds. */
    val workingActivity = Activity(kind = ActivityKind.Running("w06"), sinceMs = NOW_MS - 33_000L, turnSinceMs = NOW_MS - 33_000L)

    const val PLAN_TITLE = "Collapse the pairing failures onto one message"
    const val PLAN_SOURCE = "The client maps gRPC statuses onto distinct strings in three places. The protocol refuses " +
        "to distinguish them, so the client must not either.\n\n" +
        "1. One arm, one string\n" +
        "2. Update the three specs"
    val PLAN_BODY: Markdown = MarkdownFixtures.parsed(PLAN_SOURCE)

    /** A prompt, the agent's look around, and the plan it proposed. */
    val planned: List<Row> = listOf(
        r("p1", 1, prompt("Plan how to collapse the pairing errors.")),
        r("e1", 2, explore(ExploreVerb.SEARCH, "INVALID_PIN")),
        r("e2", 3, explore(ExploreVerb.READ, "wire/src/codes.rs")),
        r(
            "l1",
            4,
            RowKind.Ask(
                AskRow.Plan(
                    body = PLAN_BODY,
                    verdict = PlanVerdict.OPEN,
                    mode = "",
                    modeName = "",
                    writing = false,
                    note = null,
                    title = PLAN_TITLE,
                ),
            ),
        ),
    )

    // --- Subagents ----------------------------------------------------------

    /** An agent its parent's provider runs, as the fleet keys it on Studio. */
    fun subagent(index: Int): AgentKey = AgentKey(host = ByteKey(ByteArray(16) { 1 }), agent = ByteKey(ByteArray(16) { index.toByte() }))

    private fun standingOf(phase: PhaseView): sh.amux.uiview.AgentStanding = when (phase) {
        PhaseView.Starting, PhaseView.Working -> sh.amux.uiview.AgentStanding.RUNNING
        PhaseView.NeedsYou -> sh.amux.uiview.AgentStanding.NEEDS_YOU
        PhaseView.Idle -> sh.amux.uiview.AgentStanding.IDLE
        is PhaseView.Exited -> when (phase.cause) {
            ExitCause.Finished -> sh.amux.uiview.AgentStanding.DONE
            ExitCause.Ended -> sh.amux.uiview.AgentStanding.STOPPED
            is ExitCause.Failed -> sh.amux.uiview.AgentStanding.FAILED
        }
    }

    private fun opened(index: Int, title: String, phase: PhaseView): OpenedAgent =
        OpenedAgent(
            agent = subagent(index),
            name = title,
            kind = Kind.CLAUDE,
            phase = phase,
            standing = standingOf(phase),
        )

    /** The Agent call that started subagent [agent]. */
    private fun call(id: String, order: Long, description: String, agent: Int, state: CallPhase): Row = ScriptedChat.row(
        id,
        order,
        RowKind.Subagent(description = description, continued = false, background = false, state = state, answer = "", durationMs = null),
        opens = subagent(agent).agent,
    )

    /** The four subagents the delegating turn starts, by where each stands. */
    private val delegated: List<Triple<Int, String, PhaseView>> = listOf(
        Triple(21, "Survey the relay’s retry path", PhaseView.Working),
        Triple(22, "Check the Windows build", PhaseView.NeedsYou),
        Triple(23, "Find every INVALID_PIN reader", PhaseView.Exited(ExitCause.Finished)),
        Triple(24, "Read the pairing spec", PhaseView.Working),
    )

    val delegatedAgents: Map<ByteKey, OpenedAgent> =
        delegated.associate { (index, title, phase) -> subagent(index).agent to opened(index, title, phase) }

    /** The group row's key: its first call. */
    const val DELEGATED_GROUP = "d04"

    val delegatedState = GroupState(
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
                sh.amux.uiview.StandingCount(standing = sh.amux.uiview.AgentStanding.RUNNING, count = 2u),
                sh.amux.uiview.StandingCount(standing = sh.amux.uiview.AgentStanding.NEEDS_YOU, count = 1u),
                sh.amux.uiview.StandingCount(standing = sh.amux.uiview.AgentStanding.DONE, count = 1u),
            ),
            standing = sh.amux.uiview.AgentStanding.NEEDS_YOU,
        ),
    )

    /** What the activity line says of the subagents still at work. */
    val delegatedLive = GroupState(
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
                sh.amux.uiview.StandingCount(standing = sh.amux.uiview.AgentStanding.RUNNING, count = 2u),
                sh.amux.uiview.StandingCount(standing = sh.amux.uiview.AgentStanding.NEEDS_YOU, count = 1u),
            ),
            standing = sh.amux.uiview.AgentStanding.NEEDS_YOU,
        ),
    )

    /** A turn that hands its work to four subagents at once, its calls folded into one group. */
    val delegating: List<Row> = conversation + listOf(
        r("d01", 30, prompt("Split the pairing audit four ways and report back.")),
        r("d02", 31, RowKind.Thinking(text = "", open = false, durationMs = 3_000L)),
        r("d03", 32, prose("Starting four subagents, one per area.")),
    ) + ScriptedChat.group(
        delegated.mapIndexed { index, (agent, title, _) ->
            call("d0${index + 4}", 33L + index, title, agent = agent, state = CallPhase.RUNNING)
        },
    )

    val delegatingActivity = Activity(kind = ActivityKind.Subagents(3u), sinceMs = NOW_MS - 41_000L, turnSinceMs = NOW_MS - 41_000L)

    /** Subagent 21's own chat: the task its parent gave it, its thinking, the tools it ran and its answer so far. */
    val subagentWork: List<Row> = listOf(
        r("s01", 1, prompt("Survey the relay’s retry path: where a dropped link is retried, and what bounds it.")),
        r("s02", 2, RowKind.Thinking(text = "The retry lives in the link layer, so start at the dialler.", open = false, durationMs = 2_000L)),
    ) + ScriptedChat.run(
        listOf(
            r("s03", 3, explore(ExploreVerb.SEARCH, "retry_after")),
            r("s04", 4, explore(ExploreVerb.READ, "crates/relay-core/src/dial.rs")),
            r("s05", 5, command("cargo test -p relay-core retry", CallPhase.SUCCEEDED, ms = 6_100L)),
        ),
    ) + listOf(
        r("s06", 6, prose("The dialler retries a dropped link with backoff capped at 30 s, and gives up after the link’s deadline. The cap is `MAX_BACKOFF` in dial.rs.")),
        r("s07", 7, explore(ExploreVerb.READ, "crates/relay-core/src/link.rs", CallPhase.RUNNING)),
    )

    fun nativeFrame(stop: JobStop): ChatFrame = ScriptedChat.frame(
        name = "sub-3f9a01c2",
        kind = Kind.CLAUDE,
        phase = PhaseView.Working,
        mode = Composer.Native(stop),
        activity = Activity(kind = ActivityKind.Running("s07"), sinceMs = NOW_MS - 19_000L, turnSinceMs = NOW_MS - 19_000L),
    )

    val nativeSubject = ChatSubject(
        name = "Survey the relay’s retry path",
        host = "Studio",
        directory = "",
        reach = Reach.Online(RouteKind.DIRECT),
        topLevel = false,
        native = true,
    )

    /** The parent the subagent's chat leads back to. */
    val nativeFamily = FamilyHeader(
        children = emptyList(),
        attention = Attention.WORKING,
        needYou = 0u,
        parent = FleetCard(
            agent = AgentKey(host = ByteKey(ByteArray(16) { 1 }), agent = ByteKey(ByteArray(16) { 2 })),
            name = "pairing-audit",
            handle = "pairing-audit",
            kind = Kind.CLAUDE,
            provider = "claude",
            providerName = "Claude",
            attention = Attention.WORKING,
            state = RowState.Working,
            folder = "/Users/ada/src/amux",
            phaseSinceMs = 0L,
            host = "Studio",
            hostReach = Reach.Online(RouteKind.DIRECT),
            place = "amux",
            placeAndDevice = "amux",
            familyAttention = Attention.NEEDS_YOU,
            members = 5u,
            descendants = 4u,
            backgroundJobs = 0u,
            closeHeld = false,
            filing = Filing.OPEN,
            topLevel = true,
            native = false,
        ),
    )

    // --- The dock ------------------------------------------------------------

    val pairingTasks = TasksView(
        done = 3u,
        total = 7u,
        current = "Updating the three spec tests",
        entries = listOf(
            TaskLine("Find every call site that maps a status to a string", TaskMark.DONE),
            TaskLine("Collapse the match in pairing.rs onto one arm", TaskMark.DONE),
            TaskLine("Delete the three unused error constants", TaskMark.DONE),
            TaskLine("Update the three spec tests that assert on the old strings", TaskMark.CURRENT),
            TaskLine("Run the spec suite", TaskMark.TODO),
            TaskLine("Check nothing in docs asserts on the old copy", TaskMark.TODO),
            TaskLine("Write the changelog line", TaskMark.TODO),
        ),
    )

    private fun startedCard(
        id: Int,
        name: String,
        kind: Kind,
        attention: Attention,
        host: String,
        exitCause: ExitCause? = null,
    ) = FleetCard(
        agent = AgentKey(host = ByteKey(ByteArray(16) { 1 }), agent = ByteKey(ByteArray(16) { id.toByte() })),
        name = name,
        handle = name,
        kind = kind,
        provider = FixtureProviders.of(kind).first.provider,
        providerName = FixtureProviders.of(kind).first.name,
        attention = attention,
        state = liveState(attention, exitCause),
        folder = "",
        phaseSinceMs = 0L,
        host = host,
        hostReach = Reach.Online(RouteKind.DIRECT),
        place = host,
        placeAndDevice = host,
        familyAttention = attention,
        members = 1u,
        descendants = 0u,
        backgroundJobs = 0u,
        closeHeld = false,
        filing = Filing.OPEN,
        topLevel = true,
        native = false,
        exitCause = exitCause,
    )

    /** The agents a parent started: one waiting on the person, one working. */
    val family = FamilyHeader(
        children = listOf(
            startedCard(3, "worker-2", Kind.CLAUDE, Attention.NEEDS_YOU, "Laptop"),
            startedCard(4, "worker-3", Kind.CODEX, Attention.WORKING, "Studio"),
        ),
        attention = Attention.NEEDS_YOU,
        needYou = 1u,
    )

    val docsSweep = startedCard(5, "docs-sweep", Kind.CLAUDE, Attention.EXITED, "Studio", ExitCause.Finished)

    // --- Settings -----------------------------------------------------------

    private val claudeModeNames = linkedMapOf(
        "default" to "Default",
        "acceptEdits" to "Accept edits",
        "plan" to "Plan",
        "auto" to "Auto",
        "bypassPermissions" to "Bypass permissions",
    )

    fun claudeSettings(mode: String = "plan"): SettingsView {
        val efforts = listOf("low", "medium", "high", "xhigh", "max")
        return SettingsView(
            models = listOf(
                ModelChoice("default", "Default (recommended)", "Opus 5.5 · Most capable for complex work", efforts, current = true, unlisted = false, defaultEffort = "high"),
                ModelChoice("sonnet", "Sonnet", "Sonnet 5 · Best for everyday tasks", efforts, current = false, unlisted = false, defaultEffort = "high"),
                ModelChoice("haiku", "Haiku", "Haiku 4.5 · Fastest for quick answers", emptyList(), current = false, unlisted = false, defaultEffort = null),
            ),
            efforts = efforts.map { EffortChoice(it, current = it == "high", default = it == "high", unlisted = false) },
            permissions = claudeModeNames.map { (value, name) ->
                PermissionChoice(
                    value = value,
                    displayName = name,
                    custom = false,
                    current = value == mode,
                    unlisted = false,
                    normal = value == "default",
                    neverAsks = value == "bypassPermissions",
                    settable = true,
                )
            },
            modes = emptyList(),
            changeable = Changeability(true, true, true, false),
            commands = emptyList(),
        )
    }

    // --- Asks ---------------------------------------------------------------

    fun card(
        kind: Kind,
        body: AskBody,
        choices: List<Choice>,
        state: CardState = CardState.Open,
        count: Long = 1L,
    ): AskCard = AskCard(
        kind = kind,
        key = "ask-1",
        itemKey = "x6",
        position = 1u,
        count = count.toUInt(),
        body = body,
        choices = choices,
        replyInstead = false,
        stopsTurn = true,
        defaultToNo = false,
        state = state,
    )

    private fun choice(
        outcome: ChoiceOutcome,
        primary: Boolean = false,
        takesNote: Boolean = false,
        refuses: Boolean = false,
    ) = Choice(outcome, primary = primary, takesNote = takesNote, refuses = refuses)

    val claudePermissionChoices = listOf(
        choice(ChoiceOutcome.AllowOnce, primary = true),
        choice(ChoiceOutcome.AllowAlways(listOf("cargo test"), emptyList(), "", "", Scope.Project)),
        choice(ChoiceOutcome.AllowForSession),
        choice(ChoiceOutcome.Deny, takesNote = true, refuses = true),
        choice(ChoiceOutcome.DenyAndStop, takesNote = true, refuses = true),
    )

    val codexPlanChoices = listOf(
        choice(ChoiceOutcome.ApprovePlan(mode = "", modeName = ""), primary = true),
        choice(ChoiceOutcome.SendBack, takesNote = true, refuses = true),
    )

    val claudePlanChoices = listOf(
        choice(ChoiceOutcome.ApprovePlan(mode = "auto", modeName = "Auto"), primary = true),
        choice(ChoiceOutcome.ApprovePlan(mode = "", modeName = "")),
        choice(ChoiceOutcome.SendBack, takesNote = true, refuses = true),
    )

    val allowOrDeny = listOf(
        choice(ChoiceOutcome.AllowOnce, primary = true),
        choice(ChoiceOutcome.Deny, takesNote = true, refuses = true),
    )

    val codexCommandChoices = listOf(
        choice(ChoiceOutcome.AllowOnce, primary = true),
        choice(ChoiceOutcome.AllowForSession),
        choice(ChoiceOutcome.AllowSimilar(prefix = listOf("curl", "-s"))),
        choice(ChoiceOutcome.AllowNetwork(hosts = listOf("localhost"))),
        choice(ChoiceOutcome.Deny, refuses = true),
        choice(ChoiceOutcome.DenyAndStop, refuses = true),
    )

    val codexCommandLargeTextChoices = listOf(
        choice(ChoiceOutcome.AllowOnce, primary = true),
        choice(ChoiceOutcome.AllowForSession),
        choice(ChoiceOutcome.AllowSimilar(prefix = listOf("curl", "-s"))),
        choice(ChoiceOutcome.Deny, refuses = true),
    )

    /** The command the chat and the command asks run: the spec suite. */
    val specSuite = AskBody.Command(
        command = "cargo test -p amux-ui",
        cwd = "~/src/amux",
        reason = "",
        description = "Run the spec suite",
    )

    val bareSpecSuite = AskBody.Command(command = "cargo test -p amux-ui", cwd = "", reason = "", description = "")

    val curlHealth = AskBody.Command(
        command = "curl -s localhost:8080/health",
        cwd = "~/src/amux",
        reason = "Check the dev server",
        description = "",
    )

    val plan = AskBody.Plan(body = PLAN_BODY, title = PLAN_TITLE)

    /** An edit's patch as the shared view hands it: one hunk, where it starts, then its lines. */
    val diff: List<FilePatch> = listOf(
        FilePatch(
            hunks = listOf(
                PatchHunk(
                    start = HunkStart(old = 12u, new = 12u),
                    lines = listOf(
                        PatchLine(kind = LineKind.CONTEXT, text = "  match status {", number = 12u),
                        PatchLine(kind = LineKind.REMOVED, text = "      Code::NotFound => \"no such host\",", number = 13u),
                        PatchLine(kind = LineKind.REMOVED, text = "      Code::InvalidPin => \"wrong PIN\",", number = 14u),
                        PatchLine(kind = LineKind.ADDED, text = "      _ => \"could not pair, check the code\",", number = 13u),
                        PatchLine(kind = LineKind.CONTEXT, text = "  }", number = 14u),
                    ),
                ),
            ),
        ),
    )

    /** A new file's whole body, every line added. */
    val created: List<FilePatch> = listOf(
        FilePatch(
            hunks = listOf(
                PatchHunk(
                    start = HunkStart(old = 0u, new = 1u),
                    lines = listOf(
                        PatchLine(kind = LineKind.ADDED, text = "//! Every reason a pairing is refused.", number = 1u),
                        PatchLine(kind = LineKind.ADDED, text = "pub use super::Code;", number = 2u),
                    ),
                ),
            ),
        ),
    )

    /** A schema with a defaulted repository, a choice of labels and a defaulted toggle. */
    val formFields = listOf(
        FormField(
            name = "repository",
            title = "Repository",
            description = "",
            required = true,
            kind = FormFieldKind.Text(maxLength = null, minLength = null),
            initial = FormValue.Text("jlw/amux"),
        ),
        FormField(
            name = "labels",
            title = "Labels",
            description = "",
            required = false,
            kind = FormFieldKind.Choice(listOf("bug", "ios", "docs")),
            initial = FormValue.Choice(0u),
        ),
        FormField(
            name = "assign",
            title = "Assign to me",
            description = "",
            required = false,
            kind = FormFieldKind.Toggle,
            initial = FormValue.Toggle(true),
        ),
    )

    val redactionQuestion = QuestionView(
        header = "Owner",
        question = "Which crate should own the redaction table?",
        multiSelect = false,
        options = listOf(
            OptionView("amux-core", "Every client already depends on it", "", recommended = true),
            OptionView("amux-ui", "Closest to where the copy is used", "", recommended = false),
            OptionView("A new crate", "", "", recommended = false),
        ),
        allowOther = true,
        secret = false,
    )

    /** Codex names files as code, between backticks. */
    val codeQuestion = QuestionView(
        header = "Exact target",
        question = "`q1/README.md` is absent; `../plan1/README.md` has two lines (`UPDATED`, `done`). Which should be used?",
        multiSelect = false,
        options = listOf(
            OptionView("Create `README.md`", "Create the missing file with exactly one line: `UPDATED`.", "", recommended = true),
            OptionView("Edit the other", "Change `../plan1/README.md` instead.", "", recommended = false),
        ),
        allowOther = true,
        secret = false,
    )

    val platformQuestion = QuestionView(
        header = "Platforms",
        question = "Which platforms should the release build?",
        multiSelect = true,
        options = listOf(
            OptionView("macOS", "", "", recommended = false),
            OptionView("Linux", "x86_64 and arm64", "", recommended = false),
            OptionView("Windows", "", "", recommended = false),
        ),
        allowOther = true,
        secret = false,
    )

    val previewQuestion = QuestionView(
        header = "Layout",
        question = "Which layout for the host list?",
        multiSelect = false,
        options = listOf(
            OptionView(
                "Cards",
                "One card per host",
                "┌──────────────────────┐\n" +
                    "│ Studio        ● live │\n" +
                    "│ ~/src/amux  3 agents │\n" +
                    "├──────────────────────┤\n" +
                    "│ Laptop       ○ away  │\n" +
                    "└──────────────────────┘",
                recommended = false,
            ),
            OptionView("Grouped list", "", "Studio · live\nLaptop · away", recommended = false),
        ),
        allowOther = false,
        secret = false,
    )

    val secretQuestion = QuestionView(
        header = "Token",
        question = "Paste the deploy token",
        multiSelect = false,
        options = emptyList(),
        allowOther = true,
        secret = true,
    )

    val threeQuestions = listOf(
        platformQuestion,
        QuestionView(
            header = "Rollout",
            question = "How should the migration roll out?",
            multiSelect = false,
            options = listOf(
                OptionView("Behind a flag", "Off by default for one release", "", recommended = false),
                OptionView("All at once", "", "", recommended = false),
            ),
            allowOther = true,
            secret = false,
        ),
        QuestionView(
            header = "Logging",
            question = "What should be logged?",
            multiSelect = false,
            options = listOf(
                OptionView("Everything", "", "", recommended = false),
                OptionView("Nothing", "", "", recommended = false),
            ),
            allowOther = true,
            secret = false,
        ),
    )

    val closedAsk = CardState.Rejected(Refusal(reason = RefusalReason.CLOSED_ASK, detail = null))

    // --- Machines -----------------------------------------------------------

    /** A machine as the hosts tab knows it; a candidate is one nobody paired. */
    fun machine(
        index: Int,
        name: String,
        platform: Platform?,
        reach: Reach,
        trusted: Boolean = true,
        candidate: Boolean = false,
        addrs: List<String> = emptyList(),
        relayOnly: Boolean = false,
        pairingOpen: Boolean = false,
        version: String? = "0.8.0",
        providers: List<HostProvider> = listOf(
            FixtureProviders.claude(true),
            FixtureProviders.codex(false),
        ),
    ): HostView = HostView(
        hostId = ByteKey(ByteArray(16) { index.toByte() }),
        link = 0uL,
        name = name,
        local = false,
        trusted = trusted,
        candidate = candidate,
        reach = reach,
        group = standInGroup(reach, candidate, nearby = addrs.isNotEmpty()),
        addrs = addrs,
        relayOnly = relayOnly,
        pairingOpen = pairingOpen,
        current = false,
        providers = providers,
        platform = platform,
        version = version,
    )

    val nearbyLaptop = machine(
        5, "laptop", Platform.MACOS, Reach.Online(RouteKind.DIRECT),
        trusted = false, candidate = true, addrs = listOf("192.168.1.24:4433"), version = null, providers = emptyList(),
    )

    /** The laptop with its pairing window open, which raises the keypad. */
    val openLaptop = nearbyLaptop.copy(pairingOpen = true)

    /** A laptop only the relay reaches. */
    val relayLaptop = machine(
        5, "laptop", Platform.MACOS, Reach.Online(RouteKind.RELAY),
        trusted = false, candidate = true, relayOnly = true, version = null, providers = emptyList(),
    )

    /** A machine on the account nobody paired, which only the relay reaches. */
    val accountServer = machine(
        7, "nova-test", Platform.LINUX, Reach.Online(RouteKind.UNSPECIFIED),
        trusted = false, candidate = true, relayOnly = true, version = null, providers = emptyList(),
    )

    val deskHost = machine(
        1, "desk", Platform.MACOS, Reach.Online(RouteKind.DIRECT),
        addrs = listOf("192.168.1.20:4433", "[fe80::1c2b:9aff:fe31:7d10]:4433"),
    )

    /** A machine that unpaired this phone. */
    val oldLaptop = machine(6, "old-laptop", Platform.MACOS, Reach.Offline(Offline.REVOKED))

    /** Every group a machine can be in, and one found nearby and not paired. */
    val machines: List<HostView> = listOf(
        deskHost,
        machine(2, "build-box", Platform.LINUX, Reach.Online(RouteKind.RELAY)),
        machine(3, "mini", Platform.MACOS, Reach.Away),
        machine(4, "garage-pi", Platform.LINUX, Reach.Offline(Offline.PLAIN)),
        oldLaptop,
        nearbyLaptop,
    )

    val pendingLaptop = PendingPair(
        token = ByteKey.of(1, 2, 3),
        hostId = nearbyLaptop.hostId,
        name = "laptop",
        fingerprint = fingerprint(5),
        expiresAtMs = NOW_MS + (4 * 60 + 12) * 1_000L,
        via = RouteKind.DIRECT,
    )

    /** A key's fingerprint as the runtime writes one: 64 hex characters. */
    fun fingerprint(seed: Int): String =
        (0 until 32).joinToString("") { "%02x".format((seed * 37 + it * 11) and 0xff) }

    // --- New agent ----------------------------------------------------------

    val newAgentHosts: List<HostView> = listOf(
        HostView(
            hostId = ByteKey(ByteArray(16) { 7 }),
            link = 0uL,
            name = "desk",
            local = false,
            trusted = true,
            candidate = false,
            reach = Reach.Online(RouteKind.DIRECT),
            group = HostGroup.DIRECT,
            addrs = emptyList(),
            relayOnly = false,
            pairingOpen = false,
            current = true,
            providers = listOf(
                FixtureProviders.claude(true),
                FixtureProviders.codex(true),
                FixtureProviders.antigravity(true),
                FixtureProviders.opencode(true),
            ),
            platform = Platform.MACOS,
        ),
        HostView(
            hostId = ByteKey(ByteArray(16) { 8 }),
            link = 0uL,
            name = "laptop",
            local = false,
            trusted = true,
            candidate = false,
            reach = Reach.Away,
            group = HostGroup.AWAY,
            addrs = emptyList(),
            relayOnly = false,
            pairingOpen = false,
            current = false,
            providers = emptyList(),
            platform = Platform.MACOS,
        ),
    )

    val recentDirectories = listOf(
        Directory(path = "~/src/amux", name = "amux"),
        Directory(path = "~/src/amuxcloud", name = "amuxcloud"),
        Directory(path = "~/src/promo", name = "promo"),
    )

    val repositoryDirectories = listOf(
        Directory(path = "~/src/amux", name = "amux"),
        Directory(path = "~/src/dotfiles", name = "dotfiles"),
        Directory(path = "~/src/skills", name = "skills"),
    )

    /** Claude's catalogue on the desk, as New Agent offers it. */
    val claudeCatalogue = SettingsView(
        models = listOf(
            ModelChoice("default", "Default (recommended)", "Opus 5.5 · Most capable for complex work", listOf("low", "medium", "high"), current = true, unlisted = false, defaultEffort = "high"),
            ModelChoice("sonnet", "Sonnet", "Sonnet 5 · Best for everyday tasks", listOf("low", "medium", "high"), current = false, unlisted = false, defaultEffort = "high"),
        ),
        efforts = listOf("low", "medium", "high").map { EffortChoice(it, current = it == "high", default = it == "high", unlisted = false) },
        permissions = listOf(
            PermissionChoice("default", "Default", custom = false, current = true, unlisted = false, normal = true, neverAsks = false, settable = true),
            PermissionChoice("acceptEdits", "Accept edits", custom = false, current = false, unlisted = false, normal = false, neverAsks = false, settable = true),
            PermissionChoice("plan", "Plan", custom = false, current = false, unlisted = false, normal = false, neverAsks = false, settable = true),
            PermissionChoice("bypassPermissions", "Bypass permissions", custom = false, current = false, unlisted = false, normal = false, neverAsks = true, settable = true),
        ),
        modes = emptyList(),
        changeable = Changeability(true, true, true, false),
        commands = emptyList(),
    )
}

/**
 * An invented review of one agent's change to how its store opens: the pages
 * the shared runtime would hand over for it, as the iOS catalogue's review
 * examples draw them.
 */
object ReviewStory {
    const val SNAPSHOT: String = "5a1c0e7d9b3f42a8c6e1d0f9b7a5c3e1d2f4a6b8"
    const val BASE: String = "b0e2d4f6a8c1e3a5c7e9b1d3f5a7c9e1b3d5f7a9"
    const val LAST_ROUND: String = "3c5e7a9b1d3f5a7c9e1b3d5f7a9c1e3a5c7e9b1d"
    const val OPEN: String = "crates/store/src/open.rs"
    const val LIB: String = "crates/store/src/lib.rs"
    const val LOCK: String = "Cargo.lock"

    val anchor: ReviewAnchor = ReviewAnchor(commit = SNAPSHOT, path = OPEN, start = 41u, end = 42u)

    val sent: SentReviewRef = SentReviewRef(reviewId = ByteKey.of(1), round = 1u, inputId = ByteKey.of(0x0a))

    /** What the agent read of the first round. */
    val sentText: String = """
        crates/store/src/open.rs, line 41, in impl Store › pub fn open:
        +        let conn = Connection::open(path)?;
        Return the store’s own error, not rusqlite’s.

        crates/store/src/open.rs, line 42, in impl Store › pub fn open:
        +        conn.busy_timeout(BUSY)?;
        Name it for what it waits on.
    """.trimIndent()

    /** The removed line 41 to the added line 42 of the store's open, by row. */
    fun twoLines(page: ReviewPage): Pair<Int, Int> =
        index("l/$OPEN/41/0", page) to index("l/$OPEN/0/42", page)

    fun index(key: String, page: ReviewPage): Int = page.rows.indexOfFirst { it.key == key }.coerceAtLeast(0)

    fun firstComment(page: ReviewPage): ReviewCommentRow? =
        page.rows.firstNotNullOfOrNull { (it.of as? ReviewRowOf.Comment)?.v1 }

    // --- Pages ---------------------------------------------------------------

    /**
     * All changes on a first look: three files, the lock file folded, and two
     * drafts, one on the lines it is about and one on a whole file.
     */
    fun page(banners: List<ReviewBanner> = emptyList(), folded: Boolean = false): ReviewPage {
        val rows = mutableListOf<ReviewRow>()
        rows += head(OPEN, added = 2, removed = 1, comments = 1, folded = folded)
        if (!folded) {
            rows += openBody(
                drafts = listOf(
                    comment(
                        ByteKey.of(0x01), OPEN, "Why five seconds? The phone’s store waits two.",
                        ReviewCommentState.Draft, ReviewCommentAt.Lines(start = 42u, end = 42u),
                    ),
                ),
            )
        }
        rows += head(LIB, added = 3, removed = 0, comments = 1, folded = folded)
        if (!folded) {
            rows += comment(
                ByteKey.of(0x02), LIB, "Keep the flags beside the open that uses them.",
                ReviewCommentState.Draft, ReviewCommentAt.File,
            )
            rows += libBody()
        }
        rows += head(LOCK, added = 4, removed = 1, flags = listOf(ReviewFileFlag.LOCKFILE), folded = true)
        return ReviewPage(
            banners = banners, rows = rows, toFetch = emptyList(), opening = false, empty = null,
            header = header(view = ReviewView.ALL, files = 3, added = 9, removed = 2, drafts = 2, sent = 0, rounds = 0),
        )
    }

    /**
     * The next look, since the last round: one file changed since, an earlier
     * comment sent and outdated, another whose code nearby changed, and a
     * draft on a new line.
     */
    fun sinceLast(): ReviewPage {
        val sentInFirst = ReviewCommentState.Sent(round = 1u)
        val rows = listOf(
            head(OPEN, added = 1, removed = 1, comments = 3, changedSinceLast = true),
            comment(
                ByteKey.of(0x0a), OPEN, "Return the store’s own error, not rusqlite’s.", sentInFirst,
                ReviewCommentAt.Outdated,
                snippet = listOf(line(OPEN, LineKind.REMOVED, old = 41, text = "        let conn = Connection::open(path)?;")),
                folded = true,
            ),
            gap(OPEN, hidden = 39, up = ask(OPEN, 1, 39, "impl Store"), down = null),
            hunk(OPEN, old = 40, new = 40, listOf("impl Store", "pub fn open")),
            code(OPEN, LineKind.CONTEXT, old = 40, new = 40, text = "    pub fn open(path: &Path) -> Result<Store, StoreError> {"),
            code(OPEN, LineKind.CONTEXT, old = 41, new = 41, text = "        let conn = Connection::open_with_flags(path, FLAGS)?;"),
            code(OPEN, LineKind.REMOVED, old = 42, text = "        conn.busy_timeout(BUSY)?;", changed = listOf("BUSY")),
            code(
                OPEN, LineKind.ADDED, new = 42, text = "        conn.busy_timeout(BUSY_WAIT)?;",
                changed = listOf("BUSY_WAIT"), commented = true,
            ),
            comment(
                ByteKey.of(0x0b), OPEN, "Name it for what it waits on.", sentInFirst,
                ReviewCommentAt.Lines(start = 42u, end = 42u), changedNear = true,
            ),
            comment(
                ByteKey.of(0x03), OPEN, "Thanks. Two seconds matches the phone.", ReviewCommentState.Draft,
                ReviewCommentAt.Lines(start = 42u, end = 42u),
            ),
            code(OPEN, LineKind.CONTEXT, old = 43, new = 43, text = "        migrate(&conn)?;"),
            gap(OPEN, hidden = null, up = null, down = ask(OPEN, 44, 63, null)),
        )
        return ReviewPage(
            banners = emptyList(), rows = rows, toFetch = emptyList(), opening = false, empty = null,
            header = header(view = ReviewView.SINCE_LAST, files = 1, added = 1, removed = 1, drafts = 1, sent = 2, rounds = 1),
        )
    }

    /** Nothing left to review. */
    fun empty(): ReviewPage = ReviewPage(
        banners = emptyList(), rows = emptyList(), toFetch = emptyList(), opening = false, empty = ReviewEmpty.NOTHING,
        header = header(view = ReviewView.ALL, files = 0, added = 0, removed = 0, drafts = 0, sent = 0, rounds = 0),
    )

    /** Nothing changed since the last round, which still lists the comment sent in it. */
    fun nothingSince(): ReviewPage = ReviewPage(
        banners = emptyList(),
        rows = listOf(
            head(OPEN, added = 0, removed = 0, comments = 1),
            comment(
                ByteKey.of(0x0b), OPEN, "Name it for what it waits on.", ReviewCommentState.Sent(round = 1u),
                ReviewCommentAt.Lines(start = 42u, end = 42u),
                snippet = listOf(line(OPEN, LineKind.ADDED, new = 42, text = "        conn.busy_timeout(BUSY)?;")),
            ),
        ),
        toFetch = emptyList(), opening = false, empty = ReviewEmpty.NOTHING_SINCE,
        header = header(view = ReviewView.SINCE_LAST, files = 0, added = 0, removed = 0, drafts = 0, sent = 1, rounds = 1),
    )

    /** An agent whose computer runs no reviews. */
    fun notOffered(): ReviewPage = ReviewPage(
        banners = listOf(ReviewBanner.NotOffered), rows = emptyList(), toFetch = emptyList(),
        opening = false, empty = null, header = null,
    )

    /**
     * The first round as its chip opens it: its whole diff, from main to the
     * round's snapshot, with the two comments it sent on their lines.
     */
    fun round(): ReviewPage {
        val scope = listOf("impl Store", "pub fn open")
        val sentInFirst = ReviewCommentState.Sent(round = 1u)
        val rows = listOf(
            head(OPEN, added = 2, removed = 0, comments = 2),
            hunk(OPEN, old = 40, new = 40, scope),
            code(OPEN, LineKind.CONTEXT, old = 40, new = 40, text = "    pub fn open(path: &Path) -> Result<Store, StoreError> {"),
            code(OPEN, LineKind.ADDED, new = 41, text = "        let conn = Connection::open(path)?;", commented = true),
            comment(
                ByteKey.of(0x0a), OPEN, "Return the store’s own error, not rusqlite’s.", sentInFirst,
                ReviewCommentAt.Lines(start = 41u, end = 41u), scope = scope,
            ),
            code(OPEN, LineKind.ADDED, new = 42, text = "        conn.busy_timeout(BUSY)?;", commented = true),
            comment(
                ByteKey.of(0x0b), OPEN, "Name it for what it waits on.", sentInFirst,
                ReviewCommentAt.Lines(start = 42u, end = 42u), scope = scope,
            ),
            code(OPEN, LineKind.CONTEXT, old = 41, new = 43, text = "        migrate(&conn)?;"),
            code(OPEN, LineKind.CONTEXT, old = 42, new = 44, text = "        Ok(Store { conn })"),
            code(OPEN, LineKind.CONTEXT, old = 43, new = 45, text = "    }"),
            head(LIB, added = 3, removed = 0),
        ) + libBody()
        return ReviewPage(
            banners = emptyList(), rows = rows, toFetch = emptyList(), opening = false, empty = null,
            header = ReviewHeader(
                baseBranch = "main", baseCommit = BASE, snapshot = LAST_ROUND, view = ReviewView.ALL,
                comparedWith = BASE, comparedBase = "", views = listOf(ReviewViewTab(view = ReviewView.ALL, files = 2u)),
                rounds = 0u, files = 2u, added = 5u, removed = 0u, drafts = 0u, sent = 2u,
                discardDrafts = false, startOver = true,
            ),
        )
    }

    // --- Pieces --------------------------------------------------------------

    private fun header(
        view: ReviewView,
        files: Int,
        added: Int,
        removed: Int,
        drafts: Int,
        sent: Int,
        rounds: Int,
    ): ReviewHeader {
        val views = mutableListOf(ReviewViewTab(view = ReviewView.ALL, files = 3u))
        if (rounds > 0) views += ReviewViewTab(view = ReviewView.SINCE_LAST, files = 1u)
        return ReviewHeader(
            baseBranch = "main", baseCommit = BASE, snapshot = SNAPSHOT, view = view,
            comparedWith = if (view == ReviewView.ALL) BASE else LAST_ROUND,
            comparedBase = if (view == ReviewView.ALL) "" else BASE,
            views = views, rounds = rounds.toUInt(), files = files.toUInt(), added = added.toUInt(), removed = removed.toUInt(),
            drafts = drafts.toUInt(), sent = sent.toUInt(), discardDrafts = drafts > 0, startOver = true,
        )
    }

    /** The change to how the store opens: a gap above, the hunk in `impl Store › pub fn open`, and the rest below. */
    private fun openBody(drafts: List<ReviewRow>): List<ReviewRow> = listOf(
        gap(OPEN, hidden = 39, up = ask(OPEN, 1, 39, "impl Store"), down = null),
        hunk(OPEN, old = 40, new = 40, listOf("impl Store", "pub fn open")),
        code(OPEN, LineKind.CONTEXT, old = 40, new = 40, text = "    pub fn open(path: &Path) -> Result<Store, StoreError> {"),
        code(OPEN, LineKind.REMOVED, old = 41, text = "        let conn = Connection::open(path)?;", changed = listOf("open")),
        code(
            OPEN, LineKind.ADDED, new = 41, text = "        let conn = Connection::open_with_flags(path, FLAGS)?;",
            changed = listOf("open_with_flags", "FLAGS"),
        ),
        code(OPEN, LineKind.ADDED, new = 42, text = "        conn.busy_timeout(BUSY)?;", commented = true),
    ) + drafts + listOf(
        code(OPEN, LineKind.CONTEXT, old = 42, new = 43, text = "        migrate(&conn)?;"),
        code(OPEN, LineKind.CONTEXT, old = 43, new = 44, text = "        Ok(Store { conn })"),
        code(OPEN, LineKind.CONTEXT, old = 44, new = 45, text = "    }"),
        gap(OPEN, hidden = null, up = null, down = ask(OPEN, 46, 65, null)),
    )

    private fun libBody(): List<ReviewRow> = listOf(
        gap(LIB, hidden = 11, up = ask(LIB, 1, 11, null), down = null),
        hunk(LIB, old = 12, new = 12, emptyList()),
        code(LIB, LineKind.CONTEXT, old = 12, new = 12, text = "use rusqlite::{Connection, OpenFlags};"),
        code(LIB, LineKind.ADDED, new = 13, text = "const FLAGS: OpenFlags = OpenFlags::SQLITE_OPEN_READ_WRITE;"),
        code(LIB, LineKind.ADDED, new = 14, text = "/// How long a write waits on another before giving up."),
        code(LIB, LineKind.ADDED, new = 15, text = "const BUSY: Duration = Duration::from_secs(5);"),
    )

    private fun head(
        path: String,
        added: Int,
        removed: Int,
        comments: Int = 0,
        flags: List<ReviewFileFlag> = emptyList(),
        folded: Boolean = false,
        changedSinceLast: Boolean = false,
    ): ReviewRow = ReviewRow(
        key = "f/$path",
        of = ReviewRowOf.File(
            ReviewFileHead(
                path = path, status = FileStatus.MODIFIED, added = added.toUInt(), removed = removed.toUInt(), binary = false,
                language = "rust", flags = flags, folded = folded || flags.isNotEmpty(),
                changedSinceLast = changedSinceLast, inChange = true, comments = comments.toUInt(),
                outline = emptyList(), oldPath = null,
            ),
        ),
    )

    private fun hunk(path: String, old: Int, new: Int, scope: List<String>): ReviewRow = ReviewRow(
        key = "h/$path/$old/$new",
        of = ReviewRowOf.Hunk(ReviewHunkHead(path = path, oldCommit = BASE, oldStart = old.toUInt(), newStart = new.toUInt(), scope = scope)),
    )

    private fun gap(path: String, hidden: Int?, up: ReviewContextAsk?, down: ReviewContextAsk?): ReviewRow = ReviewRow(
        key = "g/$path/${up?.start ?: down?.start ?: 0u}",
        of = ReviewRowOf.Gap(ReviewGap(path = path, loading = false, down = down, hidden = hidden?.toUInt(), up = up)),
    )

    private fun ask(path: String, start: Int, end: Int, definition: String?): ReviewContextAsk =
        ReviewContextAsk(path = path, commit = SNAPSHOT, start = start.toUInt(), end = end.toUInt(), definition = definition)

    private fun comment(
        id: ByteKey,
        path: String,
        text: String,
        state: ReviewCommentState,
        at: ReviewCommentAt,
        changedNear: Boolean = false,
        snippet: List<ReviewCodeLine> = emptyList(),
        scope: List<String> = emptyList(),
        folded: Boolean = false,
    ): ReviewRow = ReviewRow(
        key = "c/$id",
        of = ReviewRowOf.Comment(
            ReviewCommentRow(
                id = id, path = path, text = text, state = state, at = at, changedNear = changedNear,
                scope = scope, snippet = snippet, folded = folded,
            ),
        ),
    )

    private fun code(
        path: String,
        kind: LineKind,
        old: Int? = null,
        new: Int? = null,
        text: String,
        changed: List<String> = emptyList(),
        commented: Boolean = false,
    ): ReviewRow = ReviewRow(
        key = "l/$path/${old ?: 0}/${new ?: 0}",
        of = ReviewRowOf.Line(line(path, kind, old, new, text, changed, commented)),
    )

    private fun line(
        path: String,
        kind: LineKind,
        old: Int? = null,
        new: Int? = null,
        text: String,
        changed: List<String> = emptyList(),
        commented: Boolean = false,
    ): ReviewCodeLine = ReviewCodeLine(
        path = path, kind = kind, text = text, runs = runs(text, changed), commented = commented,
        extra = false, newLine = new?.toUInt(), oldLine = old?.toUInt(),
    )

    /** A line as the host would colour it: Rust's keywords, types, numbers and comments, and the words named changed. */
    private fun runs(text: String, changed: List<String>): List<ReviewRun> {
        if (text.trimStart().startsWith("//")) return listOf(ReviewRun(text = text, kind = TokenKind.COMMENT, changed = false))
        val keywords = setOf("pub", "fn", "let", "impl", "const", "use", "mut", "return")
        val out = mutableListOf<ReviewRun>()
        val word = StringBuilder()
        fun flush() {
            if (word.isEmpty()) return
            val w = word.toString()
            val kind = when {
                w in keywords -> TokenKind.KEYWORD
                w[0].isUpperCase() && w != w.uppercase() -> TokenKind.TYPE
                w[0].isDigit() -> TokenKind.NUMBER
                else -> TokenKind.PLAIN
            }
            out += ReviewRun(text = w, kind = kind, changed = w in changed)
            word.clear()
        }
        for (character in text) {
            if (character.isLetterOrDigit() || character == '_') {
                word.append(character)
            } else {
                flush()
                out += ReviewRun(text = character.toString(), kind = TokenKind.PLAIN, changed = false)
            }
        }
        flush()
        return out
    }
}

/** The state the runtime gives an agent on a reachable host. */
private fun liveState(attention: Attention, exit: ExitCause? = null, filing: Filing = Filing.OPEN): RowState =
    when (attention) {
        Attention.NEEDS_YOU -> RowState.NeedsYou
        Attention.WORKING -> RowState.Working
        Attention.STARTING -> RowState.Starting
        Attention.IDLE -> RowState.Idle
        Attention.EXITED -> when {
            exit is ExitCause.Failed -> RowState.Exited(exit)
            filing == Filing.CLOSED -> RowState.Settled
            else -> RowState.Exited(exit ?: ExitCause.Ended)
        }
    }

/**
 * The group the runtime gives a host read this way, for fixtures that need
 * one: the runtime decides it, and its own tests pin how.
 */
fun standInGroup(
    reach: Reach,
    candidate: Boolean = false,
    nearby: Boolean = false,
): HostGroup = when {
    candidate -> if (nearby) HostGroup.LOCAL else HostGroup.RELAYED
    else -> when (reach) {
        is Reach.Online -> when (reach.v1) {
            RouteKind.LOCAL -> HostGroup.LOCAL
            RouteKind.DIRECT -> HostGroup.DIRECT
            RouteKind.RELAY -> HostGroup.RELAYED
            RouteKind.SSH -> HostGroup.SSH
            RouteKind.UNSPECIFIED -> HostGroup.ONLINE
        }
        Reach.Away -> HostGroup.AWAY
        is Reach.Offline -> HostGroup.OFFLINE
    }
}
