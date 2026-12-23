package sh.amux.words

import sh.amux.appcore.ActivityNotice
import sh.amux.appcore.Dictation
import sh.amux.appcore.Gone
import sh.amux.push.PushWords
import sh.amux.uistate.Activity
import sh.amux.uistate.ActivityKind
import sh.amux.appcore.AgentExit
import sh.amux.wire.AgentNameProblem
import sh.amux.appcore.AnswerView
import sh.amux.appcore.AskBody
import sh.amux.appcore.AskCard
import sh.amux.uiformat.AttachmentView
import sh.amux.uistate.Attention
import sh.amux.wire.BoundaryKind
import sh.amux.appcore.CallPhase
import sh.amux.appcore.Choice
import sh.amux.appcore.ChoiceOutcome
import sh.amux.appcore.CommandView
import sh.amux.uistate.Composer
import sh.amux.appcore.ControlsSummary
import sh.amux.appcore.Decision
import sh.amux.appcore.DecisionView
import sh.amux.uistate.ExitCause
import sh.amux.appcore.ExploreVerb
import sh.amux.appcore.FieldProblem
import sh.amux.appcore.FileChangeView
import sh.amux.appcore.FileRow
import sh.amux.appcore.FleetCard
import sh.amux.appcore.GroupState
import sh.amux.appcore.JobRow
import sh.amux.appcore.LimitReached
import sh.amux.push.Said
import sh.amux.uiformat.LineKind
import sh.amux.appcore.ModeChoice
import sh.amux.appcore.Offline
import sh.amux.appcore.PermissionChoice
import sh.amux.appcore.PermissionGrant
import sh.amux.uistate.PhaseView
import sh.amux.appcore.NoticeReason
import sh.amux.appcore.QueuedRow
import sh.amux.appcore.Reach
import sh.amux.appcore.TurnEnding
import sh.amux.appcore.TurnLine
import sh.amux.appcore.Resolution
import sh.amux.appcore.ReviewBanner
import sh.amux.appcore.ReviewChip
import sh.amux.appcore.ReviewCommentAt
import sh.amux.appcore.ReviewCommentState
import sh.amux.appcore.ReviewEmpty
import sh.amux.appcore.ReviewFileFlag
import sh.amux.appcore.ReviewBreak
import sh.amux.appcore.ReviewWholeOf
import sh.amux.appcore.ReviewHeader
import sh.amux.appcore.ReviewNoLines
import sh.amux.appvalues.ReviewOutcome
import sh.amux.wire.ReviewStatus
import sh.amux.appcore.ReviewView
import sh.amux.appcore.Row
import sh.amux.appcore.RowKind
import sh.amux.appcore.Run
import sh.amux.appcore.RunClause
import sh.amux.appcore.RunClauseKind
import sh.amux.appcore.RunCount
import sh.amux.appcore.RunCounts
import sh.amux.appcore.Scope
import sh.amux.uiformat.ProsePart
import sh.amux.uiformat.Segment
import sh.amux.appcore.ServerView
import sh.amux.appcore.SettleCuts
import sh.amux.appcore.SettleWarning
import sh.amux.appcore.SettingsView
import sh.amux.wire.SignInState
import sh.amux.appcore.SignInView
import sh.amux.appcore.TaskMark
import sh.amux.appcore.TasksView
import sh.amux.appcore.Underway
import sh.amux.uistate.Waiting
import java.math.BigDecimal
import java.time.Instant
import java.time.ZoneId
import java.util.Locale

/**
 * How the phone words the chat's typed facts. The rows, the card and the
 * overview arrive as values; every sentence a person reads about them is
 * written here, so each can be read and tested apart from any view.
 */
object ChatWords {
    data class ChipParts(
        val name: String,
        val detail: String,
    )

    enum class AttachmentKind {
        Image,
        Video,
        File,
        Text,
        Review,
        Page,
        Terminal,
        Empty,
    }

    data class ActivityParts(
        val words: String,
        val subject: String?,
        val time: String?,
    )

    data class ControlsChip(
        val model: String,
        val detail: String,
        val unusual: List<String>,
    )

    data class ScopeRow(
        val title: String,
        val detail: String?,
    )

    // Numbers

    /** Why a typed agent name will not do. */
    fun nameProblem(problem: AgentNameProblem): String = when (problem) {
        AgentNameProblem.EMPTY -> "A name cannot be empty"
        AgentNameProblem.TOO_LONG -> "A name is at most 64 characters"
        AgentNameProblem.CHARACTERS -> "A name is lowercase letters, digits and hyphens, starting with a letter or digit"
    }

    /** What is wrong with a form field's value, under the field. */
    fun fieldProblem(problem: FieldProblem): String = when (problem) {
        FieldProblem.Required -> "Required"
        FieldProblem.NotANumber -> "Enter a number"
        FieldProblem.NotWholeNumber -> "Enter a whole number"
        is FieldProblem.BelowMinimum -> "At least ${formatNumber(problem.minimum)}"
        is FieldProblem.AboveMaximum -> "At most ${formatNumber(problem.maximum)}"
        is FieldProblem.TooShort ->
            if (problem.minLength == 1u) "At least 1 character" else "At least ${problem.minLength} characters"
        is FieldProblem.TooLong ->
            if (problem.maxLength == 1u) "At most 1 character" else "At most ${problem.maxLength} characters"
        is FieldProblem.TooFew -> "Pick at least ${problem.minItems}"
        is FieldProblem.TooMany -> "Pick at most ${problem.maxItems}"
    }

    /**
     * `"4s"`, `"1m 42s"`, `"2h"`: whole seconds, rounded up. A tenth of a
     * second is precision nobody reads a chat for, and rounding up keeps a
     * turn that ran at all from claiming it took nothing.
     */
    fun duration(ms: Long): String {
        val secs = (maxOf(0L, ms) + 999L) / 1_000L
        if (secs < 60L) return "${secs}s"
        val mins = secs / 60L
        if (mins < 60L) return if (secs % 60L == 0L) "${mins}m" else "${mins}m ${secs % 60L}s"
        return if (mins % 60L == 0L) "${mins / 60L}h" else "${mins / 60L}h ${mins % 60L}m"
    }

    /** `"148k"`, `"1.2M"`, `"812"`. */
    fun tokens(count: Long): String = when {
        count < 1_000L -> "$count"
        count < 1_000_000L -> "${count / 1_000L}k"
        else -> String.format(Locale.US, "%.1fM", count.toDouble() / 1_000_000.0)
    }

    /** `"12 KB"`, `"3.4 MB"`, `"900 B"`. */
    fun bytes(size: Long): String = when {
        size < 1_024L -> "$size B"
        size < 1_048_576L -> "${size / 1_024L} KB"
        else -> String.format(Locale.US, "%.1f MB", size.toDouble() / 1_048_576.0)
    }

    fun plural(count: Int, one: String, many: String): String =
        if (count == 1) one else many

    // Rows

    /**
     * Formats Rust-ordered [RunClause]s into a run summary.
     */
    fun run(clauses: List<RunClause>): String {
        val words = clauses.joinToString(", ") { runClause(it) }
        return words.replaceFirstChar { it.titlecase(Locale.ROOT) }
    }

