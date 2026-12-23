import AmuxPush
import AmuxValues
import Foundation

/// How the phone words the chat's typed facts. The rows, the card and the
/// overview arrive as values; every sentence a person reads about them is
/// written here, so each can be read and tested apart from any view.
public enum ChatWords {
    // MARK: - Numbers

    /// Why a typed agent name will not do.
    public static func nameProblem(_ problem: AgentNameProblem) -> String {
        switch problem {
        case .empty: String(localized: "A name cannot be empty")
        case .tooLong: String(localized: "A name is at most 64 characters")
        case .characters: String(localized: "A name is lowercase letters, digits and hyphens, starting with a letter or digit")
        }
    }

    /// What is wrong with a form field's value, under the field.
    public static func fieldProblem(_ problem: FieldProblem) -> String {
        switch problem {
        case .required: String(localized: "Required")
        case .notANumber: String(localized: "Enter a number")
        case .notWholeNumber: String(localized: "Enter a whole number")
        case .belowMinimum(let minimum): String(localized: "At least \(minimum.formatted())")
        case .aboveMaximum(let maximum): String(localized: "At most \(maximum.formatted())")
        case .tooShort(let length):
            length == 1
                ? String(localized: "At least 1 character") : String(localized: "At least \(length) characters")
        case .tooLong(let length):
            length == 1
                ? String(localized: "At most 1 character") : String(localized: "At most \(length) characters")
        case .tooFew(let count): String(localized: "Pick at least \(count)")
        case .tooMany(let count): String(localized: "Pick at most \(count)")
        }
    }

    /// "4s", "1m 42s", "2h": whole seconds, rounded up. A tenth of a
    /// second is precision nobody reads a chat for, and rounding up keeps a
    /// turn that ran at all from claiming it took nothing.
    public static func duration(_ ms: Int64) -> String {
        let secs = (max(0, ms) + 999) / 1_000
        if secs < 60 { return "\(secs)s" }
        let mins = secs / 60
        if mins < 60 { return secs % 60 == 0 ? "\(mins)m" : "\(mins)m \(secs % 60)s" }
        return mins % 60 == 0 ? "\(mins / 60)h" : "\(mins / 60)h \(mins % 60)m"
    }

    /// "148k", "1.2M", "812".
    public static func tokens(_ count: UInt64) -> String {
        switch count {
        case ..<1_000: "\(count)"
        case ..<1_000_000: "\(count / 1_000)k"
        default: String(format: "%.1fM", Double(count) / 1_000_000)
        }
    }

    /// "12 KB", "3.4 MB", "900 B".
    public static func bytes(_ size: UInt64) -> String {
        switch size {
        case ..<1_024: "\(size) B"
        case ..<1_048_576: "\(size / 1_024) KB"
        default: String(format: "%.1f MB", Double(size) / 1_048_576)
        }
    }

    public static func plural(_ count: UInt32, _ one: String, _ many: String) -> String {
        count == 1 ? one : many
    }

    // MARK: - Rows

    /// Formats Rust-ordered `RunClause`s into a localized run summary.
    public static func run(clauses: [RunClause]) -> String {
        let parts = clauses.map(runClause)
        let words = parts.joined(separator: ", ")
        return words.prefix(1).uppercased() + words.dropFirst()
    }

    private static func runClause(_ clause: RunClause) -> String {
        switch (clause.kind, clause.count) {
        case (.reads, .uncounted): String(localized: "read files")
        case (.reads, .atLeast(let n)): String(localized: "read \(n)+ files")
        case (.reads, .exact(1)): String(localized: "read 1 file")
        case (.reads, .exact(let n)): String(localized: "read \(n) files")
        case (.edits, .uncounted): String(localized: "edited files")
        case (.edits, .atLeast(let n)): String(localized: "edited \(n)+ files")
        case (.edits, .exact(1)): String(localized: "edited 1 file")
        case (.edits, .exact(let n)): String(localized: "edited \(n) files")
        case (.commands, .uncounted): String(localized: "ran commands")
        case (.commands, .atLeast(let n)): String(localized: "ran \(n)+ commands")
        case (.commands, .exact(1)): String(localized: "ran 1 command")
        case (.commands, .exact(let n)): String(localized: "ran \(n) commands")
        case (.searches, .uncounted): String(localized: "searched")
        case (.searches, .atLeast(let n)): String(localized: "searched \(n)+ times")
        case (.searches, .exact(1)): String(localized: "searched once")
        case (.searches, .exact(let n)): String(localized: "searched \(n) times")
        case (.lists, .uncounted): String(localized: "listed folders")
        case (.lists, .atLeast(let n)): String(localized: "listed \(n)+ folders")
        case (.lists, .exact(1)): String(localized: "listed 1 folder")
        case (.lists, .exact(let n)): String(localized: "listed \(n) folders")
        case (.fetches, .uncounted): String(localized: "fetched pages")
        case (.fetches, .atLeast(let n)): String(localized: "fetched \(n)+ pages")
        case (.fetches, .exact(1)): String(localized: "fetched 1 page")
        case (.fetches, .exact(let n)): String(localized: "fetched \(n) pages")
        case (.otherTools, .uncounted): String(localized: "used tools")
        case (.otherTools, .atLeast(let n)): String(localized: "used \(n)+ tools")
        case (.otherTools, .exact(1)): String(localized: "used 1 tool")
        case (.otherTools, .exact(let n)): String(localized: "used \(n) tools")
        case (.subagents, .uncounted): String(localized: "started subagents")
        case (.subagents, .atLeast(let n)): String(localized: "started \(n)+ subagents")
        case (.subagents, .exact(1)): String(localized: "started 1 subagent")
        case (.subagents, .exact(let n)): String(localized: "started \(n) subagents")
        case (.denied, .uncounted): String(localized: "denied steps")
        case (.denied, .atLeast(let n)): String(localized: "denied \(n)+ steps")
        case (.denied, .exact(1)): String(localized: "denied 1 step")
        case (.denied, .exact(let n)): String(localized: "denied \(n) steps")
        case (.steps, .uncounted): String(localized: "took steps")
        case (.steps, .atLeast(let n)): String(localized: "took \(n)+ steps")
        case (.steps, .exact(1)): String(localized: "took 1 step")
        case (.steps, .exact(let n)): String(localized: "took \(n) steps")
        }
    }

    /// "Read 3 files, edited 2 files, ran 4 commands": fallback for callers
    /// that hold a `Run` and `RunCounts` directly without pre-computed clauses.
    public static func run(_ run: Run, counts: RunCounts?) -> String {
        let counts = counts ?? RunCounts(
            commands: 0, edits: 0, reads: 0, searches: 0, lists: 0, fetches: 0, subagents: 0, other: 0,
            denied: 0)
        func count(_ n: UInt32) -> RunCount {
            if run.gapBelow { return .uncounted }
            return run.openBelow ? .atLeast(n) : .exact(n)
        }
        let pairs: [(UInt32, RunClauseKind)] = [
            (counts.reads, .reads),
            (counts.edits, .edits),
            (counts.commands, .commands),
            (counts.searches, .searches),
            (counts.lists, .lists),
            (counts.fetches, .fetches),
            (counts.other, .otherTools),
            (counts.subagents, .subagents),
            (counts.denied, .denied),
        ]
        var clauses = pairs.compactMap { n, kind -> RunClause? in
            n > 0 ? RunClause(kind: kind, count: count(n)) : nil
        }
        if clauses.isEmpty && run.steps > 0 {
            clauses.append(RunClause(kind: .steps, count: count(run.steps)))
        }
        return Self.run(clauses: clauses)
    }

    /// What the agent said a command is for, as it wrote it; nil when it
    /// said nothing, as Codex never does.
    public static func described(_ description: String) -> String? {
        let said = firstLine(description).trimmingCharacters(in: .whitespaces)
        return said.isEmpty ? nil : said
    }

    /// "$ cargo test -p store": a command under the words that describe it.
    public static func commandLine(_ command: String) -> String {
        "$ " + firstLine(command)
    }

