package sh.amux.testsupport

import sh.amux.appvalues.BranchView
import sh.amux.appvalues.ChatFrame
import sh.amux.uistate.Activity
import sh.amux.uistate.AgentKey
import sh.amux.uistate.Composer
import sh.amux.uistate.Connection
import sh.amux.uistate.JobStop
import sh.amux.uistate.PhaseView
import sh.amux.appcore.AskDraft
import sh.amux.appcore.AskEvent
import sh.amux.appcore.AskSpec
import sh.amux.appcore.AskTransition
import sh.amux.appcore.CallPhase
import sh.amux.appcore.SessionComposer
import sh.amux.appcore.ControlsSummary
import sh.amux.appcore.Decision
import sh.amux.appcore.ExploreVerb
import sh.amux.uiformat.FileLink
import sh.amux.appcore.FormField
import sh.amux.appcore.FormProblem
import sh.amux.appcore.FormValue
import sh.amux.appcore.JobRow
import sh.amux.appcore.LimitReached
import sh.amux.appcore.Overview
import sh.amux.appcore.PermissionChoice
import sh.amux.appcore.Placement
import sh.amux.appcore.QueuedRow
import sh.amux.appcore.RefusedPrompt
import sh.amux.appcore.ReviewChip
import sh.amux.appcore.Row
import sh.amux.appcore.RowKind
import sh.amux.appcore.Run
import sh.amux.appcore.RunCounts
import sh.amux.appcore.SentPrompt
import sh.amux.appcore.ServerView
import sh.amux.appcore.SignInView
import sh.amux.appcore.Splice
import sh.amux.appcore.SubagentGroup
import sh.amux.appcore.TasksView
import sh.amux.appcore.TurnClosing
import sh.amux.appcore.TurnEnding
import sh.amux.appcore.TurnLine
import sh.amux.wire.BackgroundKind
import sh.amux.wire.ByteKey
import sh.amux.wire.ChangeTotals
import sh.amux.wire.Kind
import sh.amux.words.AskReducer

/** Shared Rust-backed [AskReducer] for storybook stories and Robolectric feature tests. */
object TestAskReducer : AskReducer {
    override fun init(spec: AskSpec, kept: AskDraft?, fallback: AskTransition?): AskTransition =
        sh.amux.bridge.askInit(spec = spec, kept = kept, preselectRecommended = false)

    override fun reduce(
        spec: AskSpec,
        draft: AskDraft,
        event: AskEvent,
        fallback: AskTransition?,
    ): AskTransition = sh.amux.bridge.askReduce(spec = spec, draft = draft, event = event)

    fun formProblems(fields: List<FormField>, values: List<FormValue>): List<FormProblem>? =
        runCatching { sh.amux.bridge.formProblems(fields = fields, values = values) }.getOrNull()
}

/**
 * Pure fixture builders for storybook chat screens until core-generated
 * stories replace hand-written fixtures in Checkpoint 7.
 */
object ScriptedChat {
    private val RowKind.passesThroughRuns: Boolean
        get() = this is RowKind.Prompt || this is RowKind.Prose || this is RowKind.Notice

    data class Surroundings(
        val overview: Overview,
        val controls: ControlsSummary,
        val signIn: SignInView? = null,
        val totals: ChangeTotals? = null,
    ) {
        internal fun appliedTo(frame: ChatFrame): ChatFrame = frame.copy(
            controls = controls,
            signIn = signIn,
            changes = totals,
        )
    }

    val agent: AgentKey = AgentKey(
        host = ByteKey(ByteArray(16) { 1 }),
        agent = ByteKey(ByteArray(16) { 2 }),
    )

    fun frame(
        name: String = "refactor-auth",
        kind: Kind = Kind.CLAUDE,
        phase: PhaseView = PhaseView.Idle,
        mode: Composer = Composer.Send,
        activity: Activity? = null,
        caughtUp: Boolean = true,
        hasOlder: Boolean = false,
        queue: List<QueuedRow> = emptyList(),
        underway: List<SentPrompt> = emptyList(),
        refused: List<RefusedPrompt> = emptyList(),
        ended: String? = null,
        reviewChip: ReviewChip? = null,
        git: BranchView? = null,
    ): ChatFrame = ChatFrame(
        agent = agent,
        name = name,
        provider = FixtureProviders.of(kind).first,
        capabilities = FixtureProviders.of(kind).second,
        phase = phase,
        composer = SessionComposer(
            mode = mode,
            activity = activity,
        ),
        controls = ControlsSummary(
            effort = null,
            mode = null,
            model = null,
            permission = null,
        ),
        connection = Connection.LIVE,
        caughtUp = caughtUp,
        hasOlder = hasOlder,
        arrivalsHeld = false,
        queue = queue,
        underway = underway,
        refused = refused,
        askInput = null,
        git = git,
        ended = ended,
        changes = null,
        reviewChip = reviewChip,
        signIn = null,
    )