    private fun runClause(clause: RunClause): String = when (clause.kind) {
        RunClauseKind.READS -> when (val c = clause.count) {
            RunCount.Uncounted -> "read files"
            is RunCount.AtLeast -> "read ${c.v1}+ files"
            is RunCount.Exact -> if (c.v1 == 1u) "read 1 file" else "read ${c.v1} files"
        }
        RunClauseKind.EDITS -> when (val c = clause.count) {
            RunCount.Uncounted -> "edited files"
            is RunCount.AtLeast -> "edited ${c.v1}+ files"
            is RunCount.Exact -> if (c.v1 == 1u) "edited 1 file" else "edited ${c.v1} files"
        }
        RunClauseKind.COMMANDS -> when (val c = clause.count) {
            RunCount.Uncounted -> "ran commands"
            is RunCount.AtLeast -> "ran ${c.v1}+ commands"
            is RunCount.Exact -> if (c.v1 == 1u) "ran 1 command" else "ran ${c.v1} commands"
        }
        RunClauseKind.SEARCHES -> when (val c = clause.count) {
            RunCount.Uncounted -> "searched"
            is RunCount.AtLeast -> "searched ${c.v1}+ times"
            is RunCount.Exact -> if (c.v1 == 1u) "searched once" else "searched ${c.v1} times"
        }
        RunClauseKind.LISTS -> when (val c = clause.count) {
            RunCount.Uncounted -> "listed folders"
            is RunCount.AtLeast -> "listed ${c.v1}+ folders"
            is RunCount.Exact -> if (c.v1 == 1u) "listed 1 folder" else "listed ${c.v1} folders"
        }
        RunClauseKind.FETCHES -> when (val c = clause.count) {
            RunCount.Uncounted -> "fetched pages"
            is RunCount.AtLeast -> "fetched ${c.v1}+ pages"
            is RunCount.Exact -> if (c.v1 == 1u) "fetched 1 page" else "fetched ${c.v1} pages"
        }
        RunClauseKind.OTHER_TOOLS -> when (val c = clause.count) {
            RunCount.Uncounted -> "used tools"
            is RunCount.AtLeast -> "used ${c.v1}+ tools"
            is RunCount.Exact -> if (c.v1 == 1u) "used 1 tool" else "used ${c.v1} tools"
        }
        RunClauseKind.SUBAGENTS -> when (val c = clause.count) {
            RunCount.Uncounted -> "started subagents"
            is RunCount.AtLeast -> "started ${c.v1}+ subagents"
            is RunCount.Exact -> if (c.v1 == 1u) "started 1 subagent" else "started ${c.v1} subagents"
        }
        RunClauseKind.DENIED -> when (val c = clause.count) {
            RunCount.Uncounted -> "denied steps"
            is RunCount.AtLeast -> "denied ${c.v1}+ steps"
            is RunCount.Exact -> if (c.v1 == 1u) "denied 1 step" else "denied ${c.v1} steps"
        }
        RunClauseKind.STEPS -> when (val c = clause.count) {
            RunCount.Uncounted -> "took steps"
            is RunCount.AtLeast -> "took ${c.v1}+ steps"
            is RunCount.Exact -> if (c.v1 == 1u) "took 1 step" else "took ${c.v1} steps"
        }
    }

    /**
     * `"Read 3 files, edited 2 files, ran 4 commands"`: fallback for callers
     * that hold a [Run] and [RunCounts] directly without pre-computed clauses.
     */
    fun run(run: Run?, counts: RunCounts?): String {
        val openBelow = run?.openBelow == true
        val gapBelow = run?.gapBelow == true
        val c = counts ?: RunCounts(
            commands = 0u,
            edits = 0u,
            reads = 0u,
            searches = 0u,
            lists = 0u,
            fetches = 0u,
            subagents = 0u,
            other = 0u,
            denied = 0u,
        )
        fun count(n: UInt): RunCount = when {
            gapBelow -> RunCount.Uncounted
            openBelow -> RunCount.AtLeast(n)
            else -> RunCount.Exact(n)
        }
        val pairs = listOf(
            c.reads to RunClauseKind.READS,
            c.edits to RunClauseKind.EDITS,
            c.commands to RunClauseKind.COMMANDS,
            c.searches to RunClauseKind.SEARCHES,
            c.lists to RunClauseKind.LISTS,
            c.fetches to RunClauseKind.FETCHES,
            c.other to RunClauseKind.OTHER_TOOLS,
            c.subagents to RunClauseKind.SUBAGENTS,
            c.denied to RunClauseKind.DENIED,
        )
        val clauses = pairs.mapNotNull { (n, kind) ->
            if (n > 0u) RunClause(kind = kind, count = count(n)) else null
        }.ifEmpty {
            val steps = run?.steps ?: 0u
            if (steps > 0u) listOf(RunClause(kind = RunClauseKind.STEPS, count = count(steps))) else emptyList()
        }
        return run(clauses)
    }

    /**
     * What the agent said a command is for, as it wrote it; null when it
     * said nothing, as Codex never does.
     */
    fun described(description: String): String? {
        val said = firstLine(description).trim { it == ' ' || it == '\t' }
        return said.ifEmpty { null }
    }

    /** `"$ cargo test -p store"`: a command under the words that describe it. */
    fun commandLine(command: String): String = "$ " + firstLine(command)

    /**
     * Where a described command stands, which no verb says: the agent's
     * words lead its row. A failure says itself in the meta already.
     */
    fun describedState(phase: CallPhase, decided: Boolean): String? =
        if (phase == CallPhase.FAILED) null else state(phase, decided = decided)

    fun explore(verb: ExploreVerb): String = when (verb) {
        ExploreVerb.READ -> "Read"
        ExploreVerb.SEARCH -> "Searched"
        ExploreVerb.LIST -> "Listed"
        ExploreVerb.FETCH -> "Fetched"
        ExploreVerb.WEB_SEARCH -> "Searched the web"
    }

    /**
     * A call's phase beside it, for a row whose verb does not say it. With
     * a decision on the row, the decision says what came of asking, so the
     * phase's word for the same thing is left to it.
     */
    fun state(phase: CallPhase, decided: Boolean): String? = when (phase) {
        CallPhase.ASKING, CallPhase.PENDING -> if (decided) null else "waiting"
        CallPhase.RUNNING -> "running"
        CallPhase.SUCCEEDED -> null
        CallPhase.FAILED -> "failed"
        CallPhase.DENIED -> if (decided) null else "denied"
        CallPhase.CANCELLED -> if (decided) null else "cancelled"
    }

    /**
     * A call's verb says what happened to it: asking the person, under way,
     * refused, cancelled or done.
     */
    fun verb(
        phase: CallPhase,
        row: Row,
        wants: String,
        doing: String,
        done: String,
    ): String = when (phase) {
        CallPhase.DENIED -> "Denied"
        CallPhase.ASKING -> wants
        CallPhase.PENDING, CallPhase.RUNNING -> doing
        CallPhase.CANCELLED -> "Cancelled"
        CallPhase.SUCCEEDED -> when (row.decision?.outcome) {
            DecisionView.ALLOWED -> "Allowed"
            DecisionView.AUTO_APPROVED -> "Auto-approved"
            else -> done
        }
        CallPhase.FAILED -> done
    }

    /**
     * Whether the verb [verb] gives a call in this phase already names its
     * decision's outcome.
     */
    fun verbSays(phase: CallPhase, outcome: DecisionView): Boolean = when (outcome) {
        DecisionView.DENIED -> phase == CallPhase.DENIED
        DecisionView.ALLOWED, DecisionView.AUTO_APPROVED -> phase == CallPhase.SUCCEEDED
        DecisionView.DISMISSED -> false
    }

    /**
     * A permission decision as meta: allowed or denied, its scope and the
     * note. The outcome word is left off when the verb already says it.
     */
    fun decision(
        decision: Decision,
        verbSaysIt: Boolean = false,
        note: Boolean = true,
    ): String {
        val parts = mutableListOf<String>()
        if (!verbSaysIt) {
            parts.add(
                when (decision.outcome) {
                    DecisionView.ALLOWED -> "allowed"
                    DecisionView.DENIED -> "denied"
                    DecisionView.AUTO_APPROVED -> "auto-approved"
                    DecisionView.DISMISSED -> "dismissed"
                },
            )
        }
        decision.granted?.let { parts.add(grant(it)) }
        if (note) {
            decision.note?.let { parts.add("\u201C${firstLine(it)}\u201D") }
        }
        return parts.joinToString(" · ")
    }

    /**
     * The row's meta with its decision after it. [verbPhase] is the phase
     * of a row whose verb comes from [verb], so the decision's outcome is
     * left off where that verb says it.
     */
    fun meta(
        meta: List<String>,
        row: Row,
        verbPhase: CallPhase? = null,
        note: Boolean = true,
    ): String {
        val kept = meta.filter { it.isNotEmpty() }.toMutableList()
        row.decision?.let { dec ->
            val decided = decision(
                decision = dec,
                verbSaysIt = verbPhase?.let { verbSays(it, dec.outcome) } ?: false,
                note = note,
            )
            if (decided.isNotEmpty()) kept.add(decided)
        }
        return kept.joinToString(" · ")
    }

    fun answer(answer: AnswerView): String {
        if (answer.hidden) return "answered (hidden)"
        if (answer.skipped) return "Skipped"
        val picks = answer.picked.toMutableList()
        answer.other?.let { picks.add("\u201C$it\u201D") }
        return picks.joinToString(", ")
    }

    fun resolution(resolution: Resolution, answered: String): String = when (resolution) {
        Resolution.OPEN -> "Asking"
        Resolution.ANSWERED -> answered
        Resolution.DECLINED -> "Declined"
        Resolution.CANCELLED -> "Cancelled"
        Resolution.REPLIED -> "Replied instead"
        Resolution.DISMISSED -> "Dismissed"
    }