    /// Where a described command stands, which no verb says: the agent's
    /// words lead its row. A failure says itself in the meta already.
    public static func describedState(_ phase: CallPhase, decided: Bool) -> String? {
        phase == .failed ? nil : state(phase, decided: decided)
    }

    public static func explore(_ verb: ExploreVerb) -> String {
        switch verb {
        case .read: String(localized: "Read")
        case .search: String(localized: "Searched")
        case .list: String(localized: "Listed")
        case .fetch: String(localized: "Fetched")
        case .webSearch: String(localized: "Searched the web")
        }
    }

    /// A call's phase beside it, for a row whose verb does not say it. With
    /// a decision on the row, the decision says what came of asking, so the
    /// phase's word for the same thing is left to it.
    public static func state(_ phase: CallPhase, decided: Bool) -> String? {
        switch phase {
        case .asking, .pending: decided ? nil : String(localized: "waiting")
        case .running: String(localized: "running")
        case .succeeded: nil
        case .failed: String(localized: "failed")
        case .denied: decided ? nil : String(localized: "denied")
        case .cancelled: decided ? nil : String(localized: "cancelled")
        }
    }

    /// A call's verb says what happened to it: asking the person, under way,
    /// refused, cancelled or done.
    public static func verb(
        _ phase: CallPhase, _ row: Row, wants: String, doing: String, done: String
    ) -> String {
        switch phase {
        case .denied: return String(localized: "Denied")
        case .asking: return wants
        case .pending, .running: return doing
        case .cancelled: return String(localized: "Cancelled")
        // A call that went through on a decision says so; its glyph says what it was.
        case .succeeded where row.decision?.outcome == .allowed: return String(localized: "Allowed")
        case .succeeded where row.decision?.outcome == .autoApproved:
            return String(localized: "Auto-approved")
        case .succeeded, .failed: return done
        }
    }

    /// Whether the verb ``verb(_:_:wants:doing:done:)`` gives a call in this
    /// phase already names its decision's outcome.
    public static func verbSays(_ phase: CallPhase, _ outcome: DecisionView) -> Bool {
        switch outcome {
        case .denied: phase == .denied
        case .allowed, .autoApproved: phase == .succeeded
        case .dismissed: false
        }
    }

    /// A permission decision as meta: allowed or denied, its scope and the
    /// note. The outcome word is left off when the verb already says it.
    public static func decision(
        _ decision: Decision, verbSaysIt: Bool = false, note: Bool = true
    ) -> String {
        var parts: [String] = []
        if !verbSaysIt {
            let outcome = switch decision.outcome {
            case .allowed: String(localized: "allowed")
            case .denied: String(localized: "denied")
            case .autoApproved: String(localized: "auto-approved")
            case .dismissed: String(localized: "dismissed")
            }
            parts.append(outcome)
        }
        if let granted = decision.granted { parts.append(grant(granted)) }
        if note, let words = decision.note { parts.append("“\(firstLine(words))”") }
        return parts.joined(separator: " · ")
    }

    /// The row's meta with its decision after it. `verbPhase` is the phase
    /// of a row whose verb comes from ``verb(_:_:wants:doing:done:)``, so the
    /// decision's outcome is left off where that verb says it. A row that
    /// says the person's note on a line of its own leaves it out with
    /// `note: false`.
    public static func meta(
        _ meta: [String], _ row: Row, verbPhase: CallPhase? = nil, note: Bool = true
    ) -> String {
        var kept = meta.filter { !$0.isEmpty }
        if let decision = row.decision {
            let decided = Self.decision(
                decision,
                verbSaysIt: verbPhase.map { verbSays($0, decision.outcome) } ?? false,
                note: note)
            if !decided.isEmpty { kept.append(decided) }
        }
        return kept.joined(separator: " · ")
    }

    public static func answer(_ answer: AnswerView) -> String {
        if answer.hidden { return String(localized: "answered (hidden)") }
        if answer.skipped { return String(localized: "Skipped") }
        var picks = answer.picked
        if let other = answer.other { picks.append("“\(other)”") }
        return picks.joined(separator: ", ")
    }


    public static func resolution(_ resolution: Resolution, answered: String) -> String {
        switch resolution {
        case .open: String(localized: "Asking")
        case .answered: answered
        case .declined: String(localized: "Declined")
        case .cancelled: String(localized: "Cancelled")
        case .replied: String(localized: "Replied instead")
        case .dismissed: String(localized: "Dismissed")
        }
    }

    /// What an allowance granted beyond the one call.
    public static func grant(_ grant: PermissionGrant) -> String {
        switch grant {
        case .claude(let subjects, let directories, _, let modeName, let destination):
            if !subjects.isEmpty {
                String(localized: "always \(subjects.joined(separator: ", ")) \(scope(destination))")
            } else if !directories.isEmpty {
                String(localized: "access to \(directories.joined(separator: ", ")) \(scope(destination))")
            } else if !modeName.isEmpty {
                String(localized: "switched to \(modeName)")
            } else {
                String(localized: "always \(scope(destination))")
            }
        case .session: String(localized: "this session")
        case .always: String(localized: "always, in every project")
        case .commandPrefix(let words):
            String(localized: "commands starting with \(words.joined(separator: " "))")
        case .networkHosts(let hosts):
            hosts.isEmpty
                ? String(localized: "network access")
                : String(localized: "network access to \(hosts.joined(separator: ", "))")
        }
    }

    public static func boundary(_ kind: BoundaryKind, cause: String) -> String {
        let word = switch kind {
        case .started: String(localized: "Started")
        case .cleared: String(localized: "Cleared")
        case .compacted: String(localized: "Compacted")
        case .resumed: String(localized: "Resumed")
        case .forked: String(localized: "Forked")
        case .restarted: String(localized: "Restarted")
        case .exited: String(localized: "Ended")
        case .daemonLost: String(localized: "amux stopped")
        case .unspecified: String(localized: "Session")
        }
        return cause.isEmpty ? word : "\(word) · \(cause)"
    }

    /// "Compacted · 148k → 22k"; "Compacted while idle · 248k → 31k" for one
    /// amux ran while the agent sat idle.
    public static func compaction(
        before: UInt64?, after: UInt64?, automatic: Bool, idle: Bool = false
    ) -> String {
        var words = idle ? String(localized: "Compacted while idle") : String(localized: "Compacted")
        if let before, let after { words += " · \(tokens(before)) → \(tokens(after))" }
        if automatic && !idle { words += " · " + String(localized: "automatic") }
        return words
    }

    /// A finished turn's line, as it ended: "Worked for 1m 31s", "Stopped
    /// after 40s", "Failed after 40s", or "Ended after 3m" when the
    /// provider exited under it or the store closed it.
    public static func turnLine(_ line: TurnLine) -> String {
        guard let ms = line.durationMs else {
            return switch line.outcome {
            case .completed: String(localized: "Worked")
            case .stopped: String(localized: "Stopped")
            case .failed: String(localized: "Failed")
            case .exited, .ended: String(localized: "Ended")
            }
        }
        let took = duration(ms)
        return switch line.outcome {
        case .completed: String(localized: "Worked for \(took)")
        case .stopped: String(localized: "Stopped after \(took)")
        case .failed: String(localized: "Failed after \(took)")
        case .exited, .ended: String(localized: "Ended after \(took)")
        }
    }

    /// What the line says beside its words while the reader's opening of it
    /// is under way or cannot be: its work loading, its device out of
    /// reach, or its work not to be read. Nil otherwise.
    public static func turnLineState(_ line: TurnLine, host: String) -> String? {
        readingState(unreachable: line.unreachable, failed: line.failed, loading: line.loading, host: host)
    }

    /// What a fold of work (a finished turn's line, the running turn's
    /// earlier work) says while opening it is under way or cannot be.
    public static func readingState(unreachable: Bool, failed: Bool, loading: Bool, host: String) -> String? {
        if unreachable { return String(localized: "Can’t reach \(host)") }
        if failed { return String(localized: "Couldn’t load this turn") }
        if loading { return String(localized: "Loading…") }
        return nil
    }

    /// The running turn's work before its newest steps, folded to one line.
    public static var earlierWork: String { String(localized: "Earlier work") }