    fun strip(
        tasks: TasksView? = null,
        model: String? = null,
        effort: String? = null,
        mode: String? = null,
        limit: LimitReached? = null,
        failedServers: List<ServerView> = emptyList(),
        signIn: SignInView? = null,
        background: Int? = null,
        totals: ChangeTotals? = null,
    ): Surroundings {
        val jobs = List(background ?: 0) { index ->
            JobRow(
                command = "job ${index + 1}",
                startedAtMs = 0L,
                kind = BackgroundKind.SHELL,
                stop = JobStop.Unavailable,
                step = null,
            )
        }
        return Surroundings(
            overview = Overview(
                jobs = jobs,
                failedServers = failedServers,
                tasks = tasks,
                limitReached = limit,
            ),
            controls = ControlsSummary(
                effort = effort,
                mode = null,
                model = model,
                permission = mode?.let(::unusualPermission),
            ),
            signIn = signIn,
            totals = totals,
        )
    }

    private fun unusualPermission(value: String): PermissionChoice? {
        val names = mapOf(
            "acceptEdits" to "Accept edits",
            "plan" to "Plan",
            "auto" to "Auto",
            "bypassPermissions" to "Bypass permissions",
            "read-only" to "Read only",
            "full-access" to "Full access",
        )
        val displayName = names[value] ?: return null
        return PermissionChoice(
            value = value,
            displayName = displayName,
            custom = false,
            current = true,
            unlisted = false,
            normal = false,
            neverAsks = value == "bypassPermissions" || value == "full-access",
            settable = true,
        )
    }

    fun row(
        id: String,
        order: Long,
        kind: RowKind,
        attention: Boolean = false,
        decision: Decision? = null,
        run: Run? = null,
        opens: ByteKey? = null,
        group: SubagentGroup? = null,
    ): Row = Row(
        id = id,
        order = order.toULong(),
        atMs = atMsOf(order),
        kind = kind,
        placement = Placement.Own,
        attention = attention,
        decision = decision,
        group = group,
        opens = opens,
        reads = (kind as? RowKind.Explore)?.takeIf { it.verb == ExploreVerb.READ }?.let { FileLink(path = it.subject) },
        run = run,
    )

    private fun atMsOf(order: Long): Long = 1_790_000_000_000L + order * 1_000L

    fun splices(before: List<String>, after: List<String>): List<Splice> {
        val inAfter = after.toSet()
        val inBefore = before.toSet()
        val out = mutableListOf<Splice>()
        var anchor: String? = null
        var i = 0
        var j = 0
        while (i < before.size || j < after.size) {
            val removed = mutableListOf<String>()
            while (i < before.size && before[i] !in inAfter) removed += before[i++]
            val inserted = mutableListOf<String>()
            while (j < after.size && after[j] !in inBefore) inserted += after[j++]
            if (removed.isNotEmpty() || inserted.isNotEmpty()) {
                out += Splice(removed = removed, inserted = inserted, after = anchor)
            }
            if (i < before.size && j < after.size) {
                check(before[i] == after[j]) { "rows traded places: ${before[i]} and ${after[j]}" }
                anchor = after[j]
                i += 1
                j += 1
            } else {
                check(i == before.size && j == after.size) { "rows traded places" }
            }
        }
        return out
    }

    fun group(rows: List<Row>): List<Row> {
        val calls = rows.filter { it.opens != null }
        val first = calls.firstOrNull() ?: return rows
        val agents = mutableListOf<ByteKey>()
        for (call in calls) {
            val target = call.opens!!
            if (target !in agents) agents.add(target)
        }
        val group = SubagentGroup(first = first.id, agents = agents, open = false)
        return rows.map { row ->
            if (row.opens != null) row.copy(group = group) else row
        }
    }

    fun run(
        rows: List<Row>,
        live: Boolean = false,
        openBelow: Boolean = false,
        failed: Set<String> = emptySet(),
    ): List<Row> {
        val steps = rows.filter { !it.kind.passesThroughRuns }
        val last = steps.lastOrNull() ?: return rows
        val total = steps.size
        val hidden = if (steps.size > 1) counted(steps.dropLast(1)) else null
        return rows.map { row ->
            val index = steps.indexOfFirst { it.id == row.id }.takeIf { it >= 0 }
            val after = index?.let { total - 1 - it }
            val kept = !live && row.id in failed
            val placement: Placement = when {
                row.id != last.id -> if (kept) Placement.Kept else Placement.Own
                live -> hidden?.let { Placement.Under(counts = it, clauses = emptyList(), open = false) } ?: Placement.Own
                else -> Placement.Folded(counts = counted(steps), clauses = emptyList(), kept = kept)
            }
            row.copy(
                run = Run(
                    last = last.id,
                    steps = total.toUInt(),
                    live = live,
                    openBelow = openBelow,
                    gapBelow = false,
                    recent = after?.takeIf { it < 2 }?.toUInt(),
                ),
                placement = placement,
            )
        }
    }