    /** What an allowance granted beyond the one call. */
    fun grant(grant: PermissionGrant): String = when (grant) {
        is PermissionGrant.Claude -> when {
            grant.subjects.isNotEmpty() ->
                "always ${grant.subjects.joinToString(", ")} ${scope(grant.destination)}"
            grant.directories.isNotEmpty() ->
                "access to ${grant.directories.joinToString(", ")} ${scope(grant.destination)}"
            grant.modeName.isNotEmpty() ->
                "switched to ${grant.modeName}"
            else ->
                "always ${scope(grant.destination)}"
        }
        PermissionGrant.Session -> "this session"
        PermissionGrant.Always -> "always, in every project"
        is PermissionGrant.CommandPrefix ->
            "commands starting with ${grant.words.joinToString(" ")}"
        is PermissionGrant.NetworkHosts ->
            if (grant.hosts.isEmpty()) {
                "network access"
            } else {
                "network access to ${grant.hosts.joinToString(", ")}"
            }
    }

    fun boundary(kind: BoundaryKind, cause: String): String {
        val word = when (kind) {
            BoundaryKind.STARTED -> "Started"
            BoundaryKind.CLEARED -> "Cleared"
            BoundaryKind.COMPACTED -> "Compacted"
            BoundaryKind.RESUMED -> "Resumed"
            BoundaryKind.FORKED -> "Forked"
            BoundaryKind.RESTARTED -> "Restarted"
            BoundaryKind.EXITED -> "Ended"
            BoundaryKind.DAEMON_LOST -> "amux stopped"
            BoundaryKind.UNSPECIFIED -> "Session"
        }
        return if (cause.isEmpty()) word else "$word · $cause"
    }

    /**
     * `"Compacted · 148k → 22k"`; `"Compacted while idle · 248k → 31k"` for
     * one amux ran while the agent sat idle.
     */
    fun compaction(
        before: Long?,
        after: Long?,
        automatic: Boolean,
        idle: Boolean = false,
    ): String {
        var words = if (idle) "Compacted while idle" else "Compacted"
        if (before != null && after != null) {
            words += " · ${tokens(before)} \u2192 ${tokens(after)}"
        }
        if (automatic && !idle) {
            words += " · automatic"
        }
        return words
    }

    /**
     * A finished turn's line: `"Worked for 1m 31s"`, `"Stopped after 12s"`,
     * `"Failed after 40s"`, or `"Ended after 3m"` when the provider exited
     * under it or the turn was closed for it.
     */
    fun turnLine(line: TurnLine): String {
        val took = line.durationMs?.toLong()?.let(::duration)
        return when (line.outcome) {
            TurnEnding.COMPLETED -> took?.let { "Worked for $it" } ?: "Worked"
            TurnEnding.STOPPED -> took?.let { "Stopped after $it" } ?: "Stopped"
            TurnEnding.FAILED -> took?.let { "Failed after $it" } ?: "Failed"
            TurnEnding.EXITED, TurnEnding.ENDED -> took?.let { "Ended after $it" } ?: "Ended"
        }
    }

    /**
     * What a turn's line says beside its words while its work is read
     * (`"Loading…"`), when [host], which holds it, can’t be reached, or when
     * it could not be read for another reason; null otherwise.
     */
    fun turnLineState(line: TurnLine, host: String): String? =
        readState(line.unreachable, line.failed, line.loading, host)

    /** The running turn's work older than what a chat opened on it holds. */
    const val EARLIER_WORK: String = "Earlier work"

    /** What the earlier-work row says beside its words, as a turn's line does. */
    fun earlierWorkState(row: RowKind.EarlierWork, host: String): String? =
        readState(row.unreachable, row.failed, row.loading, host)

    private fun readState(unreachable: Boolean, failed: Boolean, loading: Boolean, host: String): String? = when {
        unreachable -> "Can’t reach $host"
        failed -> "Couldn’t load this turn"
        loading -> "Loading…"
        else -> null
    }

    /** How background work ended, as the notification that says so reads. */
    fun task(state: CallPhase): String = when (state) {
        CallPhase.FAILED -> "Background task failed"
        CallPhase.CANCELLED, CallPhase.DENIED -> "Background task stopped"
        CallPhase.ASKING, CallPhase.PENDING, CallPhase.RUNNING -> "Background task running"
        CallPhase.SUCCEEDED -> "Background task finished"
    }

    fun thinking(open: Boolean, durationMs: Long?): String {
        if (open) return "Thinking"
        if (durationMs == null) return "Thought"
        return "Thought for ${duration(durationMs)}"
    }

    /** An attachment as its chip names it, from the reference alone. */
    private val PASTED_NAME = Regex("^pasted-\\d+$")

    fun chip(view: AttachmentView): String {
        val (name, detail) = chipParts(view)
        return if (detail.isEmpty()) name else "$name · $detail"
    }

    /**
     * A chip's name and what it measures, apart: at a large text size the
     * name wraps and the size goes under it, and neither cuts the other.
     */
    fun chipParts(view: AttachmentView): ChipParts = when (view) {
        is AttachmentView.Image -> ChipParts(view.v1.name, bytes(view.v1.size.toLong()))
        is AttachmentView.Video -> ChipParts(view.v1.name, bytes(view.v1.size.toLong()))
        is AttachmentView.File -> ChipParts(view.v1.name, bytes(view.v1.size.toLong()))
        is AttachmentView.Text -> {
            val label = if (view.name.isEmpty() || PASTED_NAME.matches(view.name)) ChatNotices.PASTED_TEXT else view.name
            ChipParts(label, if (view.lines == 1u) "1 line" else "${view.lines} lines")
        }
        is AttachmentView.SentReview ->
            ChipParts("Review", if (view.comments == 1u) "1 comment" else "${view.comments} comments")
        is AttachmentView.Page ->
            ChipParts(view.title, if (view.comments == 1u) "1 comment" else "${view.comments} comments")
        is AttachmentView.Terminal -> {
            val card = view.v1
            if (card.command.isEmpty()) {
                ChipParts(card.name, card.file?.let { bytes(it.size.toLong()) } ?: lines(lines(card.text.orEmpty())))
            } else {
                val failed = card.exitCode?.takeIf { it != 0 }
                ChipParts("$ " + card.command.lineSequence().first(), failed?.let { "exit $it" }.orEmpty())
            }
        }
        AttachmentView.Empty -> ChipParts("Attachment", "")
    }

    fun chipKind(view: AttachmentView): AttachmentKind = when (view) {
        is AttachmentView.Image -> AttachmentKind.Image
        is AttachmentView.Video -> AttachmentKind.Video
        is AttachmentView.File -> AttachmentKind.File
        is AttachmentView.Text -> AttachmentKind.Text
        is AttachmentView.SentReview -> AttachmentKind.Review
        is AttachmentView.Page -> AttachmentKind.Page
        is AttachmentView.Terminal -> AttachmentKind.Terminal
        AttachmentView.Empty -> AttachmentKind.Empty
    }

    /**
     * What Codex's automatic reviewer did, as the row's verb; a status this
     * build does not know in Codex's own word.
     */
    fun autoReview(status: ReviewStatus, word: String): String = when (status) {
        ReviewStatus.APPROVED -> "Auto-approved"
        ReviewStatus.DENIED -> "Auto-denied"
        ReviewStatus.IN_PROGRESS -> "Auto-reviewing"
        ReviewStatus.TIMEOUT -> "Auto-review timed out"
        ReviewStatus.ABORT -> "Auto-review stopped"
        ReviewStatus.UNSPECIFIED -> "Auto-reviewed $word"
    }

    fun firstLine(text: String): String {
        val newline = text.indexOf('\n')
        return if (newline < 0) text else text.substring(0, newline)
    }

    /** A row's words as they were written, each attachment as its chip. */
    @JvmName("textOfParts")
    fun text(parts: List<ProsePart>): String =
        parts.joinToString("") { part ->
            when (part) {
                is ProsePart.Text -> part.v1.source
                is ProsePart.Attachment -> "[${chip(part.v1)}]"
            }
        }

    /** Its words on one line, for a row that has only one. */
    @JvmName("lineOfParts")
    fun line(parts: List<ProsePart>): String = onOneLine(text(parts))

    fun line(segments: List<Segment>): String = onOneLine(text(segments))

    private fun onOneLine(words: String): String = words.trim().replace(Regex("\\s+"), " ")