    /// How a job the agent left in the background ended, as its own row
    /// says when the provider reports it: "Background task finished: Run
    /// the nightly build".
    public static func backgroundTask(_ state: CallPhase, _ description: String) -> String {
        let what = firstLine(description)
        let ended = switch state {
        case .failed: String(localized: "Background task failed")
        case .cancelled, .denied: String(localized: "Background task stopped")
        case .asking, .pending, .running: String(localized: "Background task running")
        case .succeeded: String(localized: "Background task finished")
        }
        return what.isEmpty ? ended : String(localized: "\(ended): \(what)")
    }

    public static func thinking(open: Bool, durationMs: Int64?) -> String {
        if open { return String(localized: "Thinking") }
        guard let durationMs else { return String(localized: "Thought") }
        return String(localized: "Thought for \(duration(durationMs))")
    }

    /// When a message was sent: the clock today, "Yesterday" with it, the
    /// weekday and date before that, with the year when it is not this one.
    public static func sent(_ at: Date, now: Date, calendar: Calendar = .current) -> String {
        let days = calendar.dateComponents(
            [.day], from: calendar.startOfDay(for: at), to: calendar.startOfDay(for: now)).day ?? 0
        var clock = Date.FormatStyle(date: .omitted, time: .shortened)
        clock.timeZone = calendar.timeZone
        if days <= 0 { return at.formatted(clock) }
        if days == 1 { return String(localized: "Yesterday \(at.formatted(clock))") }
        let thisYear = calendar.component(.year, from: at) == calendar.component(.year, from: now)
        var day = Date.FormatStyle.dateTime.day().month(.abbreviated)
        day = thisYear ? day.weekday(.abbreviated) : day.year()
        day.timeZone = calendar.timeZone
        return at.formatted(day)
    }

    /// An attachment as its chip names it, from the reference alone.
    public static func chip(_ view: AttachmentView) -> String {
        let (name, detail) = chipParts(view)
        return detail.isEmpty ? name : name + " · " + detail
    }

    /// A chip's name and what it measures, apart: at a large text size the
    /// name wraps and the size goes under it, and neither cuts the other.
    public static func chipParts(_ view: AttachmentView) -> (name: String, detail: String) {
        switch view {
        case .image(let blob), .video(let blob), .file(let blob):
            return (blob.name, bytes(blob.size))
        case .text(let name, let lines, _):
            let title = name.isEmpty || isPastedName(name) ? String(localized: "Pasted text") : name
            return (title, lines == 1 ? String(localized: "1 line") : String(localized: "\(lines) lines"))
        case .sentReview(let comments, _, _):
            return (
                String(localized: "Review"),
                comments == 1 ? String(localized: "1 comment") : String(localized: "\(comments) comments")
            )
        case .page(let title, let comments, _):
            return (
                title,
                comments == 1 ? String(localized: "1 comment") : String(localized: "\(comments) comments")
            )
        case .terminal(let card):
            return (card.command.isEmpty ? card.name : "$ " + card.command, TerminalWords.outcome(card))
        case .empty:
            return (String(localized: "Attachment"), "")
        }
    }

    private static func isPastedName(_ name: String) -> Bool {
        guard name.hasPrefix("pasted-") else { return false }
        let suffix = name.dropFirst("pasted-".count)
        return !suffix.isEmpty && suffix.allSatisfy(\.isASCII) && suffix.allSatisfy(\.isNumber)
    }

    public static func chipGlyph(_ view: AttachmentView) -> AmuxIcon {
        switch view {
        case .image: .image
        case .video: .play
        case .file: .file
        case .text: .fileText
        case .sentReview: .messageSquareText
        case .page: .globe
        case .terminal: .terminal
        case .empty: .paperclip
        }
    }

    /// What Codex's automatic reviewer did, as the row's verb; a status this
    /// build does not know in Codex's own word.
    public static func autoReview(_ status: ReviewStatus, _ word: String) -> String {
        switch status {
        case .approved: String(localized: "Auto-approved")
        case .denied: String(localized: "Auto-denied")
        case .inProgress: String(localized: "Auto-reviewing")
        case .timeout: String(localized: "Auto-review timed out")
        case .abort: String(localized: "Auto-review stopped")
        case .unspecified: String(localized: "Auto-reviewed \(word)")
        }
    }

    public static func firstLine(_ text: String) -> String {
        String(text.split(separator: "\n", maxSplits: 1, omittingEmptySubsequences: false)
            .first ?? "")
    }

    public static func text(of parts: [ProsePart]) -> String {
        text(of: parts.map(\.segment))
    }

    /// Its words on one line, for a row that has only one.
    public static func line(of parts: [ProsePart]) -> String {
        line(of: parts.map(\.segment))
    }

    public static func line(of segments: [Segment]) -> String {
        text(of: segments).split(whereSeparator: \.isWhitespace).joined(separator: " ")
    }

    public static func spoken(of parts: [ProsePart]) -> String {
        spoken(of: parts.map(\.segment))
    }