    const val PAGE: Int = 24

    fun turnLineId(turn: Long): String = "turn-line:$turn"

    fun turnLine(
        turn: Long,
        order: Long,
        endedOrder: Long = order,
        outcome: TurnEnding = TurnEnding.COMPLETED,
        durationMs: Long? = 91_000L,
        closing: String? = null,
    ): Row = row(
        id = turnLineId(turn),
        order = order,
        kind = RowKind.TurnLine(
            TurnLine(
                turn = turn.toULong(),
                outcome = outcome,
                work = true,
                open = false,
                loading = false,
                unreachable = false,
                failed = false,
                durationMs = durationMs,
            ),
        ),
        attention = outcome == TurnEnding.FAILED,
    ).copy(
        atMs = atMsOf(endedOrder),
        closing = closing?.let { TurnClosing(words = it, failed = outcome == TurnEnding.FAILED) },
    )

    private val finishedWork = java.util.concurrent.ConcurrentHashMap<Pair<String, ULong>, Long>()

    fun finished(turn: Long, work: List<Row>): List<Row> {
        for (row in work) finishedWork[row.id to row.order] = turn
        return work
    }

    fun feed(
        rows: List<Row>,
        runs: Set<String> = emptySet(),
        groups: Set<String> = emptySet(),
        turns: Set<Long> = emptySet(),
    ): List<Row> = rows.mapNotNull { placed(it, rows, runs, groups, turns) }

    private fun placed(
        row: Row,
        rows: List<Row>,
        runs: Set<String>,
        groups: Set<String>,
        turns: Set<Long>,
    ): Row? {
        val kind = row.kind
        if (kind is RowKind.Hidden) return null
        if (kind is RowKind.TurnLine) {
            return row.copy(kind = RowKind.TurnLine(kind.v1.copy(open = kind.v1.turn.toLong() in turns)))
        }
        val turn = finishedWork[row.id to row.order]
        if (turn != null && turn !in turns) return null
        row.group?.let { grp ->
            val open = grp.first in groups
            if (!open && row.id != grp.first) return null
            return row.copy(group = grp.copy(open = open))
        }
        val run = row.run ?: return row
        if (run.last in runs) {
            if (kind.passesThroughRuns) return null
            val steps = rows.filter { it.run?.last == run.last && !it.kind.passesThroughRuns }
            if (row.id != steps.firstOrNull()?.id) return row.copy(placement = Placement.Own)
            val all = (steps.last().placement as? Placement.Folded)?.counts ?: counted(emptyList())
            return row.copy(placement = Placement.Under(counts = all, clauses = emptyList(), open = true))
        }
        if (row.placement == Placement.Own && run.recent != 0u) return null
        return row
    }

    private fun deniedStep(kind: RowKind): Boolean = when (kind) {
        is RowKind.ToolCall -> kind.state == CallPhase.DENIED
        is RowKind.Child -> kind.state == CallPhase.DENIED
        is RowKind.Subagent -> kind.state == CallPhase.DENIED
        is RowKind.FileChange -> kind.state == CallPhase.DENIED
        is RowKind.Command -> kind.state == CallPhase.DENIED
        is RowKind.Explore -> kind.state == CallPhase.DENIED
        else -> false
    }

    private fun counted(steps: List<Row>): RunCounts {
        var commands = 0
        var edits = 0
        var reads = 0
        var searches = 0
        var lists = 0
        var fetches = 0
        var subagents = 0
        var other = 0
        var denied = 0
        val editedPaths = mutableSetOf<String>()
        val readSubjects = mutableSetOf<String>()
        for (step in steps) {
            if (deniedStep(step.kind)) {
                denied += 1
                continue
            }
            when (val k = step.kind) {
                is RowKind.Command, is RowKind.Background -> commands += 1
                is RowKind.FileChange -> {
                    for (file in k.files) {
                        if (editedPaths.add(file.path)) edits += 1
                    }
                }
                is RowKind.Explore -> when (k.verb) {
                    ExploreVerb.READ -> if (readSubjects.add(k.subject)) reads += 1
                    ExploreVerb.SEARCH, ExploreVerb.WEB_SEARCH -> searches += 1
                    ExploreVerb.LIST -> lists += 1
                    ExploreVerb.FETCH -> fetches += 1
                }
                is RowKind.Subagent, is RowKind.Child -> subagents += 1
                RowKind.Hidden -> Unit
                else -> other += 1
            }
        }
        return RunCounts(
            commands = commands.toUInt(),
            edits = edits.toUInt(),
            reads = reads.toUInt(),
            searches = searches.toUInt(),
            lists = lists.toUInt(),
            fetches = fetches.toUInt(),
            subagents = subagents.toUInt(),
            other = other.toUInt(),
            denied = denied.toUInt(),
        )
    }
}