    fun text(segments: List<Segment>): String =
        segments.joinToString("") { segment ->
            when (segment) {
                is Segment.Text -> segment.v1
                is Segment.Attachment -> "[${chip(segment.v1)}]"
            }
        }

    // The activity line

    /**
     * `"Running cargo test · 12s"`, as one sentence to hear. [subject] names
     * the call a Running line points at, when the chat holds it.
     */
    fun activity(
        kind: ActivityKind,
        elapsedMs: Long,
        subject: String?,
        sinceMs: Long = 0L,
        subagents: GroupState? = null,
    ): String {
        val parts = activityParts(
            kind = kind,
            elapsedMs = elapsedMs,
            subject = subject,
            sinceMs = sinceMs,
            subagents = subagents,
        )
        val head = listOfNotNull(parts.words, parts.subject).joinToString(" ")
        return listOfNotNull(head, parts.time).joinToString(" · ")
    }

    /**
     * The activity line in its three drawn parts: the words, the subject a
     * Running line names (set in mono), and the elapsed time at the end.
     */
    /**
     * What an activity at the feed's end says, with its subject and time:
     * the words every client shows beside the working dot. [nowMs] of zero
     * (a still frame with no clock) shows no time.
     */
    fun activityRow(activity: Activity, nowMs: Long, subagents: GroupState?): ActivityParts {
        val elapsed = if (nowMs > 0L && activity.sinceMs > 0L) maxOf(0L, nowMs - activity.sinceMs) else 0L
        val parts = activityParts(activity.kind, elapsed, subject = null, sinceMs = activity.sinceMs, subagents = subagents)
        if (activity.kind !is ActivityKind.Subagents) return parts
        val waiting = (subagents?.needsYou ?: 0u) > 0u
        return ActivityParts(
            words = if (waiting) parts.words else "Waiting on subagents",
            subject = null,
            time = if (elapsed > 0L) duration((elapsed / 1_000L) * 1_000L) else null,
        )
    }

    /** The feed's last line on what the agent does, as the core names it. */
    fun activityNotice(notice: ActivityNotice, nowMs: Long): ActivityParts {
        val since = notice.since
        val elapsedMs = if (nowMs > 0L && since > 0L) maxOf(0L, nowMs - since) else 0L
        val elapsed = duration((elapsedMs / 1_000L) * 1_000L)
        return when (notice) {
            is ActivityNotice.Working -> ActivityParts("Working", null, elapsed)
            is ActivityNotice.Thinking -> ActivityParts("Thinking", null, null)
            is ActivityNotice.Running -> ActivityParts("Running", null, elapsed)
            is ActivityNotice.SubagentsWorking ->
                ActivityParts("Waiting on subagents", null, if (elapsedMs > 0L) elapsed else null)
            is ActivityNotice.SubagentsWaiting -> ActivityParts(
                "${subagentGroup(notice.summary.total.toInt())} · " +
                    notice.summary.parts.joinToString(" · ") { it.standing.countWords(it.count.toInt()) },
                null,
                null,
            )
            is ActivityNotice.BackgroundJobs -> ActivityParts(
                if (notice.count == 1u) "1 background job running" else "${notice.count} background jobs running",
                null,
                null,
            )
            is ActivityNotice.Compacting -> ActivityParts("Compacting", null, null)
            is ActivityNotice.SafetyCheck -> ActivityParts("Running safety checks", null, null)
            is ActivityNotice.Retrying -> {
                val left = notice.retryAtMs?.let { it - nowMs } ?: 0L
                val of = notice.maxAttempts?.takeIf { it > 0u }
                val words = if (of != null) "Retrying · attempt ${notice.attempt} of $of" else "Retrying · attempt ${notice.attempt}"
                ActivityParts(words, null, if (left > 0L) "in ${duration(left)}" else null)
            }
        }
    }

    fun activityParts(
        kind: ActivityKind,
        elapsedMs: Long,
        subject: String?,
        sinceMs: Long = 0L,
        subagents: GroupState? = null,
    ): ActivityParts {
        val elapsed = duration((elapsedMs / 1_000L) * 1_000L)
        return when (kind) {
            ActivityKind.Working -> ActivityParts("Working", null, elapsed)
            ActivityKind.Thinking -> ActivityParts("Thinking", null, null)
            is ActivityKind.Running -> {
                val named = subject?.takeIf { it.isNotEmpty() }
                ActivityParts("Running", named, elapsed)
            }
            is ActivityKind.Subagents -> {
                if (subagents != null && subagents.needsYou > 0u) {
                    ActivityParts(subagentActivity(subagents), null, null)
                } else {
                    val label = if (kind.count == 1u) {
                        "1 subagent working"
                    } else {
                        "${kind.count} subagents working"
                    }
                    ActivityParts(label, null, null)
                }
            }
            is ActivityKind.Background -> {
                val label = if (kind.jobs == 1u) {
                    "1 background job running"
                } else {
                    "${kind.jobs} background jobs running"
                }
                ActivityParts(label, null, null)
            }
            ActivityKind.Compacting -> ActivityParts("Compacting", null, null)
            ActivityKind.SafetyCheck -> ActivityParts("Running safety checks", null, null)
            is ActivityKind.Retrying -> {
                val left = if (sinceMs > 0L) (kind.retryAtMs?.toLong() ?: 0L) - sinceMs - elapsedMs else 0L
                val words = if (kind.maxAttempts > 0u) {
                    "Retrying · attempt ${kind.attempt} of ${kind.maxAttempts}"
                } else {
                    "Retrying · attempt ${kind.attempt}"
                }
                ActivityParts(words, null, if (left > 0L) "in ${duration(left)}" else null)
            }
        }
    }

    /** What a row names when the activity line points at it. */
    fun subject(row: Row): String? = when (val kind = row.kind) {
        is RowKind.Command -> described(kind.description) ?: firstLine(kind.command)
        is RowKind.Explore -> kind.subject
        is RowKind.ToolCall ->
            if (kind.server.isEmpty()) kind.tool else "${kind.server} · ${kind.tool}"
        is RowKind.Child -> kind.name.ifEmpty { null }
        is RowKind.FileChange -> kind.files.firstOrNull()?.path
        is RowKind.Subagent -> firstLine(kind.description)
        else -> null
    }

    // The composer

    /** A file of the chat's that could not be brought here to open, and why. */
    fun notOpened(name: String, why: String): String = "Couldn\u2019t open ${name.ifEmpty { "the file" }}. $why"

    /** Why a chat can no longer be served. */
    fun gone(gone: Gone, host: String): String = when (gone) {
        Gone.DELETED -> "This agent was deleted."
        Gone.UNLINKED -> "${PlaceNames.host(host)} unpaired this phone."
    }

    /** What the composer says of dictation as it goes; nothing while it is off. */
    fun dictation(dictation: Dictation): String? = when (dictation) {
        Dictation.OFF -> null
        Dictation.STARTING -> "Getting ready to listen. Your draft stays here."
        Dictation.LISTENING -> "Listening. Tap Stop Dictation when you’re done."
        Dictation.DENIED -> "Dictation needs microphone and speech access. You can allow them in Settings."
        Dictation.UNAVAILABLE -> "Dictation isn’t available right now. You can keep typing."
    }

    /**
     * What the empty field says: `"Reply"`, or why sending waits while the
     * draft is kept.
     */
    fun placeholder(
        composer: Composer?,
        host: String,
        reach: Reach,
        connecting: Boolean = false,
        working: Boolean,
        limit: String? = null,
    ): String {
        if (connecting && composer is Composer.Waiting && composer.v1 == Waiting.DETACHED) {
            return "Reply"
        }
        return when (composer) {
            Composer.Send, null -> {
                if (limit != null) {
                    limit
                } else if (working) {
                    "Queue a message"
                } else {
                    "Reply"
                }
            }
            Composer.Resume -> "Reply"
            is Composer.Waiting -> when (composer.v1) {
                Waiting.CATCHING_UP -> "Catching up · your draft is kept"
                Waiting.RECONNECTING -> "Reconnecting · your draft is kept"
                Waiting.DETACHED -> when (reach) {
                    is Reach.Offline -> when (reach.v1) {
                        Offline.REVOKED -> "$host unpaired this phone · your draft is kept"
                        Offline.SIGNED_OUT -> "This phone is signed out · your draft is kept"
                        Offline.PLAIN -> "$host is out of reach · your draft is kept"
                    }
                    else -> "$host is out of reach · your draft is kept"
                }
            }
            // A provider subagent's chat, and an agent that cannot be
            // resumed, draw no field to say anything in.
            is Composer.Native, Composer.Ended -> ""
        }
    }