    /// What an agent's notice says: its own title, else its words' first
    /// line, else what cut the turn short; and what is left of its words.
    public static func notice(
        _ reason: NoticeReason, title: String, text: String
    ) -> (subject: String, rest: String) {
        if !title.isEmpty {
            return (title, text.trimmingCharacters(in: .whitespacesAndNewlines))
        }
        if text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            let said = switch reason {
            case .agent: ""
            case .refusal: String(localized: "The model refused to go on")
            case .maxTokens: String(localized: "The turn reached the model’s token limit")
            case .maxTurnRequests: String(localized: "The turn reached its limit on model requests")
            }
            return (said, "")
        }
        let parts = text.split(separator: "\n", maxSplits: 1, omittingEmptySubsequences: false)
        let rest = parts.count > 1 ? String(parts[1]) : ""
        return (String(parts[0]), rest.trimmingCharacters(in: .whitespacesAndNewlines))
    }

    /// Where an agent that cannot be resumed has its composer: its program
    /// cannot reopen the conversation, so nothing more goes to it. Named by
    /// its provider, as the terminal names it.
    public static func endedForGood(provider: String) -> String {
        String(localized: "Ended · \(provider) can’t reopen this conversation")
    }

    /// What settling an agent that cannot be resumed does, said before it
    /// is done: its program cannot reopen the conversation, so settling
    /// ends it for good rather than putting it aside.
    public static func settleEndsForGood(provider: String) -> String {
        String(localized: "\(provider) can’t reopen this conversation, so settling ends it for good.")
    }

    public static func text(of segments: [Segment]) -> String {
        segments.map { segment in
            switch segment {
            case .text(let text): text
            case .attachment(let view): "[\(chip(view))]"
            }
        }.joined()
    }

    /// Segments as a sentence to hear: the words, and each chip by its
    /// name, in order, a pause between.
    public static func spoken(of segments: [Segment]) -> String {
        segments.compactMap { segment -> String? in
            let said = switch segment {
            case .text(let text): text.trimmingCharacters(in: .whitespacesAndNewlines)
            case .attachment(let view): chip(view)
            }
            return said.isEmpty ? nil : said
        }.joined(separator: ", ")
    }

    // MARK: - The activity line

    /// How long `activity` has been at it at `date`. The activity carries
    /// only when it began, so this device's clock does the counting; with
    /// no start there is no time to show.
    public static func elapsedMs(_ activity: Activity, at date: Date) -> Int64 {
        guard activity.sinceMs > 0 else { return 0 }
        return max(0, Int64(date.timeIntervalSince1970 * 1_000) - activity.sinceMs)
    }

    /// "Running cargo test · 12s", as one sentence to hear. `subject` names
    /// the call a Running line points at, when the chat holds it.
    /// `subagents` is how the chat's live subagents stand (see
    /// `activityParts`).
    public static func activity(
        _ kind: ActivityKind, elapsedMs: Int64, subject: String?, sinceMs: Int64 = 0,
        subagents: GroupState? = nil
    ) -> String {
        let parts = activityParts(
            kind, elapsedMs: elapsedMs, subject: subject, sinceMs: sinceMs, subagents: subagents)
        return [[parts.words, parts.subject].compactMap { $0 }.joined(separator: " "), parts.time]
            .compactMap { $0 }.joined(separator: " · ")
    }

    /// The activity line in its three drawn parts: the words, the subject a
    /// Running line names (set in mono), and the elapsed time at the end.
    /// Only the busy states that last a while are timed. A retry counts down
    /// to its next attempt instead, from `sinceMs`, when the line has one.
    /// While the agent waits on its subagents and one of them waits on the
    /// person, the line says how `subagents` (the chat's live ones) stand,
    /// as their group's row does, rather than that they all work.
    public static func activityParts(
        _ kind: ActivityKind, elapsedMs: Int64, subject: String?, sinceMs: Int64 = 0,
        subagents: GroupState? = nil
    ) -> (words: String, subject: String?, time: String?) {
        let elapsed = duration(elapsedMs / 1_000 * 1_000)
        switch kind {
        case .working: return (String(localized: "Working"), nil, elapsed)
        case .thinking: return (String(localized: "Thinking"), nil, nil)
        case .running:
            let named = subject.flatMap { $0.isEmpty ? nil : $0 }
            return (String(localized: "Running"), named, elapsed)
        case .subagents(let count):
            if let subagents, subagents.needsYou > 0 { return (subagentActivity(subagents), nil, nil) }
            return (count == 1
                ? String(localized: "1 subagent working")
                : String(localized: "\(count) subagents working"), nil, nil)
        case .background(let jobs):
            return (jobs == 1
                ? String(localized: "1 background job running")
                : String(localized: "\(jobs) background jobs running"), nil, nil)
        case .compacting: return (String(localized: "Compacting"), nil, nil)
        case .safetyCheck: return (String(localized: "Running safety checks"), nil, nil)
        case .retrying(let attempt, let most, let retryAt):
            let left = sinceMs > 0 ? (retryAt ?? 0) - sinceMs - elapsedMs : 0
            return (most > 0
                ? String(localized: "Retrying · attempt \(attempt) of \(most)")
                : String(localized: "Retrying · attempt \(attempt)"), nil,
                left > 0 ? String(localized: "in \(duration(left))") : nil)
        }
    }

    /// What the activity line names: the agent's own words, or a command,
    /// path or tool, which are drawn as code.
    public struct Subject: Equatable, Sendable {
        public let text: String
        public let code: Bool

        public init(_ text: String, code: Bool) {
            self.text = text
            self.code = code
        }
    }

    /// What a row names when the activity line points at it. A command the
    /// agent described is named by its description, which is prose, as its
    /// row leads with it; one it did not is named by the command itself.
    public static func subject(of row: Row) -> Subject? {
        switch row.kind {
        case .command(let command, let description, _, _, _, _, _, _):
            described(description).map { Subject($0, code: false) } ?? Subject(firstLine(command), code: true)
        case .explore(_, let subject, _, _): Subject(subject, code: true)
        case .toolCall(let server, let tool, _, _, _): Subject(server.isEmpty ? tool : "\(server) · \(tool)", code: true)
        case .child(_, let name, _, _, _, _): name.isEmpty ? nil : Subject(name, code: false)
        case .fileChange(let files, _): files.first.map { Subject($0.path, code: true) }
        case .subagent(let description, _, _, _, _, _): Subject(firstLine(description), code: false)
        default: nil
        }
    }

    // MARK: - The composer

    /// What the empty field says: "Reply", or why sending waits while the
    /// draft is kept. The agent is named over the chat already, and its
    /// name is often a whole task title.
    /// `limit` is a usage limit reached, said where the next message would
    /// be typed, which is the one place it changes anything.
    /// The device the field is on, which a draft kept while signed out or
    /// untrusted names.
    public enum Device: Sendable {
        case phone
        case mac
    }

    public static func placeholder(
        _ composer: Composer?, host: String, reach: Reach, connecting: Bool = false,
        working: Bool, limit: String? = nil, device: Device = .phone
    ) -> String {
        // A host still being dialled as the app comes forward is not news:
        // the field reads as it will once it answers.
        if connecting, case .waiting(.detached)? = composer { return String(localized: "Reply") }
        switch composer {
        case .send?, nil:
            if let limit { return limit }
            return working
                ? String(localized: "Queue a message")
                : String(localized: "Reply")
        // A stopped agent takes a reply like any other: sending it starts
        // the agent again, and the feed's last row says why it stopped.
        case .resume?:
            return String(localized: "Reply")
        // Not current: nothing sends until the chat is, and the draft stays.
        case .waiting(.catchingUp)?:
            return String(localized: "Catching up · your draft is kept")
        case .waiting(.reconnecting)?:
            return String(localized: "Reconnecting · your draft is kept")
        case .waiting(.detached)?:
            switch reach {
            case .offline(.revoked):
                return device == .mac
                    ? String(localized: "\(host) unpaired this Mac · your draft is kept")
                    : String(localized: "\(host) unpaired this phone · your draft is kept")
            case .offline(.signedOut):
                return device == .mac
                    ? String(localized: "This Mac is signed out · your draft is kept")
                    : String(localized: "This phone is signed out · your draft is kept")
            default:
                return String(localized: "\(host) is out of reach · your draft is kept")
            }
        // A provider subagent's chat, and an agent that cannot be resumed,
        // draw no field to say anything in.
        case .native?, .ended?:
            return ""
        }
    }

    /// The same from the core's own word on what the composer waits for,
    /// where it gives one.
    public static func placeholder(
        _ composer: Composer?, wait: ComposerWait?, host: String, working: Bool, limit: String? = nil,
        device: Device = .phone
    ) -> String {
        let kept = String(localized: "your draft is kept")
        switch wait {
        case nil:
            return placeholder(composer, host: host, reach: .away, working: working, limit: limit, device: device)
        case .catchingUp?:
            return String(localized: "Catching up · \(kept)")
        case .reconnecting?:
            return String(localized: "Reconnecting · \(kept)")
        case .hostAway(let named, let away)?:
            let host = named ?? host
            switch away {
            case .deviceRevoked:
                return device == .mac
                    ? String(localized: "\(host) unpaired this Mac · \(kept)")
                    : String(localized: "\(host) unpaired this phone · \(kept)")
            case .deviceSignedOut:
                return device == .mac
                    ? String(localized: "This Mac is signed out · \(kept)")
                    : String(localized: "This phone is signed out · \(kept)")
            case .offline, .relayNeedsPro:
                return String(localized: "\(host) is out of reach · \(kept)")
            }
        }
    }

    public static func queued(_ row: QueuedRow) -> String {
        if row.steered { return String(localized: "steered") }
        if let agent = row.fromAgent { return String(localized: "queued from \(agent)") }
        return String(localized: "queued")
    }

    /// What keeps a prompt of this client's on its way: its host while the
    /// link is down, or that it perhaps never arrived. Nil while nothing
    /// does: it reads as sent, and only trouble is worth a word.
    public static func underway(_ underway: Underway, host: String) -> String? {
        switch underway {
        case .sending(waiting: false): nil
        case .sending(waiting: true): String(localized: "waiting for \(host)…")
        case .mayNotHaveArrived: String(localized: "may not have arrived")
        }
    }

    /// Where one file starts in a patch of several: its path, and what
    /// happens to it when that is more than an edit.
    public static func fileHeader(_ file: FileRow) -> String {
        switch file.change {
        case .created: String(localized: "\(file.path) (new file)")
        case .deleted: String(localized: "\(file.path) (deleted)")
        case .moved(let to): String(localized: "\(file.path) → \(to)")
        case .edited, .writing: file.path
        }
    }

    // MARK: - Review

    public static func files(_ count: Int) -> String {
        count == 1 ? String(localized: "1 file") : String(localized: "\(count) files")
    }

    public static func comments(_ count: Int) -> String {
        count == 1 ? String(localized: "1 comment") : String(localized: "\(count) comments")
    }

    /// "4 files, 18 added, 28 removed": the counts as a sentence to hear.
    public static func changes(files: Int, added: UInt32, removed: UInt32) -> String {
        String(localized: "\(Self.files(files)), \(added) added, \(removed) removed")
    }

    /// "1 line", "12 lines".
    public static func lines(_ count: UInt32) -> String {
        count == 1 ? String(localized: "1 line") : String(localized: "\(count) lines")
    }

    public static func commentOn(lines: Int) -> String {
        lines == 1 ? String(localized: "Comment on 1 line") : String(localized: "Comment on \(lines) lines")
    }

    // MARK: - The agent's review

    /// "Review · 3 comments": the composer's chip while the agent's review
    /// holds drafts, which the next send carries.
    public static func reviewChip(_ chip: ReviewChip) -> String {
        String(localized: "Review · \(comments(Int(chip.comments)))")
    }

    /// Beside the chip when the agent changed code after the drafts were
    /// written on it.
    public static let reviewChipMoved = String(localized: "Written on older code")

    /// The chip's ✕ asks this before the drafts go.
    public static func discardDrafts(_ count: UInt32) -> String {
        count == 1
            ? String(localized: "Discard 1 draft?")
            : String(localized: "Discard \(count) drafts?")
    }

    public static let discardDraftsDetail = String(
        localized: "Comments not yet sent are deleted. Sent comments stay.")

    public static let startOverQuestion = String(localized: "Start the review over?")

    public static let startOverDetail = String(
        localized: "Every comment on it is deleted, sent or not, and the next look is a first look. The chat keeps what was sent.")

    public static let deleteCommentQuestion = String(localized: "Delete this comment?")

    public static let deleteCommentDetail = String(localized: "This can’t be undone.")

    /// Over the files of a review that are in no folder, after those that are.
    public static let topFolder = String(localized: "Top folder")

    /// A view's name on the switch between them.
    public static func reviewView(_ view: ReviewView) -> String {
        switch view {
        case .all: String(localized: "All changes")
        case .sinceLast: String(localized: "Since your last review")
        }
    }

    /// What the view shown compares against: "Since main", "Uncommitted",
    /// "Since your last review".
    public static func reviewAgainst(_ header: ReviewHeader) -> String {
        switch header.view {
        case .sinceLast: String(localized: "Since your last review")
        case .all: against(header.baseBranch)
        }
    }

    /// What an agent's changes are counted against: "Since main", or
    /// "Uncommitted" with no base branch.
    private static func against(_ base: String) -> String {
        base.isEmpty ? String(localized: "Uncommitted") : String(localized: "Since \(base)")
    }

    /// "3 files · +12 −4 · 2 drafts · 1 sent": the view's counts and the
    /// review's comments.
    public static func reviewCounts(_ header: ReviewHeader) -> String {
        let lines = "+\(header.added) \u{2212}\(header.removed)"
        var parts = [files(Int(header.files)), lines]
        if header.drafts > 0 {
            parts.append(
                header.drafts == 1
                    ? String(localized: "1 draft") : String(localized: "\(header.drafts) drafts"))
        }
        if header.sent > 0 { parts.append(String(localized: "\(header.sent) sent")) }
        return parts.joined(separator: " · ")
    }

    /// Said above the files.
    public static func reviewBanner(_ banner: ReviewBanner) -> String {
        switch banner {
        case .changedSinceYouStarted:
            String(localized: "Changed since you started. Refreshing moves your drafts to the code as it is now.")
        case .changedSince: String(localized: "The agent changed code since this snapshot.")
        case .movedDrafts(let count):
            count == 1
                ? String(localized: "Refreshing moved 1 draft. If its lines were edited, it is now on its file.")
                : String(localized: "Refreshing moved \(count) drafts. Any whose lines were edited are now on their files.")
        case .mergeUnderway:
            String(localized: "A merge or rebase was under way, so conflicted files hold their markers.")
        case .notARepository: String(localized: "This agent’s folder isn’t a git repository, so it has no review.")
        case .roundGone:
            String(localized: "The round’s snapshot is gone from the agent’s device. Its comments show with the code saved with them.")
        case .snapshotFailed(let message):
            String(localized: "Couldn’t take a snapshot of the working tree: \(message)")
        case .unreachable:
            String(localized: "This agent’s device can’t be reached. What was loaded still reads, but comments can’t be saved until it’s back.")
        }
    }

    /// What a banner offers to do about it, when anything.
    public static func reviewBannerAction(_ banner: ReviewBanner) -> String? {
        switch banner {
        case .changedSinceYouStarted, .changedSince: String(localized: "Refresh")
        case .snapshotFailed: String(localized: "Try Again")
        default: nil
        }
    }

    public static let reviewOpening = String(localized: "Opening the review…")

    public static func reviewEmpty(_ empty: ReviewEmpty) -> String {
        switch empty {
        case .nothing: String(localized: "Nothing to review: no changes and no comments.")
        case .nothingSince: String(localized: "Nothing changed since your last review.")
        }
    }

    public static func reviewNoLines(_ why: ReviewNoLines) -> String {
        switch why {
        case .binary: String(localized: "A binary file, with no lines to show")
        case .tooLarge: String(localized: "Too large a change to show here")
        }
    }

    /// Why a file starts folded.
    public static func reviewFlag(_ flag: ReviewFileFlag) -> String {
        switch flag {
        case .generated: String(localized: "Generated")
        case .lockfile: String(localized: "Lock file")
        case .vendored: String(localized: "Vendored")
        case .large: String(localized: "Large")
        }
    }

    /// "Draft", "Sent in round 2".
    public static func reviewCommentState(_ state: ReviewCommentState) -> String {
        switch state {
        case .draft: String(localized: "Draft")
        case .sent(let round): String(localized: "Sent in round \(round)")
        }
    }

    /// Where a comment sits, when it is not under its lines: nil for one
    /// that is.
    public static func reviewCommentAt(_ at: ReviewCommentAt) -> String? {
        switch at {
        case .lines: nil
        case .file: String(localized: "On the file")
        case .outdated: String(localized: "The lines changed since")
        }
    }

    /// Beside a sent comment whose code nearby changed since it was sent.
    public static let reviewChangedNear = String(localized: "The code near it changed")

    /// "Line 41", "Lines 41–42".
    public static func reviewLines(start: UInt32, end: UInt32) -> String {
        start == end ? String(localized: "Line \(start)") : String(localized: "Lines \(start)–\(end)")
    }

    /// The field a comment is written in: "Comment on 2 lines", "Comment on
    /// line 41", and "Comment on the file", which has no lines.
    public static func reviewCommentOn(start: UInt32, end: UInt32) -> String {
        if start == 0 { return String(localized: "Comment on the file") }
        return start == end
            ? String(localized: "Comment on line \(start)") : String(localized: "Comment on \(end - start + 1) lines")
    }

    /// What a list of files does not show in letters: "New file, 3 added,
    /// read".
    public static func reviewFileState(_ file: ReviewFileHead) -> String {
        var parts: [String] = []
        switch file.status {
        case .added: parts.append(String(localized: "New file"))
        case .deleted: parts.append(String(localized: "Deleted"))
        default: break
        }
        if let old = file.oldPath { parts.append(reviewRenamedFrom(old)) }
        if file.added > 0 { parts.append(String(localized: "\(file.added) added")) }
        if file.removed > 0 { parts.append(String(localized: "\(file.removed) removed")) }
        if file.comments > 0 { parts.append(comments(Int(file.comments))) }
        if file.read { parts.append(String(localized: "read")) }
        return parts.joined(separator: ", ")
    }

    /// A break small enough to open in one press: "Show 12 lines".
    public static func reviewShow(_ lines: UInt32) -> String {
        lines == 1 ? String(localized: "Show 1 line") : String(localized: "Show \(lines) lines")
    }

    /// What opens the definition a break is in: "Whole function".
    public static func reviewWhole(_ whole: ReviewWhole) -> String {
        switch whole.of {
        case .function: String(localized: "Whole function")
        case .type: String(localized: "Whole type")
        case .value: String(localized: "Whole value")
        }
    }

    /// Below the code above a break, and above the code below it.
    public static let reviewMoreBelow = String(localized: "Show more below")
    public static let reviewMoreAbove = String(localized: "Show more above")

    /// On a file more lines were opened in.
    public static let reviewOnlyChanges = String(localized: "Show only the changes")
    public static let reviewWholeFile = String(localized: "Open the whole file")
    public static let reviewMarkRead = String(localized: "Mark as read")
    public static let reviewMarkUnread = String(localized: "Mark as unread")

    /// "2 of 9 read".
    public static func reviewRead(_ header: ReviewHeader) -> String {
        String(localized: "\(header.read) of \(header.files) read")
    }

    public static let reviewSearch = String(localized: "Search the changes")
    public static let reviewNothingFound = String(localized: "Nothing in this change matches.")
    public static let reviewFoundFiles = String(localized: "Files")
    public static let reviewFoundDefinitions = String(localized: "Functions and types")
    public static let reviewFoundLines = String(localized: "In the changes")

    /// "3 comments", beside the way back to the message that sends them.
    public static func reviewWaiting(drafts: UInt32) -> String { comments(Int(drafts)) }
    public static let reviewWriteMessage = String(localized: "Write Message")

    /// A selection nothing can be written on: across files, or with no line.
    public static let reviewOneFile = String(localized: "Select lines in one file")

    /// Under a renamed file's path.
    public static func reviewRenamedFrom(_ old: String) -> String {
        String(localized: "Renamed from \(old)")
    }

    /// Under a file listed only for the comments on it.
    public static let reviewOutsideChange = String(localized: "No longer part of the change")

    /// Under a file that changed since the last round was sent.
    public static let reviewChangedSinceLast = String(localized: "Changed since your last review")

    /// A sent review's round, as its sheet is titled: "Round 2".
    public static func reviewRound(_ number: UInt32) -> String {
        String(localized: "Round \(number)")
    }

    /// Above a sent review's text, when the agent's computer no longer holds
    /// its round.
    public static let reviewRoundGone = String(
        localized: "The agent’s device no longer holds this round, so this is what the agent read.")

    /// Above a sent review's text, when the agent's computer can't be
    /// reached and none of its round was loaded.
    public static let reviewRoundUnreachable = String(
        localized: "The agent’s device can’t be reached and none of this round was loaded, so this is what the agent read.")

    /// From a sent review's round to the review as it is now.
    public static let reviewOpenReview = String(localized: "Open the Review")

    /// What an act on the review came to, when the page does not say it
    /// itself: nil once done, or when a banner on the page already says why.
    public static func reviewNotice(_ outcome: ReviewOutcome?) -> String? {
        switch outcome {
        case .done?, .unavailable?: nil
        case .unreachable?: String(localized: "This agent’s device can’t be reached, so nothing changed.")
        case .notConfirmed?:
            String(localized: "The connection dropped before the agent’s device answered. The page shows what it says next.")
        case .failed(let reason)?: reason
        case nil: String(localized: "This chat is closed.")
        }
    }

    // MARK: - Around the composer

    /// "… 1,204 earlier lines": above the tail of a step's output, opened,
    /// what of it is not shown. The list never shows output; the opened
    /// step shows how it ended.
    public static func earlierLines(_ count: Int) -> String {
        count == 1
            ? String(localized: "… 1 earlier line")
            : String(localized: "… \(count.formatted()) earlier lines")
    }

    /// "2 in background": the dock's row for what still runs after a turn.
    public static func inBackground(_ count: Int) -> String {
        String(localized: "\(count) in background")
    }

    /// "Usage limit reached · resets 23:24": why the last turn stopped, as
    /// the agent's row on the fleet says it.
    public static func limitReached(_ limit: LimitReached, now: Date) -> String {
        PushWords.body(.usageLimit(resetsAtMs: limit.resetsAtMs), now: now)
    }

    // MARK: - The dock

    /// The task the dock's head names: the one in progress, else the next
    /// to do, else the last one done.
    public static func headTask(_ tasks: TasksView) -> String {
        let pick = tasks.entries.first { $0.mark == .current }
            ?? tasks.entries.first { $0.mark == .todo }
            ?? tasks.entries.last
        return pick?.subject ?? tasks.current
    }

    /// The dock's head when the agent started others but keeps no list.
    public static func started(_ count: Int) -> String {
        count == 1 ? String(localized: "Started 1 agent") : String(localized: "Started \(count) agents")
    }

    /// A started agent's state under its name: how it ended once it has,
    /// else its machine when that is out of reach, else what it is doing.
    public static func childState(_ card: FleetCard) -> String {
        if card.attention != .exited {
            switch card.hostReach {
            case .online: break
            case .away: return String(localized: "\(card.host) away")
            case .offline:
                return String(localized: "\(card.host) offline")
            }
        }
        switch card.attention {
        case .needsYou: return String(localized: "needs you")
        case .working: return String(localized: "working")
        case .starting: return String(localized: "starting")
        case .idle: return String(localized: "idle")
        case .exited:
            switch card.exitCause ?? .ended {
            case .finished: return String(localized: "finished")
            case .ended: return String(localized: "stopped")
            // Nobody stopped it: the cause names what ended it.
            case .failed(let cause): return cause
            }
        }
    }

    /// What closing an agent cuts short, mapped 1:1 from Rust's closed
    /// `SettleCuts` enum to whole localized sentences (zero `" and "` glue).
    public static func closeCuts(name: String, _ warning: SettleWarning) -> String? {
        guard let cuts = warning.cutsSummary else { return nil }
        return closeCuts(name: name, cuts)
    }

    /// Formats one `SettleCuts` combination as a whole localized sentence.
    public static func closeCuts(name: String, _ cuts: SettleCuts) -> String {
        switch cuts {
        case .working:
            String(localized: "\(name) is working.")
        case .workingAndJobs(let jobs):
            jobs == 1
                ? String(localized: "\(name) is working and has 1 background job.")
                : String(localized: "\(name) is working and has \(jobs) background jobs.")
        case .workingAndSubagents(let subagents):
            subagents == 1
                ? String(localized: "\(name) is working and has 1 subagent.")
                : String(localized: "\(name) is working and has \(subagents) subagents.")
        case .workingAndBoth(let jobs, let subagents):
            switch (jobs == 1, subagents == 1) {
            case (true, true):
                String(localized: "\(name) is working and has 1 background job and 1 subagent.")
            case (true, false):
                String(localized: "\(name) is working and has 1 background job and \(subagents) subagents.")
            case (false, true):
                String(localized: "\(name) is working and has \(jobs) background jobs and 1 subagent.")
            case (false, false):
                String(localized: "\(name) is working and has \(jobs) background jobs and \(subagents) subagents.")
            }
        case .needsYou:
            String(localized: "\(name) needs you mid-turn.")
        case .needsYouAndJobs(let jobs):
            jobs == 1
                ? String(localized: "\(name) needs you mid-turn and has 1 background job.")
                : String(localized: "\(name) needs you mid-turn and has \(jobs) background jobs.")
        case .needsYouAndSubagents(let subagents):
            subagents == 1
                ? String(localized: "\(name) needs you mid-turn and has 1 subagent.")
                : String(localized: "\(name) needs you mid-turn and has \(subagents) subagents.")
        case .needsYouAndBoth(let jobs, let subagents):
            switch (jobs == 1, subagents == 1) {
            case (true, true):
                String(localized: "\(name) needs you mid-turn and has 1 background job and 1 subagent.")
            case (true, false):
                String(localized: "\(name) needs you mid-turn and has 1 background job and \(subagents) subagents.")
            case (false, true):
                String(localized: "\(name) needs you mid-turn and has \(jobs) background jobs and 1 subagent.")
            case (false, false):
                String(localized: "\(name) needs you mid-turn and has \(jobs) background jobs and \(subagents) subagents.")
            }
        case .jobs(let jobs):
            jobs == 1
                ? String(localized: "\(name) has 1 background job.")
                : String(localized: "\(name) has \(jobs) background jobs.")
        case .subagents(let subagents):
            subagents == 1
                ? String(localized: "\(name) has 1 subagent.")
                : String(localized: "\(name) has \(subagents) subagents.")
        case .jobsAndSubagents(let jobs, let subagents):
            switch (jobs == 1, subagents == 1) {
            case (true, true):
                String(localized: "\(name) has 1 background job and 1 subagent.")
            case (true, false):
                String(localized: "\(name) has 1 background job and \(subagents) subagents.")
            case (false, true):
                String(localized: "\(name) has \(jobs) background jobs and 1 subagent.")
            case (false, false):
                String(localized: "\(name) has \(jobs) background jobs and \(subagents) subagents.")
            }
        }
    }

    /// What settling ends for good, when nothing can reopen the agent's
    /// conversation; nil when a message resumes it.
    public static func settleEndsForGood(provider: String, _ warning: SettleWarning) -> String? {
        warning.endsForGood ? settleEndsForGood(provider: provider) : nil
    }

    /// Formats Rust's pre-resolved `AgentExit` badge (Failed > Settled > Finished > Stopped).
    public static func exited(_ exit: AgentExit) -> String {
        switch exit {
        case .failed(let detail?): detail.prefix(1).uppercased() + detail.dropFirst()
        case .failed(nil): String(localized: "Ended")
        case .settled: String(localized: "Settled")
        case .finished: String(localized: "Finished")
        case .stopped: String(localized: "Stopped")
        }
    }

    /// The exited agent's head in the composer.
    public static func exited(_ cause: ExitCause, settled: Bool = false) -> String {
        let exit: AgentExit = switch cause {
        case .failed(let detail): .failed(detail: detail)
        case _ where settled: .settled
        case .finished: .finished
        case .ended: .stopped
        }
        return exited(exit)
    }

    // MARK: - Settings

    /// When a limit resets: the time of day when it is within the day, else
    /// the weekday.
    public static func resets(_ atMs: Int64, now: Date) -> String {
        PushWords.resets(Date(milliseconds: atMs), now: now)
    }

    // MARK: - The overview

    /// "5 files changed".
    public static func filesChanged(_ count: UInt32) -> String {
        count == 1 ? String(localized: "1 file changed") : String(localized: "\(Int(count)) files changed")
    }

    /// Where an agent works, under its branch's name: "from main · amux on
    /// Studio", leaving out what is not known.
    public static func workplace(base: String?, place: String, device: String) -> String {
        let device = PlaceNames.host(device)
        let at = switch (place.isEmpty, device.isEmpty) {
        case (false, false): String(localized: "\(place) on \(device)")
        case (true, false): String(localized: "On \(device)")
        default: place
        }
        guard let base, !base.isEmpty else { return at }
        let from = String(localized: "from \(base)")
        return at.isEmpty ? from : "\(from) · \(at)"
    }

    /// A task's mark, said.
    public static func taskMark(_ mark: TaskMark) -> String {
        switch mark {
        case .done: String(localized: "Done")
        case .current: String(localized: "Under way")
        case .todo: String(localized: "To do")
        }
    }

    /// A file's counts with a zero side left out: "+20", "−12", "+25 −8".
    public static func counts(added: UInt32, removed: UInt32) -> String {
        [added > 0 ? "+\(added)" : nil, removed > 0 ? "\u{2212}\(removed)" : nil]
            .compactMap { $0 }.joined(separator: " ")
    }

    /// The question before one background job is stopped, naming it:
    /// "Stop cargo test?".
    public static func stopJob(_ job: JobRow) -> String {
        String(localized: "Stop \(firstLine(job.command))?")
    }

    /// What stopping one background job leaves alone.
    public static let stopJobLeaves = String(localized: "The agent keeps running.")

    /// What stopping a subagent from its own chat leaves alone.
    public static let stopSubagentLeaves = String(localized: "The agent that started it carries on without it.")

    /// A background job asked to stop that has not yet ended.
    public static let stoppingJob = String(localized: "Stopping…")

    /// How long a background job has run: "40s", "14m".
    public static func ran(since startedAtMs: Int64, now: Date) -> String {
        Elapsed.spelled(max(0, now.timeIntervalSince(Date(milliseconds: startedAtMs))))
    }

    /// A tool server that failed: "github needs sign-in".
    public static func failed(_ server: ServerView) -> String {
        server.needsAuth
            ? String(localized: "\(server.name) needs sign-in")
            : String(localized: "\(server.name) failed to start")
    }

    /// The model chip's words, from the controls the view sums up: the
    /// model by the one name the view gives it, its effort, and the
    /// permission and mode only while they are not the agent's normal ones.
    /// Nil when nothing is reported.
    public static func chip(_ controls: ControlsSummary) -> (model: String, detail: String, unusual: [String])? {
        let unusual = [controls.permission.map(permission), controls.mode.map(mode)].compactMap { $0 }
        let model = controls.model ?? ""
        let detail = controls.effort.map(effort) ?? ""
        if model.isEmpty && detail.isEmpty && unusual.isEmpty { return nil }
        return (model, detail, unusual)
    }

    /// An effort as a name beside the model's: "High", "XHigh". Providers
    /// list them in lower case, with no name of their own to show.
    public static func effort(_ value: String) -> String {
        value == "xhigh" ? "XHigh" : value.prefix(1).uppercased() + value.dropFirst()
    }

    /// A permission by the name the view gives it; Codex settings no name
    /// fits are custom.
    public static func permission(_ choice: PermissionChoice) -> String {
        choice.custom ? String(localized: "Custom") : choice.displayName
    }

    /// What the catalogue says of a permission beyond its name: that it
    /// acts without asking, that the agent reported it without offering
    /// it, or that it cannot be picked from here.
    public static func permissionDetail(_ choice: PermissionChoice) -> String {
        if choice.unlisted { return String(localized: "Reported by the agent") }
        if choice.neverAsks { return String(localized: "Acts without asking") }
        if !choice.settable { return String(localized: "Can’t be picked from here") }
        return ""
    }

    /// A mode by the name the view gives it.
    public static func mode(_ choice: ModeChoice) -> String { choice.displayName }

    /// A new agent's mode when none is picked and its modes name no normal
    /// one: it starts in the one its own settings name.
    public static let agentsOwnMode = String(localized: "Agent’s default")

    /// The permissions card's heading, by the agent's program as its host
    /// names it.
    public static func permissionsHeading(_ provider: String?) -> String {
        guard let provider, !provider.isEmpty else { return String(localized: "PERMISSIONS") }
        return String(localized: "\(provider.uppercased()) PERMISSIONS")
    }

    /// A command as VoiceOver speaks it: its name, then where it comes from.
    public static func command(_ command: CommandView) -> String {
        command.source.isEmpty
            ? command.name
            : String(localized: "\(command.name), from \(command.source)")
    }

    /// The answer to a new agent's start was lost: what its chat says above
    /// the composer, and that it goes on by itself if the agent did start.
    public static var startUnknown: String { String(localized: "It isn’t known whether the agent started") }

    public static func startUnknownDetail(host: String) -> String {
        String(localized: "The connection dropped before \(host) answered. If it did start, this chat carries on.")
    }

    /// Who must be signed in again, for the card that stands in the
    /// composer's place: the agent's program, as its host names it.
    public static func needsSignIn(_ provider: String) -> String {
        String(localized: "\(provider) needs you to sign in")
    }

    /// Where and how to sign in again: on the agent's own host, since that
    /// is where the program keeps its credential, in the program's own
    /// words for what to do ("Run codex login."), which the host gives as
    /// plain text and which are shown as given.
    public static func signInSteps(_ hint: String, host: String) -> String {
        let steps = signInHint(hint)
        guard !steps.isEmpty else { return String(localized: "Sign it in on \(host).") }
        return String(localized: "\(steps) on \(host).")
    }

    /// The same steps after a sentence that has already named the host, so
    /// the host isn't said twice.
    public static func signInStepsThere(_ hint: String) -> String {
        let steps = signInHint(hint)
        guard !steps.isEmpty else { return String(localized: "Sign it in there.") }
        return String(localized: "\(steps) there.")
    }

    /// The program's own words for signing in, as a sentence's start with
    /// no stop, where the computer goes without saying; empty when it gave
    /// none.
    public static func signInHint(_ hint: String) -> String {
        var steps = hint.trimmingCharacters(in: .whitespacesAndNewlines)
        while steps.hasSuffix(".") { steps.removeLast() }
        return steps
    }

    public static func signIn(_ view: SignInView) -> String {
        let head = switch view.state {
        case .failed: String(localized: "Sign-in failed")
        default: String(localized: "Signed out")
        }
        return view.account.isEmpty ? head : "\(head) · \(view.account)"
    }

    // MARK: - The card

    /// What the card says it wants.
    public static func headline(_ card: AskCard) -> String {
        switch card.body {
        case .command: return String(localized: "Wants to run a command")
        case .edit(_, let files, _, _, _, _, _, _) where files > 1:
            return String(localized: "Wants to edit \(files) files")
        case .edit(_, _, _, _, _, _, _, true?): return String(localized: "Wants to create a file")
        case .edit(_, _, _, _, _, _, _, nil): return String(localized: "Wants to write a file")
        case .edit: return String(localized: "Wants to edit a file")
        case .tool(let server, let tool, _):
            return server.isEmpty
                ? String(localized: "Wants to use \(tool)")
                : String(localized: "Wants to use \(server) · \(tool)")
        case .question(let questions) where questions.count > 1:
            return String(localized: "\(questions.count) questions")
        case .question: return String(localized: "Question")
        case .plan: return String(localized: "Plan ready")
        case .form(let server, _, _): return String(localized: "\(server) needs details")
        case .link(let server, _, _, _): return String(localized: "\(server) wants you to open a link")
        case .access: return String(localized: "Wants more access")
        case .unknown: return String(localized: "Can’t answer this here")
        }
    }

    public static func scope(_ scope: Scope) -> String {
        switch scope {
        case .session: String(localized: "this session")
        case .project: String(localized: "in this project")
        case .projectShared: String(localized: "in this project, for everyone")
        case .user: String(localized: "in every project")
        case .other(let other): other
        }
    }

    /// A choice in words: what happens, never rule syntax.
    public static func choice(_ choice: Choice) -> String {
        let label: String = switch choice.outcome {
        case .allowOnce: String(localized: "Allow once")
        case .allowAlways(let subjects, let directories, let mode, let modeName, let scope):
            if !subjects.isEmpty {
                String(localized: "Always allow \(subjects.joined(separator: ", ")) \(Self.scope(scope))")
            } else if !directories.isEmpty {
                String(localized: "Allow access to \(directories.joined(separator: ", ")) \(Self.scope(scope))")
            } else if !mode.isEmpty {
                String(localized: "Switch to \(modeName.isEmpty ? mode : modeName)")
            } else {
                String(localized: "Always allow \(Self.scope(scope))")
            }
        case .allowForSession: String(localized: "Allow for this session")
        case .allowSimilar(let prefix):
            String(localized: "Allow commands starting with \(prefix.joined(separator: " "))")
        case .allowNetwork(let hosts):
            hosts.isEmpty
                ? String(localized: "Allow network access")
                : String(localized: "Allow network access to \(hosts.joined(separator: ", "))")
        case .deny: String(localized: "Deny")
        case .denyAndStop: String(localized: "Deny and stop")
        case .approvePlan(let mode, let modeName):
            mode.isEmpty
                ? String(localized: "Approve")
                : String(localized: "Approve and switch to \(modeName.isEmpty ? mode : modeName)")
        case .sendBack: String(localized: "Send back")
        case .submit: String(localized: "Submit")
        case .decline: String(localized: "Decline")
        case .openLink: String(localized: "I’m done")
        case .grantForTurn: String(localized: "Grant for this turn")
        case .grantForSession: String(localized: "Grant for this session")
        // The agent's own words for what it keeps deciding itself.
        case .offered(let name, _): name
        }
        return choice.takesNote ? label + "…" : label
    }

    /// A plan approval's switch as the plan card's toggle names it, "Switch
    /// to Auto": the permission by the agent's own name for it.
    public static func planSwitch(_ choice: Choice) -> String {
        guard case .approvePlan(let mode, let modeName) = choice.outcome else { return "" }
        return String(localized: "Switch to \(modeName.isEmpty ? mode : modeName)")
    }

    /// What Approve does when approving the plan is offered only with a
    /// switch of permission mode: "Switches to Accept edits".
    public static func planSwitches(_ choice: Choice) -> String {
        guard case .approvePlan(let mode, let modeName) = choice.outcome else { return "" }
        return String(localized: "Switches to \(modeName.isEmpty ? mode : modeName)")
    }

    /// A choice on a button: the likely allow reads "Allow" beside Deny.
    public static func button(_ choice: Choice) -> String {
        switch choice.outcome {
        case .allowOnce: String(localized: "Allow")
        case .deny: String(localized: "Deny")
        default: Self.choice(choice)
        }
    }

    /// An offered scope as a row: what it allows, and under it how far it
    /// reaches.
    public static func scopeRow(_ choice: Choice) -> (title: String, detail: String?) {
        switch choice.outcome {
        case .allowAlways(let subjects, let directories, let mode, let modeName, let scope):
            if !subjects.isEmpty {
                return (String(localized: "Always allow \(subjects.joined(separator: ", "))"), reach(scope))
            } else if !directories.isEmpty {
                // The folder is the long part: it goes under the outcome.
                return (scope == .session
                            ? String(localized: "Allow access for this session")
                            : String(localized: "Always allow access"),
                        String(localized: "in \(directories.joined(separator: ", "))"))
            } else if !mode.isEmpty {
                return (String(localized: "Switch to \(modeName.isEmpty ? mode : modeName)"), reach(scope))
            }
            return (String(localized: "Always allow"), reach(scope))
        case .allowSimilar(let prefix):
            return (String(localized: "Allow similar commands"),
                    String(localized: "Starting with \(prefix.joined(separator: " "))"))
        case .allowNetwork(let hosts):
            return (String(localized: "Allow network access"),
                    hosts.isEmpty ? nil : String(localized: "To \(hosts.joined(separator: ", "))"))
        default:
            return (Self.choice(choice), nil)
        }
    }

    /// How far a scope reaches, under its row.
    public static func reach(_ scope: Scope) -> String {
        switch scope {
        case .session: String(localized: "For this session")
        case .project: String(localized: "In this project, from now on")
        case .projectShared: String(localized: "In this project, for everyone")
        case .user: String(localized: "In every project, from now on")
        case .other(let other): other
        }
    }

    /// "1 of 3" when asks are queued.
    public static func position(_ card: AskCard) -> String? {
        card.count > 1 ? String(localized: "\(card.position) of \(card.count)") : nil
    }
}