    /**
     * Where an agent that cannot be resumed has its composer: its program
     * cannot reopen the conversation, so nothing more goes to it. Named by
     * its provider, as the terminal names it.
     */
    fun endedForGood(provider: String): String = "Ended · $provider can\u2019t reopen this conversation"

    /**
     * What an agent's notice says: its own title, else its words' first
     * line, else what cut the turn short; and what is left of its words.
     */
    fun notice(reason: NoticeReason, title: String, text: String): Pair<String, String> {
        if (title.isNotEmpty()) return title to text.trim()
        if (text.isBlank()) {
            val said = when (reason) {
                NoticeReason.AGENT -> ""
                NoticeReason.REFUSAL -> "The model refused to go on"
                NoticeReason.MAX_TOKENS -> "The turn reached the model\u2019s token limit"
                NoticeReason.MAX_TURN_REQUESTS -> "The turn reached its limit on model requests"
            }
            return said to ""
        }
        val first = text.substringBefore('\n')
        val rest = if ('\n' in text) text.substringAfter('\n').trim() else ""
        return first to rest
    }

    fun queued(row: QueuedRow): String = when {
        row.steered -> "steered"
        row.fromAgent != null -> "queued from ${row.fromAgent}"
        else -> QUEUED
    }

    const val QUEUED: String = "queued"

    /**
     * What keeps a prompt of this client's on its way: its host while the
     * link is down, or that it perhaps never arrived. Null while nothing
     * does: it reads as sent, and only trouble is worth a word.
     */
    fun underway(underway: Underway, host: String): String? = when (underway) {
        is Underway.Sending -> if (underway.waiting) "waiting for $host\u2026" else null
        Underway.MayNotHaveArrived -> "may not have arrived"
    }

    /**
     * Where one file starts in a patch of several: its path, and what happens
     * to it when that is more than an edit.
     */
    fun fileHeader(file: FileRow): String = when (val change = file.change) {
        is FileChangeView.Created -> "${file.path} (new file)"
        FileChangeView.Deleted -> "${file.path} (deleted)"
        is FileChangeView.Moved -> "${file.path} \u2192 ${change.to}"
        FileChangeView.Edited, is FileChangeView.Writing -> file.path
    }

    // Review

    fun files(count: Int): String = if (count == 1) "1 file" else "$count files"

    fun comments(count: Int): String = if (count == 1) "1 comment" else "$count comments"

    /** `"4 files, 18 added, 28 removed"`: the counts as a sentence to hear. */
    fun changes(files: Int, added: Int, removed: Int): String =
        "${files(files)}, $added added, $removed removed"

    /** `"1 line"`, `"12 lines"`. */
    fun lines(count: Int): String = if (count == 1) "1 line" else "$count lines"

    fun commentOn(lines: Int): String =
        if (lines == 1) "Comment on 1 line" else "Comment on $lines lines"

    // The agent's review

    /**
     * `"Review · 3 comments"`: the composer's chip while the agent's review
     * holds drafts, which the next send carries.
     */
    fun reviewChip(chip: ReviewChip): String = "Review · ${comments(chip.comments.toInt())}"

    /** Beside the chip when the agent changed code after the drafts were written on it. */
    const val REVIEW_CHIP_MOVED: String = "Written on older code"

    /** The chip's ✕ asks this before the drafts go. */
    fun discardDrafts(count: Int): String =
        if (count == 1) "Discard 1 draft?" else "Discard $count drafts?"

    const val DISCARD_DRAFTS_DETAIL: String = "Comments not yet sent are deleted. Sent comments stay."

    const val START_OVER_QUESTION: String = "Start the review over?"

    const val START_OVER_DETAIL: String =
        "Every comment on it is deleted, sent or not, and the next look is a first look. The chat keeps what was sent."

    const val DELETE_COMMENT_QUESTION: String = "Delete this comment?"

    const val DELETE_COMMENT_DETAIL: String = "This can’t be undone."

    /** A view's name on the switch between them. */
    fun reviewView(view: ReviewView): String = when (view) {
        ReviewView.ALL -> "All changes"
        ReviewView.SINCE_LAST -> "Since your last review"
    }

    /** What the view shown compares against: `"Since main"`, `"Uncommitted"`, `"Since your last review"`. */
    fun reviewAgainst(header: ReviewHeader): String = when {
        header.view == ReviewView.SINCE_LAST -> "Since your last review"
        else -> against(header.baseBranch)
    }

    /** What an agent's changes are counted against: `"Since main"`, or `"Uncommitted"` with no base branch. */
    private fun against(base: String): String = if (base.isEmpty()) "Uncommitted" else "Since $base"

    /** Said above the files. */
    fun reviewBanner(banner: ReviewBanner): String = when (banner) {
        ReviewBanner.ChangedSinceYouStarted ->
            "Changed since you started. Refreshing moves your drafts to the code as it is now."
        ReviewBanner.ChangedSince -> "The agent changed code since this snapshot."
        is ReviewBanner.MovedDrafts -> if (banner.count == 1u) {
            "Refreshing moved 1 draft. If its lines were edited, it is now on its file."
        } else {
            "Refreshing moved ${banner.count} drafts. Any whose lines were edited are now on their files."
        }
        ReviewBanner.MergeUnderway ->
            "A merge or rebase was under way, so conflicted files hold their markers."
        ReviewBanner.NotARepository -> "This agent\u2019s folder isn\u2019t a git repository, so it has no review."
        ReviewBanner.RoundGone ->
            "The round\u2019s snapshot is gone from the agent\u2019s device. Its comments show with the code saved with them."
        is ReviewBanner.SnapshotFailed -> "Couldn\u2019t take a snapshot of the working tree: ${banner.message}"
        ReviewBanner.Unreachable ->
            "This agent\u2019s device can\u2019t be reached. What was loaded still reads, but comments can\u2019t be saved until it\u2019s back."
    }

    /** What a banner offers to do about it, when anything. */
    fun reviewBannerAction(banner: ReviewBanner): String? = when (banner) {
        ReviewBanner.ChangedSinceYouStarted, ReviewBanner.ChangedSince -> "Refresh"
        is ReviewBanner.SnapshotFailed -> "Try Again"
        else -> null
    }

    const val REVIEW_OPENING: String = "Opening the review\u2026"

    fun reviewEmpty(empty: ReviewEmpty): String = when (empty) {
        ReviewEmpty.NOTHING -> "Nothing to review: no changes and no comments."
        ReviewEmpty.NOTHING_SINCE -> "Nothing changed since your last review."
    }

    fun reviewNoLines(why: ReviewNoLines): String = when (why) {
        ReviewNoLines.BINARY -> "A binary file, with no lines to show"
        ReviewNoLines.TOO_LARGE -> "Too large a change to show here"
    }

    /** Why a file starts folded. */
    fun reviewFlag(flag: ReviewFileFlag): String = when (flag) {
        ReviewFileFlag.GENERATED -> "Generated"
        ReviewFileFlag.LOCKFILE -> "Lock file"
        ReviewFileFlag.VENDORED -> "Vendored"
        ReviewFileFlag.LARGE -> "Large"
    }

    /** `"Draft"`, `"Sent in round 2"`. */
    fun reviewCommentState(state: ReviewCommentState): String = when (state) {
        ReviewCommentState.Draft -> "Draft"
        is ReviewCommentState.Sent -> "Sent in round ${state.round}"
    }

    /** Where a comment sits, when it is not under its lines: null for one that is. */
    fun reviewCommentAt(at: ReviewCommentAt): String? = when (at) {
        is ReviewCommentAt.Lines -> null
        ReviewCommentAt.File -> "On the file"
        ReviewCommentAt.Outdated -> "The lines changed since"
    }

    /** Beside a sent comment whose code nearby changed since it was sent. */
    const val REVIEW_CHANGED_NEAR: String = "The code near it changed"

    /** `"Line 41"`, `"Lines 41–42"`. */
    fun reviewLines(start: Int, end: Int): String =
        if (start == end) "Line $start" else "Lines $start\u2013$end"

    /**
     * What a break says: where the code beside it sits, when the reader can
     * no longer see that, or how much it hides.
     */
    fun reviewBreak(of: ReviewBreak): String = of.scope.lastOrNull() ?: lines(of.hidden.toInt())

    /** All of a short break at once. */
    fun reviewShow(hidden: Int): String = "Show ${lines(hidden)}"

    fun reviewWhole(of: ReviewWholeOf): String = when (of) {
        ReviewWholeOf.FUNCTION -> "Whole function"
        ReviewWholeOf.TYPE -> "Whole type"
        ReviewWholeOf.VALUE -> "Whole value"
    }

    /** Below the code above a break, and above the code below it. */
    const val REVIEW_MORE_BELOW: String = "Show more below"
    const val REVIEW_MORE_ABOVE: String = "Show more above"

    /** On a file more lines were opened in. */
    const val REVIEW_ONLY_CHANGES: String = "Show only the changes"
    const val REVIEW_WHOLE_FILE: String = "Open the whole file"
    const val REVIEW_MARK_READ: String = "Mark as read"
    const val REVIEW_MARK_UNREAD: String = "Mark as unread"

    /** `"2 of 9 read"`. */
    fun reviewRead(header: ReviewHeader): String = "${header.read} of ${header.files} read"

    /** `"9 files since main"`, `"2 files uncommitted"`: what the map of the changes is of. */
    fun reviewMap(header: ReviewHeader): String =
        "${files(header.files.toInt())} ${reviewAgainst(header).replaceFirstChar(Char::lowercase)}"

    const val REVIEW_MAP: String = "Changes"
    const val REVIEW_SEARCH: String = "Search the changes"
    const val REVIEW_NOTHING_FOUND: String = "Nothing in this change matches."
    const val REVIEW_FOUND_FILES: String = "Files"
    const val REVIEW_FOUND_DEFINITIONS: String = "Functions and types"
    const val REVIEW_FOUND_LINES: String = "In the changes"

    const val REVIEW_COMMENT: String = "Comment"

    /** From a page holding drafts to the message that sends them. */
    const val REVIEW_WRITE_MESSAGE: String = "Write Message"

    /** A selection nothing can be written on: across files, or with no line. */
    const val REVIEW_ONE_FILE: String = "Select lines in one file"

    /** Under a renamed file's path. */
    fun reviewRenamedFrom(old: String): String = "Renamed from $old"

    /** Under a file listed only for the comments on it. */
    const val REVIEW_OUTSIDE_CHANGE: String = "No longer part of the change"

    /** Under a file that changed since the last round was sent. */
    const val REVIEW_CHANGED_SINCE_LAST: String = "Changed since your last review"

    /** A sent review's round, as its sheet is titled: `"Round 2"`. */
    fun reviewRound(number: Int): String = "Round $number"

    /** Above a sent review's text, when the agent's device no longer holds its round. */
    const val REVIEW_ROUND_GONE: String =
        "The agent\u2019s device no longer holds this round, so this is what the agent read."

    /** Above a sent review's text, when the agent's device can't be reached and none of its round was loaded. */
    const val REVIEW_ROUND_UNREACHABLE: String =
        "The agent\u2019s device can\u2019t be reached and none of this round was loaded, so this is what the agent read."

    /** From a sent review's round to the review as it is now. */
    const val REVIEW_OPEN_REVIEW: String = "Open the Review"

    /**
     * What an act on the review came to, when the page does not say it
     * itself: null once done, or when a banner on the page already says why.
     */
    fun reviewNotice(outcome: ReviewOutcome?): String? = when (outcome) {
        ReviewOutcome.Done, ReviewOutcome.Unavailable -> null
        ReviewOutcome.Unreachable -> "This agent\u2019s device can\u2019t be reached, so nothing changed."
        ReviewOutcome.NotConfirmed ->
            "The connection dropped before the agent\u2019s device answered. The page shows what it says next."
        is ReviewOutcome.Failed -> outcome.v1
        null -> "This chat is closed."
    }

    // Around the composer

    /** `"2 in background"`: the dock's row for what still runs after a turn. */
    fun inBackground(count: Int): String = "$count in background"

    /**
     * `"Usage limit reached · resets 11:24 PM"`: why the last turn stopped,
     * as the agent's row on the fleet says it.
     */
    fun limitReached(
        limit: LimitReached,
        now: Instant = Instant.now(),
        zone: ZoneId = ZoneId.systemDefault(),
        locale: Locale = Locale.getDefault(),
    ): String = PushWords.body(Said.UsageLimit(limit.resetsAtMs), now = now, zone = zone, locale = locale)

    // The dock

    /**
     * The task the dock's head names: the one in progress, else the next to
     * do, else the last one done.
     */
    fun headTask(tasks: TasksView): String {
        val pick = tasks.entries.firstOrNull { it.mark == TaskMark.CURRENT }
            ?: tasks.entries.firstOrNull { it.mark == TaskMark.TODO }
            ?: tasks.entries.lastOrNull()
        return pick?.subject ?: tasks.current
    }

    /** The dock's head when the agent started others but keeps no list. */
    fun started(count: Int): String =
        if (count == 1) "Started 1 agent" else "Started $count agents"

    /**
     * A started agent's state under its name: how it ended once it has,
     * else its host when that is out of reach, else what it is doing.
     */
    fun childState(card: FleetCard): String {
        if (card.attention != Attention.EXITED) {
            when (card.hostReach) {
                is Reach.Online -> Unit
                Reach.Away -> return "${card.host} away"
                is Reach.Offline -> return "${card.host} offline"
            }
        }
        return when (card.attention) {
            Attention.NEEDS_YOU -> "needs you"
            Attention.WORKING -> "working"
            Attention.STARTING -> "starting"
            Attention.IDLE -> "idle"
            Attention.EXITED -> when (val cause = card.exitCause ?: ExitCause.Ended) {
                ExitCause.Finished -> "finished"
                ExitCause.Ended -> "stopped"
                is ExitCause.Failed -> cause.v1
            }
        }
    }

    /**
     * What settling an agent cuts short, mapped 1:1 from Rust's closed
     * [SettleCuts] enum to whole localized sentences (zero `" and "` glue).
     */
    fun closeCuts(name: String, warning: SettleWarning): String? =
        warning.cutsSummary?.let { closeCuts(name = name, cuts = it) }

    /** Formats one [SettleCuts] combination as a whole sentence. */
    fun closeCuts(name: String, cuts: SettleCuts): String = when (cuts) {
        SettleCuts.Working -> "$name is working."
        is SettleCuts.WorkingAndJobs ->
            if (cuts.jobs == 1u) {
                "$name is working and has 1 background job."
            } else {
                "$name is working and has ${cuts.jobs} background jobs."
            }
        is SettleCuts.WorkingAndSubagents ->
            if (cuts.subagents == 1u) {
                "$name is working and has 1 subagent."
            } else {
                "$name is working and has ${cuts.subagents} subagents."
            }
        is SettleCuts.WorkingAndBoth -> when {
            cuts.jobs == 1u && cuts.subagents == 1u ->
                "$name is working and has 1 background job and 1 subagent."
            cuts.jobs == 1u ->
                "$name is working and has 1 background job and ${cuts.subagents} subagents."
            cuts.subagents == 1u ->
                "$name is working and has ${cuts.jobs} background jobs and 1 subagent."
            else ->
                "$name is working and has ${cuts.jobs} background jobs and ${cuts.subagents} subagents."
        }
        SettleCuts.NeedsYou -> "$name needs you mid-turn."
        is SettleCuts.NeedsYouAndJobs ->
            if (cuts.jobs == 1u) {
                "$name needs you mid-turn and has 1 background job."
            } else {
                "$name needs you mid-turn and has ${cuts.jobs} background jobs."
            }
        is SettleCuts.NeedsYouAndSubagents ->
            if (cuts.subagents == 1u) {
                "$name needs you mid-turn and has 1 subagent."
            } else {
                "$name needs you mid-turn and has ${cuts.subagents} subagents."
            }
        is SettleCuts.NeedsYouAndBoth -> when {
            cuts.jobs == 1u && cuts.subagents == 1u ->
                "$name needs you mid-turn and has 1 background job and 1 subagent."
            cuts.jobs == 1u ->
                "$name needs you mid-turn and has 1 background job and ${cuts.subagents} subagents."
            cuts.subagents == 1u ->
                "$name needs you mid-turn and has ${cuts.jobs} background jobs and 1 subagent."
            else ->
                "$name needs you mid-turn and has ${cuts.jobs} background jobs and ${cuts.subagents} subagents."
        }
        is SettleCuts.Jobs ->
            if (cuts.jobs == 1u) {
                "$name has 1 background job."
            } else {
                "$name has ${cuts.jobs} background jobs."
            }
        is SettleCuts.Subagents ->
            if (cuts.subagents == 1u) {
                "$name has 1 subagent."
            } else {
                "$name has ${cuts.subagents} subagents."
            }
        is SettleCuts.JobsAndSubagents -> when {
            cuts.jobs == 1u && cuts.subagents == 1u ->
                "$name has 1 background job and 1 subagent."
            cuts.jobs == 1u ->
                "$name has 1 background job and ${cuts.subagents} subagents."
            cuts.subagents == 1u ->
                "$name has ${cuts.jobs} background jobs and 1 subagent."
            else ->
                "$name has ${cuts.jobs} background jobs and ${cuts.subagents} subagents."
        }
    }