/// The shared settle rule, as the fleet's own `SettleWarning` methods say it.
extension SettleWarning {
    /// Settling cuts work short: a turn, a background job or a subagent.
    public var cuts: Bool { cutsSummary != nil }

    /// Settling ends the conversation for good: nothing resumes it. A
    /// provider's subagent goes with its parent, so it never loses anything.
    public var endsForGood: Bool { !resumable && !providerSubagent }

    /// Whether to ask before settling; otherwise a message undoes it.
    public var asks: Bool { cuts || endsForGood }
}

extension ActivityKind {
    public var isSubagents: Bool {
        if case .subagents = self { return true }
        return false
    }

    public var isBackground: Bool {
        if case .background = self { return true }
        return false
    }
}

extension ChatWords {
    /// What an activity at the feed's end says, with its subject and time:
    /// the words every client shows beside the working dot.
    public static func activityRow(
        _ activity: Activity, at date: Date, subagents: GroupState?
    ) -> (words: String, subject: String?, time: String?) {
        let elapsed = elapsedMs(activity, at: date)
        let parts = activityParts(
            activity.kind, elapsedMs: elapsed, subject: nil, sinceMs: activity.sinceMs, subagents: subagents)
        guard activity.kind.isSubagents else { return parts }
        let waiting = subagents.map { $0.needsYou > 0 } ?? false
        return (waiting ? parts.words : String(localized: "Waiting on subagents"), nil,
                elapsed > 0 ? duration(elapsed / 1_000 * 1_000) : nil)
    }
}