    /**
     * What settling an agent cuts short, as the settle confirm says it:
     * `"desk-1 is working and has 2 background jobs and 1 subagent."` Null when
     * settling cuts nothing under way, so it settles without asking.
     */
    fun closeCuts(name: String, phase: PhaseView?, jobs: Int, subAgents: Int): String? {
        val turn = when (phase) {
            PhaseView.Working -> Turn.Working
            PhaseView.NeedsYou -> Turn.NeedsYou
            else -> Turn.None
        }
        return closeCuts(name = name, turn = turn, jobs = jobs, subAgents = subAgents)
    }

    /** The same, from what a fleet row knows of the agent. */
    fun closeCuts(name: String, attention: Attention, jobs: Int, subAgents: Int): String? {
        val turn = when (attention) {
            Attention.WORKING -> Turn.Working
            Attention.NEEDS_YOU -> Turn.NeedsYou
            else -> Turn.None
        }
        return closeCuts(name = name, turn = turn, jobs = jobs, subAgents = subAgents)
    }

    private enum class Turn { Working, NeedsYou, None }

    private fun closeCuts(name: String, turn: Turn, jobs: Int, subAgents: Int): String? {
        val uJobs = jobs.toUInt()
        val uSubAgents = subAgents.toUInt()
        val cuts = when (turn) {
            Turn.Working -> when {
                jobs > 0 && subAgents > 0 -> SettleCuts.WorkingAndBoth(jobs = uJobs, subagents = uSubAgents)
                jobs > 0 -> SettleCuts.WorkingAndJobs(jobs = uJobs)
                subAgents > 0 -> SettleCuts.WorkingAndSubagents(subagents = uSubAgents)
                else -> SettleCuts.Working
            }
            Turn.NeedsYou -> when {
                jobs > 0 && subAgents > 0 -> SettleCuts.NeedsYouAndBoth(jobs = uJobs, subagents = uSubAgents)
                jobs > 0 -> SettleCuts.NeedsYouAndJobs(jobs = uJobs)
                subAgents > 0 -> SettleCuts.NeedsYouAndSubagents(subagents = uSubAgents)
                else -> SettleCuts.NeedsYou
            }
            Turn.None -> when {
                jobs > 0 && subAgents > 0 -> SettleCuts.JobsAndSubagents(jobs = uJobs, subagents = uSubAgents)
                jobs > 0 -> SettleCuts.Jobs(jobs = uJobs)
                subAgents > 0 -> SettleCuts.Subagents(subagents = uSubAgents)
                else -> return null
            }
        }
        return closeCuts(name = name, cuts = cuts)
    }

    /** Formats Rust's pre-resolved [AgentExit] badge (`Failed > Settled > Finished > Stopped`). */
    fun exited(exit: AgentExit): String = when (exit) {
        is AgentExit.Failed -> exit.detail?.replaceFirstChar { it.titlecase(Locale.ROOT) } ?: "Ended"
        AgentExit.Settled -> "Settled"
        AgentExit.Finished -> "Finished"
        AgentExit.Stopped -> "Stopped"
    }

    /**
     * The exited agent's head in the composer. An agent the person settled is
     * said to be settled; why it failed outranks both, in words that name
     * what ended it ("Claude exited: exit code 1"), since nobody stopped it.
     */
    fun exited(cause: ExitCause, settled: Boolean = false): String {
        val exit = when (cause) {
            is ExitCause.Failed -> AgentExit.Failed(detail = cause.v1)
            else -> when {
                settled -> AgentExit.Settled
                cause == ExitCause.Finished -> AgentExit.Finished
                else -> AgentExit.Stopped
            }
        }
        return exited(exit)
    }

    // Settings

    /**
     * When a limit resets: the time of day when it is within the day, else
     * the abbreviated weekday.
     */
    fun resets(
        atMs: Long,
        now: Instant = Instant.now(),
        zone: ZoneId = ZoneId.systemDefault(),
        locale: Locale = Locale.getDefault(),
    ): String = PushWords.resets(Instant.ofEpochMilli(atMs), now = now, zone = zone, locale = locale)

    // The overview

    /** `"5 files changed"`. */
    fun filesChanged(count: Int): String = if (count == 1) "1 file changed" else "$count files changed"

    /**
     * Where an agent works, under its branch's name: `"from main · amux on
     * Studio"`, leaving out what is not known.
     */
    fun workplace(base: String?, place: String, device: String): String {
        val on = PlaceNames.host(device)
        val at = when {
            place.isNotEmpty() && on.isNotEmpty() -> "$place on $on"
            on.isNotEmpty() -> "On $on"
            else -> place
        }
        if (base.isNullOrEmpty()) return at
        return if (at.isEmpty()) "from $base" else "from $base · $at"
    }

    /** A task's mark, said. */
    fun taskMark(mark: TaskMark): String = when (mark) {
        TaskMark.DONE -> "Done"
        TaskMark.CURRENT -> "Under way"
        TaskMark.TODO -> "To do"
    }

    /** A file's counts with a zero side left out: `"+20"`, `"−12"`, `"+25 −8"`. */
    fun counts(added: Int, removed: Int): String =
        listOfNotNull(
            if (added > 0) "+$added" else null,
            if (removed > 0) "\u2212$removed" else null,
        ).joinToString(" ")

    /** The question before one background job is stopped: `"Stop cargo test?"`. */
    fun stopJob(job: JobRow): String = stopJob(job.command)

    /** The question that stops a job, by the words it runs. */
    fun stopJob(command: String): String = "Stop ${firstLine(command)}?"

    /** What stopping one background job leaves alone. */
    const val STOP_JOB_LEAVES: String = "The agent keeps running."

    /** What stopping a subagent from its own chat leaves alone. */
    const val STOP_SUBAGENT_LEAVES: String = "The agent that started it carries on without it."

    /** A background job asked to stop that has not yet ended. */
    const val STOPPING_JOB: String = "Stopping\u2026"

    /** How long a background job has run: `"40s"`, `"14m"`. */
    fun ran(sinceMs: Long, now: Instant = Instant.now()): String =
        Elapsed.spelled(maxOf(0L, now.toEpochMilli() - sinceMs) / 1_000.0)

    /** A tool server that failed: `"github needs sign-in"`. */
    fun failed(server: ServerView): String =
        if (server.needsAuth) "${server.name} needs sign-in" else "${server.name} failed to start"

    /**
     * The model chip's words, from the controls the view sums up. Null when
     * nothing is reported.
     */
    fun chip(controls: ControlsSummary): ControlsChip? {
        val unusual = listOfNotNull(
            controls.permission?.let(::permission),
            controls.mode?.let(::mode),
        )
        val model = controls.model ?: ""
        val detail = controls.effort?.let(::effort) ?: ""
        if (model.isEmpty() && detail.isEmpty() && unusual.isEmpty()) return null
        return ControlsChip(model = model, detail = detail, unusual = unusual)
    }

    /**
     * An effort as a name beside the model's: "High", "XHigh". Providers list
     * them in lower case, with no name of their own to show.
     */
    fun effort(value: String): String =
        if (value == "xhigh") "XHigh" else value.replaceFirstChar { it.uppercaseChar() }

    /** A permission by the name the view gives it; unmatched Codex settings read Custom. */
    fun permission(choice: PermissionChoice): String =
        if (choice.custom) "Custom" else choice.displayName

    /** What the catalogue says of a permission beyond its name. */
    fun permissionDetail(choice: PermissionChoice): String = when {
        choice.unlisted -> "Reported by the agent"
        choice.neverAsks -> "Acts without asking"
        !choice.settable -> "Can\u2019t be picked from here"
        else -> ""
    }

    /** A mode by the name the view gives it. */
    fun mode(choice: ModeChoice): String = choice.displayName

    /** The permissions card's heading, by the agent's kind. */
    /** The settings sheet's permissions heading, naming the agent's program as its host names it. */
    fun permissionsHeading(provider: String?): String =
        if (provider.isNullOrEmpty()) "PERMISSIONS" else "${provider.uppercase()} PERMISSIONS"

    /** A command as TalkBack speaks it: its name, then where it comes from. */
    fun command(command: CommandView): String =
        if (command.source.isEmpty()) command.name else "${command.name}, from ${command.source}"

    /**
     * The answer to a new agent's start was lost: what its chat says above
     * the composer, and that it goes on by itself if the agent did start.
     */
    const val START_UNKNOWN: String = "It isn’t known whether the agent started"

    fun startUnknownDetail(host: String): String =
        "The connection dropped before $host answered. If it did start, this chat carries on."

    /** Who must be signed in again, for the card that stands in the composer's place. */
    fun needsSignIn(provider: String): String = "$provider needs you to sign in"

    /**
     * Where and how to sign in again: on the agent's own host, since that is
     * where the program keeps its credential, in the program's own words for
     * what to do ("Run codex login."), which the host gives as plain text and
     * which are shown as given.
     */
    fun signInSteps(hint: String, host: String): String {
        val steps = signInHint(hint)
        return if (steps.isEmpty()) "Sign it in on $host." else "$steps on $host."
    }

    /** The same steps after a sentence that has already named the host, so the host isn't said twice. */
    fun signInStepsThere(hint: String): String {
        val steps = signInHint(hint)
        return if (steps.isEmpty()) "Sign it in there." else "$steps there."
    }

    /**
     * The program's own words for signing in, as a sentence's start with no
     * stop, where the device goes without saying; empty when it gave none.
     */
    fun signInHint(hint: String): String = hint.trim().trimEnd('.')

    fun signIn(view: SignInView): String {
        val head = if (view.state == SignInState.FAILED) "Sign-in failed" else "Signed out"
        return if (view.account.isEmpty()) head else "$head · ${view.account}"
    }

    // The card

    /** What the card says it wants. */
    fun headline(card: AskCard): String = when (val body = card.body) {
        is AskBody.Command -> "Wants to run a command"
        is AskBody.Edit -> when {
            body.files > 1u -> "Wants to edit ${body.files} files"
            body.created == true -> "Wants to create a file"
            body.created == null -> "Wants to write a file"
            else -> "Wants to edit a file"
        }
        is AskBody.Tool ->
            if (body.server.isEmpty()) {
                "Wants to use ${body.tool}"
            } else {
                "Wants to use ${body.server} · ${body.tool}"
            }
        is AskBody.Question ->
            if (body.v1.size > 1) "${body.v1.size} questions" else "Question"
        is AskBody.Plan -> "Plan ready"
        is AskBody.Form -> "${body.server} needs details"
        is AskBody.Link -> "${body.server} wants you to open a link"
        is AskBody.Access -> "Wants more access"
        AskBody.Unknown -> "Can\u2019t answer this here"
    }

    fun scope(scope: Scope): String = when (scope) {
        Scope.Session -> "this session"
        Scope.Project -> "in this project"
        Scope.ProjectShared -> "in this project, for everyone"
        Scope.User -> "in every project"
        is Scope.Other -> scope.v1
    }

    /** A choice in words: what happens, never rule syntax. */
    fun choice(choice: Choice): String {
        val label = outcome(choice.outcome)
        return if (choice.takesNote) "$label\u2026" else label
    }

    /** What an answer does, in words. */
    fun outcome(outcome: ChoiceOutcome): String =
        when (outcome) {
            ChoiceOutcome.AllowOnce -> "Allow once"
            is ChoiceOutcome.AllowAlways -> when {
                outcome.subjects.isNotEmpty() ->
                    "Always allow ${outcome.subjects.joinToString(", ")} ${scope(outcome.scope)}"
                outcome.directories.isNotEmpty() ->
                    "Allow access to ${outcome.directories.joinToString(", ")} ${scope(outcome.scope)}"
                outcome.mode.isNotEmpty() ->
                    "Switch to ${outcome.modeName.ifEmpty { outcome.mode }}"
                else ->
                    "Always allow ${scope(outcome.scope)}"
            }
            ChoiceOutcome.AllowForSession -> "Allow for this session"
            is ChoiceOutcome.AllowSimilar ->
                "Allow commands starting with ${outcome.prefix.joinToString(" ")}"
            is ChoiceOutcome.AllowNetwork ->
                if (outcome.hosts.isEmpty()) {
                    "Allow network access"
                } else {
                    "Allow network access to ${outcome.hosts.joinToString(", ")}"
                }
            ChoiceOutcome.Deny -> "Deny"
            ChoiceOutcome.DenyAndStop -> "Deny and stop"
            is ChoiceOutcome.ApprovePlan ->
                if (outcome.mode.isEmpty()) {
                    "Approve"
                } else {
                    "Approve and switch to ${outcome.modeName.ifEmpty { outcome.mode }}"
                }
            ChoiceOutcome.SendBack -> "Send back"
            ChoiceOutcome.Submit -> "Submit"
            ChoiceOutcome.Decline -> "Decline"
            ChoiceOutcome.OpenLink -> "I\u2019m done"
            ChoiceOutcome.GrantForTurn -> "Grant for this turn"
            ChoiceOutcome.GrantForSession -> "Grant for this session"
            // The agent's own words for what it keeps deciding itself.
            is ChoiceOutcome.Offered -> outcome.name
        }

    /** A plan approval's switch as the plan card's toggle names it. */
    fun planSwitch(choice: Choice): String {
        val outcome = choice.outcome as? ChoiceOutcome.ApprovePlan ?: return ""
        return "Switch to ${outcome.modeName.ifEmpty { outcome.mode }}"
    }

    /** A choice on a button: the likely allow reads `"Allow"` beside `"Deny"`. */
    fun button(choice: Choice): String = when (choice.outcome) {
        ChoiceOutcome.AllowOnce -> "Allow"
        ChoiceOutcome.Deny -> "Deny"
        else -> choice(choice)
    }

    /** An offered scope as a row: what it allows, and under it how far it reaches. */
    fun scopeRow(choice: Choice): ScopeRow = when (val outcome = choice.outcome) {
        is ChoiceOutcome.AllowAlways -> when {
            outcome.subjects.isNotEmpty() ->
                ScopeRow("Always allow ${outcome.subjects.joinToString(", ")}", reach(outcome.scope))
            outcome.directories.isNotEmpty() ->
                ScopeRow(
                    if (outcome.scope == Scope.Session) {
                        "Allow access for this session"
                    } else {
                        "Always allow access"
                    },
                    "in ${outcome.directories.joinToString(", ")}",
                )
            outcome.mode.isNotEmpty() ->
                ScopeRow("Switch to ${outcome.modeName.ifEmpty { outcome.mode }}", reach(outcome.scope))
            else ->
                ScopeRow("Always allow", reach(outcome.scope))
        }
        is ChoiceOutcome.AllowSimilar ->
            ScopeRow("Allow similar commands", "Starting with ${outcome.prefix.joinToString(" ")}")
        is ChoiceOutcome.AllowNetwork ->
            ScopeRow(
                "Allow network access",
                if (outcome.hosts.isEmpty()) null else "To ${outcome.hosts.joinToString(", ")}",
            )
        else -> ScopeRow(choice(choice), null)
    }

    /** How far a scope reaches, under its row. */
    fun reach(scope: Scope): String = when (scope) {
        Scope.Session -> "For this session"
        Scope.Project -> "In this project, from now on"
        Scope.ProjectShared -> "In this project, for everyone"
        Scope.User -> "In every project, from now on"
        is Scope.Other -> scope.v1
    }

    /** `"1 of 3"` when asks are queued. */
    fun position(card: AskCard): String? =
        if (card.count > 1u) "${card.position} of ${card.count}" else null

    private fun formatNumber(value: Double): String {
        if (!value.isFinite()) return value.toString()
        val asLong = value.toLong()
        if (asLong.toDouble() == value) return asLong.toString()
        return BigDecimal.valueOf(value).stripTrailingZeros().toPlainString()
    }
}

/** When what the notice says began. */
val ActivityNotice.since: Long
    get() = when (this) {
        is ActivityNotice.Working -> sinceMs
        is ActivityNotice.Thinking -> sinceMs
        is ActivityNotice.Running -> sinceMs
        is ActivityNotice.SubagentsWorking -> sinceMs
        is ActivityNotice.SubagentsWaiting -> sinceMs
        is ActivityNotice.BackgroundJobs -> sinceMs
        is ActivityNotice.Compacting -> sinceMs
        is ActivityNotice.SafetyCheck -> sinceMs
        is ActivityNotice.Retrying -> sinceMs
    }
