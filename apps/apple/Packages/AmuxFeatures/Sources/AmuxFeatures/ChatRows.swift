import AmuxCore
import AmuxDesign
import AmuxWords
import ImageIO
import SwiftUI

/// One chat row, drawn from its value.
///
/// Work and decisions sit on one grid: a glyph cell, then a line of verb,
/// subject in mono and meta on the trailing edge, then what the row says
/// underneath. Consecutive grid rows hang off one rail drawn in the glyph
/// column, so a turn's work reads as one run. The person's prompts sit in a
/// bubble, the agent's prose takes the full width, and session events are
/// rules and quiet footers. The accent is kept for the glyph of a row an open
/// ask points at, a failure and a refusal. A row that opens says so with a
/// chevron and opens in place.
public struct ChatRowView: View {
    @Environment(\.design) private var design
    /// The agent's host, which a turn line names when its work cannot be
    /// read.
    @Environment(\.chatHost) private var host
    let row: Row
    let expanded: Bool
    let rail: RailJoin
    /// The agent this row's call opens, as the fleet has it: nil when the
    /// row opens none or the fleet does not hold it yet.
    let opened: OpenedAgent?
    /// What the group this call heads comes to, by the fleet.
    let groupState: GroupState?
    let toggle: () -> Void
    let toggleRun: () -> Void
    let toggleGroup: () -> Void
    let toggleTurn: () -> Void
    let openAgent: (AgentKey) -> Void

    public init(
        row: Row, expanded: Bool, rail: RailJoin = .none,
        opened: OpenedAgent? = nil, groupState: GroupState? = nil,
        toggle: @escaping () -> Void = {},
        toggleRun: @escaping () -> Void = {},
        toggleGroup: @escaping () -> Void = {},
        toggleTurn: @escaping () -> Void = {},
        openAgent: @escaping (AgentKey) -> Void = { _ in }
    ) {
        self.row = row
        self.expanded = expanded
        self.rail = rail
        self.opened = opened
        self.groupState = groupState
        self.toggle = toggle
        self.toggleRun = toggleRun
        self.toggleGroup = toggleGroup
        self.toggleTurn = toggleTurn
        self.openAgent = openAgent
    }

    public var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            content
            if let closing = row.closing { TurnClosingWords(closing: closing) }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    @ViewBuilder
    private var content: some View {
        if let group = row.group, row.id == group.first {
            // The calls of a turn that opened several agents: folded, the
            // first draws the group's one line; open, that line heads the
            // calls, each drawn as itself.
            if group.open {
                VStack(alignment: .leading, spacing: 0) {
                    groupLine(group, rail: RailJoin(continues: true))
                    kindView
                }
            } else {
                groupLine(group, rail: rail)
            }
        } else {
            placed
        }
    }

    /// The row where the feed placed it in its run.
    @ViewBuilder
    private var placed: some View {
        switch row.placement {
        case .own:
            kindView
        case .under(let counts, let clauses, let open):
            VStack(alignment: .leading, spacing: 0) {
                runLine(runWords(counts, clauses: clauses), open: open, rail: RailJoin(continues: true))
                kindView
            }
        case .folded(let counts, let clauses, let kept):
            VStack(alignment: .leading, spacing: 0) {
                runLine(runWords(counts, clauses: clauses), open: false, rail: kept ? RailJoin(continues: true) : rail)
                // The run's newest step failed and nothing fixed it: it
                // stays in view under the line, where it ran.
                if kept {
                    kindView.environment(\.unresolvedFailure, true)
                }
            }
        case .kept:
            kindView.environment(\.unresolvedFailure, true)
        }
    }

    /// "Read 4 files, ran 3 commands": what a run's steps did.
    private func runWords(_ counts: RunCounts, clauses: [RunClause]) -> String {
        if !clauses.isEmpty { return ChatWords.run(clauses: clauses) }
        return row.run.map { ChatWords.run($0, counts: counts) } ?? ""
    }

    /// "4 subagents · 2 running · 1 waiting on you": a group's one line,
    /// which opens to its calls. Opening one of their agents is the calls'
    /// own rows, a gesture apart.
    private func groupLine(_ group: SubagentGroup, rail: RailJoin) -> some View {
        let standing = groupState.map(ChatWords.subagentGroupStanding)
        return GridRow(
            kind: "subagent-group", glyph: standing == .needsYou ? "hand.raised" : "arrow.triangle.branch",
            accented: standing == .needsYou, failed: standing == .failed, rail: rail,
            verb: ChatWords.subagentGroup(groupState?.agents ?? UInt32(group.agents.count)),
            meta: groupState.map(RowMeta.group) ?? RowMeta(),
            opens: true, open: group.open, toggle: toggleGroup)
    }

    /// A call that started or continued a subagent. One that names its
    /// agent opens the agent's chat and says how the agent stands, from the
    /// fleet: the call may have returned while its subagent runs on. Its
    /// answer, once given, reads under it; the whole of the subagent's work
    /// is in its own chat. A call from history names no agent, says what
    /// the call itself came to and opens to the steps filed under it.
    @ViewBuilder
    private func subagent(
        _ description: String, continued: Bool, state: CallPhase, answer: String, durationMs: Int64?
    ) -> some View {
        let standing = AgentStanding.of(opened, call: state)
        let verb = continued ? String(localized: "Continued") : String(localized: "Subagent")
        if row.opens != nil {
            let subject = description.isEmpty ? opened?.name ?? "" : ChatWords.firstLine(description)
            GridRow(
                kind: "subagent", glyph: standing == .needsYou ? "hand.raised" : "arrow.triangle.branch",
                accented: standing == .needsYou, failed: standing == .failed, rail: rail,
                verb: verb, subject: subject, subjectFace: .text, meta: .standing(standing),
                truncation: .tail,
                detail: standing.live || answer.isEmpty ? nil : answer, detailFace: .text, detailLines: 2,
                opens: opened != nil, pushes: true, value: standing.words,
                toggle: { if let opened { openAgent(opened.agent) } })
        } else {
            GridRow(
                kind: "subagent", glyph: "arrow.triangle.branch", rail: rail,
                verb: verb, subject: ChatWords.firstLine(description), subjectFace: .text,
                meta: RowMeta.standing(standing).then(
                    standing.live ? "" : durationMs.map(ChatWords.duration) ?? ""),
                truncation: .tail,
                detail: standing.live || answer.isEmpty ? nil : answer, detailFace: .text,
                detailLines: expanded ? nil : 2, opens: true, open: expanded, toggle: toggle)
        }
    }

    /// A run's one line: folded to what its steps did, or the line above an
    /// open or live run's steps that folds it again. It is laid out as every
    /// step is, glyph leading and disclosure trailing, so the column of
    /// glyphs down a turn stays one column, as on the Mac.
    private func runLine(_ words: String, open: Bool, rail: RailJoin) -> some View {
        GridRow(
            kind: "run", glyph: "square.stack.3d.up", rail: rail, verb: words,
            quiet: true, opens: true, open: open, toggle: toggleRun)
    }

    @ViewBuilder
    private var kindView: some View {
        switch row.kind {
        case .prompt(let text, let steered):
            PromptBubble(text: text, steered: steered).padding(.bottom, RowGrid.prose)
        case .prose(let text, let streaming, let workingNote):
            ProseRow(text: text, streaming: streaming, workingNote: workingNote)
                .padding(.bottom, RowGrid.prose)
        case .thinking(let text, let open, let durationMs):
            GridRow(
                kind: "thinking", glyph: "ellipsis", rail: rail,
                verb: ChatWords.thinking(open: open, durationMs: durationMs), quiet: true,
                detail: expanded && !text.isEmpty ? text : nil, detailFace: .text,
                opens: !text.isEmpty, open: expanded, toggle: toggle)
        case .toolCall(let server, let tool, let fact, let state, let result):
            let verb = ChatWords.verb(
                state, row, wants: String(localized: "Wants to use"),
                doing: String(localized: "Using"), done: String(localized: "Used"))
            GridRow(
                kind: "tool", glyph: glyph(state, "wrench.adjustable"), accented: accented(state), failed: state == .failed,
                rail: rail, verb: verb, subject: server.isEmpty ? tool : "\(server) · \(tool)",
                meta: RowMeta(ChatWords.meta(
                    [fact, state == .failed ? String(localized: "failed") : ""], row,
                    verbPhase: state, note: false)),
                quote: denialNote,
                detail: expanded && !result.isEmpty ? result : nil,
                opens: !result.isEmpty, open: expanded, toggle: toggle)
        case .child(let action, let name, let host, let kind, let state, let result):
            // "Started payment-tests on build · Codex", as the terminal
            // says it: the machine only when it is another one.
            let verb = switch (action, state) {
            case (.start, .failed): String(localized: "Could not start")
            case (.stop, .failed): String(localized: "Could not stop")
            case (.start, _): ChatWords.verb(
                state, row, wants: String(localized: "Wants to start"),
                doing: String(localized: "Starting"), done: String(localized: "Started"))
            case (.stop, _): ChatWords.verb(
                state, row, wants: String(localized: "Wants to stop"),
                doing: String(localized: "Stopping"), done: String(localized: "Stopped"))
            }
            let who = name.isEmpty ? String(localized: "a subagent") : name
            if let opened {
                // The agent this spawn started, as the fleet has it: the row
                // opens its chat, and says how it stands now.
                let standing = opened.standing
                GridRow(
                    kind: "child", glyph: standing == .needsYou ? "hand.raised" : glyph(state, "person.badge.plus"),
                    accented: standing == .needsYou || accented(state), failed: state == .failed,
                    rail: rail, verb: verb, subject: host.isEmpty ? who : String(localized: "\(who) on \(host)"),
                    meta: RowMeta(ChatWords.meta([kind], row, verbPhase: state, note: false))
                        .then(standing.words),
                    quote: denialNote, opens: true, pushes: true, value: standing.words,
                    toggle: { openAgent(opened.agent) })
            } else {
                GridRow(
                    kind: "child", glyph: glyph(state, action == .start ? "person.badge.plus" : "person.badge.minus"),
                    accented: accented(state), failed: state == .failed,
                    rail: rail, verb: verb, subject: host.isEmpty ? who : String(localized: "\(who) on \(host)"),
                    meta: RowMeta(ChatWords.meta([kind], row, verbPhase: state, note: false)),
                    quote: denialNote,
                    detail: expanded && !result.isEmpty ? result : nil,
                    opens: !result.isEmpty, open: expanded, toggle: toggle)
            }
        case .fileChange(let files, let state):
            fileChange(files, state)
        case .command(
            let command, let description, let state, let outputTrimmed, let outputTail, let outputLines,
            let durationMs, let exitCode):
            // As the terminal draws a step: no output in the list. Opened,
            // it shows how it ended: the output's last lines, the rest
            // counted above them.
            let meta = commandMeta(state, exitCode: exitCode, durationMs: durationMs)
            let tail = expanded
                ? StepTail(lines: outputTail, total: Int(outputLines), trimmed: outputTrimmed) : nil
            if let said = ChatWords.described(description) {
                // The agent said what it is for: its words lead, the command
                // faint under them, and the meta says where it stands.
                GridRow(
                    kind: "command", glyph: glyph(state, "chevron.left.forwardslash.chevron.right"),
                    accented: accented(state), failed: state == .failed, rail: rail, verb: said,
                    meta: RowMeta(ChatWords.meta(
                        meta + [ChatWords.describedState(state, decided: row.decision != nil) ?? ""], row,
                        note: false)),
                    note: ChatWords.commandLine(command), spokenNote: ChatWords.firstLine(command),
                    quote: denialNote, tail: tail,
                    opens: !outputTail.isEmpty, open: expanded, toggle: toggle)
            } else {
                let verb = ChatWords.verb(
                    state, row, wants: String(localized: "Wants to run"),
                    doing: String(localized: "Running"), done: String(localized: "Ran"))
                GridRow(
                    kind: "command", glyph: glyph(state, "chevron.left.forwardslash.chevron.right"),
                    accented: accented(state), failed: state == .failed, rail: rail, verb: verb,
                    subject: ChatWords.firstLine(command),
                    meta: RowMeta(ChatWords.meta(meta, row, verbPhase: state, note: false)),
                    quote: denialNote, tail: tail,
                    opens: !outputTail.isEmpty, open: expanded, toggle: toggle)
            }
        case .explore(let verb, let subject, let state, let result):
            // It opens what it found, which is kept even when the step failed.
            GridRow(
                kind: "explore", glyph: glyph(state, "magnifyingglass"), accented: accented(state), failed: state == .failed,
                rail: rail, verb: ChatWords.explore(verb), subject: subject,
                meta: RowMeta(ChatWords.meta(
                    [ChatWords.state(state, decided: row.decision != nil) ?? ""], row, note: false)),
                truncation: .head, quote: denialNote,
                detail: expanded && !result.isEmpty ? result : nil,
                opens: !result.isEmpty, open: expanded, toggle: toggle)
        case .subagent(let description, let continued, _, let state, let answer, let durationMs):
            subagent(description, continued: continued, state: state, answer: answer, durationMs: durationMs)
        case .task(let description, let state, let result, let exitCode):
            // A background job's end, which opens to its output's last lines.
            // The filled pair: the outlined one's fine teeth read fainter
            // than the other rows' glyphs in the same ink, in dark most of all.
            GridRow(
                kind: "task", glyph: glyph(state, "gearshape.2.fill"), failed: state == .failed, rail: rail,
                verb: ChatWords.backgroundTask(state, description),
                meta: RowMeta(state == .failed ? exitCode.map { String(localized: "exit \($0)") } ?? "" : ""),
                detail: expanded && !result.isEmpty ? result : nil,
                opens: !result.isEmpty, open: expanded, toggle: toggle)
        case .background(let command, let description, let running, _):
            let said = ChatWords.described(description)
            GridRow(
                kind: "background", glyph: "play", rail: rail,
                verb: said ?? String(localized: "In background"),
                subject: said == nil ? ChatWords.firstLine(command) : "",
                meta: RowMeta(
                    said == nil
                        ? (running ? String(localized: "running") : String(localized: "finished"))
                        : (running ? String(localized: "in background · running")
                            : String(localized: "in background · finished"))),
                note: said == nil ? nil : ChatWords.commandLine(command),
                spokenNote: said == nil ? nil : ChatWords.firstLine(command))
        case .image(let path, let generated, let image):
            GridRow(
                kind: "image", glyph: "photo", rail: rail,
                verb: generated ? String(localized: "Generated image") : String(localized: "Image"),
                subject: path.isEmpty ? image?.name ?? "" : path,
                meta: RowMeta(image.map { ChatWords.bytes($0.size) } ?? ""),
                below: image.map { blob in
                    // The row's words already name it, and one too big for a
                    // picture is still opened from its chip.
                    blob.size <= Thumbnail.sizeLimit
                        ? AnyView(ImageCard(blob: blob, named: false).padding(.top, 4))
                        : AnyView(MessageAttachment(view: .image(blob)).padding(.top, 4))
                })
        case .slashOutput(let command, let args, let output):
            GridRow(
                kind: "slash", glyph: "slash.circle", rail: rail, verb: command, subject: args,
                detail: output.isEmpty ? nil : output, detailLines: expanded ? nil : 6,
                opens: !output.isEmpty, open: expanded, toggle: toggle)
        case .ask(let ask):
            AskRowView(ask: ask, rail: rail, expanded: expanded, toggle: toggle)
        case .turnLine(let line):
            TurnLineRow(line: line, host: host, toggle: toggleTurn)
        case .earlierWork(_, let open, let loading, let unreachable, let failed):
            EarlierWorkRow(
                open: open, loading: loading, unreachable: unreachable, failed: failed, host: host,
                toggle: toggleTurn)
        case .compaction(let automatic, let idle, let after, let before):
            FeedRule(
                kind: "compaction",
                label: ChatWords.compaction(
                    before: before, after: after, automatic: automatic, idle: idle))
        case .error(let errorKind, let message, let attempts, let gaveUp):
            let detailed = !errorKind.isEmpty && !message.isEmpty
            GridRow(
                kind: "error", glyph: "exclamationmark.triangle", failed: true, rail: rail,
                verb: errorKind.isEmpty ? ChatWords.firstLine(message) : errorKind,
                meta: RowMeta(attempts <= 1 ? ""
                    : gaveUp ? String(localized: "gave up after \(attempts) tries")
                    : String(localized: "\(attempts) tries")),
                detail: detailed ? message : nil, detailLines: expanded ? nil : 3,
                opens: detailed, open: expanded, toggle: toggle)
        case .modelSwitch(let to, let reason):
            GridRow(
                kind: "model-switch", glyph: "arrow.left.arrow.right", rail: rail,
                verb: String(localized: "Switched to"), subject: to,
                note: reason.isEmpty ? nil : reason)
        case .boundary(let kind, let cause):
            FeedRule(kind: "boundary", label: ChatWords.boundary(kind, cause: cause))
        case .agentMessage(let from, let kind, let text, let to, let sent, let rejection):
            GridRow(
                kind: "agent-message",
                glyph: to.isEmpty ? "arrow.turn.down.left" : "arrow.turn.up.right",
                failed: sent == .rejected, rail: rail,
                verb: to.isEmpty ? String(localized: "From") : String(localized: "To"),
                subject: to.isEmpty ? from : to, meta: RowMeta(messageMeta(kind, sent, rejection)),
                detail: ChatWords.text(of: text).trimmingCharacters(in: .whitespacesAndNewlines),
                detailFace: .text,
                detailLines: expanded ? nil : 1, opens: true, open: expanded, toggle: toggle)
        case .autoReview(let status, let statusWord, let risk, let rationale, _):
            GridRow(
                kind: "auto-review", glyph: "checkmark.shield", rail: rail,
                verb: ChatWords.autoReview(status, statusWord),
                meta: RowMeta(risk.isEmpty ? "" : String(localized: "\(risk) risk")),
                detail: expanded && !rationale.isEmpty ? rationale : nil, detailFace: .text,
                opens: !rationale.isEmpty, open: expanded, toggle: toggle)
        case .notice(let reason, let severity, let title, let text):
            // The agent's own words, in plain ink: a notice names no
            // command or path for the code face a step's subject takes.
            let said = ChatWords.notice(reason, title: title, text: text)
            GridRow(
                kind: "notice", glyph: Self.noticeGlyph(severity), failed: severity == .error, rail: rail,
                verb: said.subject, detail: said.rest.isEmpty ? nil : said.rest, detailFace: .text,
                detailLines: expanded ? nil : 3, opens: !said.rest.isEmpty, open: expanded, toggle: toggle)
        case .unrecognized(let what, let summary):
            GridRow(
                kind: "unrecognized", glyph: "questionmark.square.dashed", rail: rail,
                verb: String(localized: "Unreadable"), subject: what,
                note: summary.isEmpty ? nil : ChatWords.firstLine(summary))
        // The feed leaves out a row with nothing to draw.
        case .hidden:
            EmptyView()
        }
    }

    private static func noticeGlyph(_ severity: NoticeSeverity) -> String {
        switch severity {
        case .error: "exclamationmark.triangle"
        case .warning: "exclamationmark.circle"
        case .info: "info.circle"
        }
    }

    /// Edited, created, deleted and moved files: one grid row each, joined to
    /// one another on the rail.
    @ViewBuilder
    private func fileChange(_ files: [FileRow], _ state: CallPhase) -> some View {
        let tail = [ChatWords.state(state, decided: row.decision != nil) ?? ""]
        if files.isEmpty {
            GridRow(
                kind: "file-change", glyph: glyph(state, "plusminus"), accented: accented(state), failed: state == .failed,
                rail: rail, verb: String(localized: "Editing"),
                meta: RowMeta(ChatWords.meta(tail, row, note: false)), quote: denialNote)
        }
        VStack(alignment: .leading, spacing: 0) {
            ForEach(Array(files.enumerated()), id: \.offset) { index, file in
                let last = index == files.count - 1
                let extra = index == 0 ? ChatWords.meta(tail, row, note: false) : ""
                let words = Self.words(file)
                GridRow(
                    kind: "file-change", glyph: glyph(state, words.glyph),
                    accented: accented(state), failed: state == .failed,
                    rail: last ? rail : RailJoin(continues: true),
                    verb: words.verb, subject: words.subject,
                    subjectFace: words.verb.isEmpty ? .path : .mono,
                    meta: words.meta.then(extra), truncation: .head,
                    quote: index == 0 ? denialNote : nil)
            }
        }
    }

    /// An edit is its path and its counts, as the diff names it; the other
    /// changes say what happened first.
    private static func words(_ file: FileRow) -> (glyph: String, verb: String, subject: String, meta: RowMeta) {
        switch file.change {
        case .edited:
            ("plusminus", "", file.path, .change(added: file.added, removed: file.removed))
        case .created(let lines):
            ("square.and.pencil", String(localized: "Created"), file.path,
             RowMeta(ChatWords.lines(lines)))
        case .deleted:
            ("trash", String(localized: "Deleted"), file.path, RowMeta())
        case .moved(let to):
            ("arrow.right", String(localized: "Moved"), "\(file.path) → \(to)", RowMeta())
        case .writing(let lines):
            ("square.and.pencil", String(localized: "Writing"), file.path,
             RowMeta(ChatWords.lines(lines)))
        }
    }

    /// A refused call's mark is the hand; one asking the person waits on
    /// the same hand. Otherwise the kind's own glyph, in the accent when it failed.
    private func glyph(_ phase: CallPhase, _ done: String) -> String {
        switch phase {
        case .denied, .asking: "hand.raised"
        case .cancelled: "nosign"
        case .pending, .running, .succeeded, .failed: done
        }
    }

    /// The accent is for what waits on the person: a step asking. A step
    /// that failed says so in the removed ink instead, where its glyph is
    /// drawn.
    private func accented(_ phase: CallPhase) -> Bool {
        row.attention && phase == .asking
    }

    /// What the person said when they refused, under the row in their words.
    private var denialNote: String? {
        guard let decision = row.decision, decision.outcome == .denied,
              let note = decision.note, !note.isEmpty
        else { return nil }
        return ChatWords.firstLine(note)
    }

    /// "exit 101 · 5s": a failure names its code where the agent gives one.
    private func commandMeta(_ state: CallPhase, exitCode: Int32?, durationMs: Int64?) -> [String] {
        var meta: [String] = []
        if let exitCode, exitCode != 0 {
            meta.append(String(localized: "exit \(exitCode)"))
        } else if exitCode == nil, state == .failed {
            meta.append(String(localized: "failed"))
        }
        if let durationMs { meta.append(ChatWords.duration(durationMs)) }
        return meta
    }

    private func messageMeta(_ kind: EnvelopeKind, _ sent: SendState, _ rejection: String) -> String {
        switch (kind, sent) {
        case (.finished, _): String(localized: "finished")
        case (.failed, _): String(localized: "failed")
        case (_, .sending): String(localized: "sending")
        case (_, .rejected): String(localized: "not delivered · \(rejection)")
        default: ""
        }
    }
}

/// The grid's measures, shared by every row on it.
enum RowGrid {
    /// The glyph cell: wide enough for the widest glyph, and no wider.
    static let cell: CGFloat = 20
    /// Between the glyph cell and the line.
    static let spacing: CGFloat = 10
    /// Where the line begins: every row's text starts here.
    static var text: CGFloat { cell + spacing }
    /// Under a row whose rail runs on to the next.
    static let inRun: CGFloat = 10
    /// Under the last row of a run.
    static let afterRun: CGFloat = 14
    /// Under a prompt or the agent's prose.
    static let prose: CGFloat = 12
}

/// A row's meta: plain words, or a change's counts in the added and removed
/// colours.
struct RowMeta: Equatable {
    enum Ink: Equatable { case faint, added, removed, accent }
    struct Run: Equatable {
        let text: String
        let ink: Ink
    }

    var runs: [Run] = []

    init(_ text: String = "") {
        runs = text.isEmpty ? [] : [Run(text: text, ink: .faint)]
    }

    /// "+9 −14".
    static func change(added: UInt32, removed: UInt32) -> RowMeta {
        var meta = RowMeta()
        meta.runs = [
            Run(text: "+\(added)", ink: .added), Run(text: " ", ink: .faint),
            Run(text: "−\(removed)", ink: .removed),
        ]
        return meta
    }

    /// Where an agent stands: in the accent while it waits on the person,
    /// as everything that does is, and in the removed ink when it failed.
    static func standing(_ standing: AgentStanding) -> RowMeta {
        var meta = RowMeta()
        meta.runs = [Run(text: standing.words, ink: ink(standing))]
        return meta
    }

    /// What a group's agents come to, each standing inked as its own row's.
    static func group(_ state: GroupState) -> RowMeta {
        var meta = RowMeta()
        for (index, part) in ChatWords.subagentGroupParts(state).enumerated() {
            if index > 0 { meta.runs.append(Run(text: " · ", ink: .faint)) }
            meta.runs.append(Run(text: "\(part.count) \(part.standing.words)", ink: ink(part.standing)))
        }
        return meta
    }

    private static func ink(_ standing: AgentStanding) -> Ink {
        switch standing {
        case .needsYou: .accent
        case .failed: .removed
        case .running, .idle, .done, .stopped: .faint
        }
    }

    /// This meta with more words after it.
    func then(_ text: String) -> RowMeta {
        guard !text.isEmpty else { return self }
        guard !runs.isEmpty else { return RowMeta(text) }
        var meta = self
        meta.runs.append(Run(text: " · \(text)", ink: .faint))
        return meta
    }

    var isEmpty: Bool { runs.isEmpty }
    var string: String { runs.map(\.text).joined() }

    func attributed(_ design: Design) -> AttributedString {
        runs.reduce(into: AttributedString()) { text, run in
            var piece = AttributedString(run.text)
            piece.foregroundColor = switch run.ink {
            case .faint: design.inkFaint.color
            case .added: design.added.color
            case .removed: design.removed.color
            case .accent: design.accent.color
            }
            text += piece
        }
    }
}

/// The one row primitive: a glyph cell on the rail, then one line — the
/// verb in the text face, the subject in mono, the meta on the trailing edge
/// — then whatever the row says underneath: a one-line note, the person's
/// words in quotes, or the detail it opens to (for a command, how its output
/// ended).
struct GridRow: View {
    @Environment(\.design) private var design
    @Environment(\.dynamicTypeSize) private var typeSize
    enum SubjectFace { case mono, path, text }
    enum DetailFace { case mono, text }

    let kind: String
    let glyph: String
    var accented = false
    /// It went wrong: its glyph takes the removed ink.
    var failed = false
    var rail = RailJoin.none
    var verb = ""
    /// A verb that reports rather than acts, drawn a step quieter.
    var quiet = false
    var subject = ""
    var subjectFace = SubjectFace.mono
    var meta = RowMeta()
    /// Which end of a long subject is kept: a path keeps its file name, a
    /// command its start.
    var truncation: Text.TruncationMode = .tail
    var note: String?
    /// How the note reads aloud, when it should: a command under the words
    /// that describe it is said without its prompt sign.
    var spokenNote: String?
    var quote: String?
    /// An opened command's output, its last lines.
    var tail: StepTail?
    var detail: String?
    var detailFace = DetailFace.mono
    /// How many lines of the detail show; all of it when nil.
    var detailLines: Int?
    var below: AnyView?
    var opens = false
    var open = false
    /// The row opens another page, the chat of the agent it names, rather
    /// than its own detail: its trailing mark points onward.
    var pushes = false
    /// What the row reads as to the driving door, in place of open or
    /// folded.
    var value: String?
    var toggle: () -> Void = {}
    @Environment(\.unresolvedFailure) private var unresolvedFailure

    var body: some View {
        Group {
            if opens {
                // A one-line row is under 44 pt: its target reaches into the
                // gaps around it, which leaves the chat drawn as it was.
                Button(action: toggle) { layout.thumbTarget(y: GridRow.reach).frame(minHeight: 44) }
                    .buttonStyle(.amuxRow)
            } else {
                layout
            }
        }
        .accessibilityElement(children: .combine)
        .identified(
            "chat.row.\(kind)",
            label: [verb, subject, spokenNote ?? "", meta.string, quote ?? ""].filter { !$0.isEmpty }
                .joined(separator: ", "),
            value: value ?? (opens ? (open ? "open" : "folded") : nil))
        .reclaimingThumbTarget(y: opens ? GridRow.reach : 0)
        .padding(.bottom, rail.continues ? RowGrid.inRun : RowGrid.afterRun)
        .background(alignment: .topLeading) { railLine }
        .fixedSize(horizontal: false, vertical: true)
    }

    private static let reach: CGFloat = 12

    /// The hairline from under this row's glyph to the top of the next row's.
    @ViewBuilder private var railLine: some View {
        if rail.continues {
            GeometryReader { geometry in
                Path { path in
                    let x = RowGrid.cell / 2
                    path.move(to: CGPoint(x: x, y: RowGrid.cell - 2))
                    path.addLine(to: CGPoint(x: x, y: geometry.size.height))
                }
                .stroke(design.hairline.color, lineWidth: design.metrics.hairline)
            }
        }
    }

    private var layout: some View {
        HStack(alignment: .top, spacing: RowGrid.spacing) {
            Image(systemName: unresolvedFailure ? "xmark" : glyph)
                .font(.system(size: 11, weight: .semibold))
                .foregroundStyle(glyphInk)
                .frame(width: RowGrid.cell, height: RowGrid.cell)
            VStack(alignment: .leading, spacing: 3) {
                HStack(alignment: .firstTextBaseline, spacing: 8) {
                    if typeSize.isAccessibilitySize {
                        stacked
                    } else {
                        // A chevron after the line keeps the gap to it, so the
                        // line needs no clear space of its own there.
                        RowLine(trailing: opens ? 0 : RowLine.clearance) {
                            if !verb.isEmpty { verbText.lineLimit(1).rowLine(.verb) }
                            if !subject.isEmpty {
                                subjectText
                                    .lineLimit(1)
                                    .truncationMode(subjectFace == .text ? .tail : truncation)
                                    .rowLine(.subject)
                            }
                            if !meta.isEmpty { metaText.lineLimit(1).rowLine(.meta) }
                        }
                    }
                    if opens {
                        Image(systemName: pushes ? "chevron.right" : open ? "chevron.up" : "chevron.down")
                            .font(.system(size: 10, weight: .medium))
                            .foregroundStyle(design.inkFaint.color)
                    }
                }
                .frame(minHeight: RowGrid.cell)
                underneath
            }
        }
        .contentShape(Rectangle())
    }

    /// At an accessibility size the verb, its subject and the meta cannot
    /// share one line without each losing most of itself: a file name was
    /// cut to its extension. They stack, the subject wrapping to two lines
    /// before it loses its middle.
    private var stacked: some View {
        VStack(alignment: .leading, spacing: 2) {
            if !verb.isEmpty { verbText.fixedSize(horizontal: false, vertical: true) }
            if !subject.isEmpty {
                subjectText
                    .lineLimit(2)
                    .truncationMode(subjectFace == .text ? .tail : truncation)
            }
            if !meta.isEmpty { metaText.fixedSize(horizontal: false, vertical: true) }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    private var glyphInk: Color {
        if unresolvedFailure || failed { return design.removed.color }
        return accented ? design.accent.color : design.inkFaint.color
    }

    private var verbText: some View {
        Text(verb)
            .designFont(.detail, design)
            .foregroundStyle(
                unresolvedFailure ? design.removed.color
                    : quiet ? design.inkMuted.color : design.ink.color)
    }

    private var subjectText: some View {
        Text(subject)
            .designFont(subjectFace == .text ? .detail : .monoSmall, design)
            .foregroundStyle(subjectFace == .path ? design.ink.color : design.inkMuted.color)
    }

    private var metaText: some View {
        Text(meta.attributed(design))
            .designFont(.caption, design)
            // Usually a measured duration: a compared screenshot masks it.
            .reported("chat.row.meta.volatile")
    }

    @ViewBuilder private var underneath: some View {
        if let note {
            Text(note)
                .designFont(.monoSmall, design)
                .foregroundStyle(design.inkFaint.color)
                .lineLimit(1)
        }
        if let quote {
            Text("“\(quote)”")
                .designFont(.detail, design)
                .foregroundStyle(design.inkMuted.color)
                .lineLimit(2)
                .fixedSize(horizontal: false, vertical: true)
        }
        if let tail {
            VStack(alignment: .leading, spacing: 1) {
                if tail.trimmed {
                    Text(String(localized: "… earlier output trimmed"))
                        .designFont(.monoSmall, design)
                        .foregroundStyle(design.inkFaint.color)
                }
                if tail.earlier > 0 {
                    Text(ChatWords.earlierLines(tail.earlier))
                        .designFont(.monoSmall, design)
                        .foregroundStyle(design.inkFaint.color)
                }
                Text(tail.lines.joined(separator: "\n"))
                    .designFont(.monoSmall, design)
                    .foregroundStyle(failed ? design.removed.color : design.inkMuted.color)
                    .fixedSize(horizontal: false, vertical: true)
                    .textSelection(.enabled)
            }
        }
        if let detail {
            Text(detail)
                .designFont(detailFace == .text ? .detail : .monoSmall, design)
                .foregroundStyle(detailFace == .text ? design.ink.color : design.inkMuted.color)
                .lineLimit(detailLines)
                .fixedSize(horizontal: false, vertical: true)
                .textSelection(.enabled)
        }
        if let below { below }
    }
}

/// One line of a grid row: a verb, the thing it acted on, and the meta on
/// the trailing edge, all on one baseline.
///
/// A stack gives a line that does not fit to whichever text has the layout
/// priority, and the other is squeezed to nothing. Neither can afford that
/// here: a tool's meta can be a whole sentence, and a long command must not
/// push off the "exit 1" that says how it went. So the subject is served
/// first and the meta gives up width until it is down to three fifths of the
/// contested line; below that the two truncate together, the subject giving
/// way first as it does in the terminal.
struct RowLine: Layout {
    enum Role: Int { case verb, subject, meta }

    struct RoleKey: LayoutValueKey {
        static let defaultValue = Role.verb
    }

    /// The most of a contested line the trailing meta may hold: enough for
    /// "exit 101 · 5s" or "12s · this session" beside a long command.
    static let metaShare: CGFloat = 0.6
    /// Between the verb and the subject.
    private let spacing: CGFloat = 7
    /// The clear space between the subject and the meta.
    private let gap: CGFloat = 16
    /// What a line with nothing on its trailing edge keeps there anyway.
    static let clearance: CGFloat = 8
    /// What this line keeps clear at its trailing edge when it has no meta.
    private let trailing: CGFloat

    init(trailing: CGFloat = RowLine.clearance) {
        self.trailing = trailing
    }

    static func split(
        content: CGFloat, subject: CGFloat, meta: CGFloat
    ) -> (subject: CGFloat, meta: CGFloat) {
        guard content > 0 else { return (0, 0) }
        guard subject + meta > content else { return (subject, meta) }
        let allowed = max(content - subject, content * metaShare)
        let meta = min(meta, allowed)
        return (min(subject, content - meta), meta)
    }

    struct Cache {
        var roles: [Role] = []
        var idealWidths: [CGFloat] = []
        var verbIndex: Int?
        var subjectIndex: Int?
        var metaIndex: Int?
        var fixedSpacing: CGFloat = 0
        var hasLayout = false
        var lastAvailable: CGFloat?
        var widths: [CGFloat?] = []
        var baselines: [CGFloat] = []
        var ascent: CGFloat = 0
        var descent: CGFloat = 0
    }

    func makeCache(subviews: Subviews) -> Cache {
        var cache = Cache()
        updateCache(&cache, subviews: subviews)
        return cache
    }

    func updateCache(_ cache: inout Cache, subviews: Subviews) {
        let count = subviews.count
        cache.roles.removeAll(keepingCapacity: true)
        cache.roles.reserveCapacity(count)
        cache.idealWidths.removeAll(keepingCapacity: true)
        cache.idealWidths.reserveCapacity(count)
        cache.verbIndex = nil
        cache.subjectIndex = nil
        cache.metaIndex = nil
        for (index, subview) in subviews.enumerated() {
            let role = subview[RoleKey.self]
            cache.roles.append(role)
            cache.idealWidths.append(subview.sizeThatFits(.unspecified).width)
            switch role {
            case .verb: cache.verbIndex = index
            case .subject: cache.subjectIndex = index
            case .meta: cache.metaIndex = index
            }
        }
        cache.fixedSpacing = (cache.verbIndex != nil && cache.subjectIndex != nil ? spacing : 0)
            + (cache.metaIndex != nil ? gap : trailing)
        cache.hasLayout = false
    }

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout Cache) -> CGSize {
        computeLayout(subviews, within: proposal.width, cache: &cache)
        var line = cache.fixedSpacing
        for width in cache.widths {
            if let width { line += width }
        }
        return CGSize(
            width: proposal.width.map { $0.isFinite ? $0 : line } ?? line,
            height: cache.ascent + cache.descent)
    }

    func placeSubviews(
        in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout Cache
    ) {
        if !cache.hasLayout || cache.lastAvailable != bounds.width {
            computeLayout(subviews, within: bounds.width, cache: &cache)
        }
        var leading = bounds.minX
        for (index, subview) in subviews.enumerated() {
            guard let width = cache.widths[index] else { continue }
            let role = cache.roles[index]
            let x = role == .meta ? bounds.maxX - width : leading
            if role != .meta { leading = x + width + spacing }
            let size = ProposedViewSize(width: width, height: nil)
            subview.place(
                at: CGPoint(x: x, y: bounds.minY + cache.ascent - cache.baselines[index]),
                anchor: .topLeading, proposal: size)
        }
    }

    private func computeLayout(_ subviews: Subviews, within available: CGFloat?, cache: inout Cache) {
        let count = subviews.count
        cache.widths.removeAll(keepingCapacity: true)
        cache.widths.reserveCapacity(count)
        for _ in 0..<count { cache.widths.append(nil) }
        if let verb = cache.verbIndex { cache.widths[verb] = cache.idealWidths[verb] }
        if let subject = cache.subjectIndex { cache.widths[subject] = cache.idealWidths[subject] }
        if let meta = cache.metaIndex { cache.widths[meta] = cache.idealWidths[meta] }

        if let available, available.isFinite {
            let hasSubject = cache.subjectIndex != nil
            let lead = hasSubject ? (cache.verbIndex.map { cache.idealWidths[$0] + spacing } ?? 0) : 0
            let mainIndex = cache.subjectIndex ?? cache.verbIndex
            switch (mainIndex, cache.metaIndex) {
            case let (.some(main), .some(meta)):
                let content = max(0, available - lead - gap)
                let share = Self.split(
                    content: content, subject: cache.idealWidths[main], meta: cache.idealWidths[meta])
                cache.widths[main] = share.subject
                cache.widths[meta] = share.meta
            case let (.some(main), .none):
                cache.widths[main] = min(cache.idealWidths[main], max(0, available - lead - trailing))
            case let (.none, .some(meta)):
                cache.widths[meta] = min(cache.idealWidths[meta], max(0, available - gap))
            case (.none, .none):
                break
            }
            if hasSubject, let verb = cache.verbIndex {
                cache.widths[verb] = min(cache.idealWidths[verb], max(0, available - trailing))
            }
        }

        cache.baselines.removeAll(keepingCapacity: true)
        cache.baselines.reserveCapacity(count)
        var ascent: CGFloat = 0
        var descent: CGFloat = 0
        for (index, subview) in subviews.enumerated() {
            let dimensions = subview.dimensions(in: ProposedViewSize(width: cache.widths[index], height: nil))
            let baseline = dimensions[.firstTextBaseline]
            cache.baselines.append(baseline)
            ascent = max(ascent, baseline)
            descent = max(descent, dimensions.height - baseline)
        }
        cache.ascent = ascent
        cache.descent = descent
        cache.lastAvailable = available
        cache.hasLayout = true
    }
}

extension View {
    /// Says which of a row line's three texts this one is.
    func rowLine(_ role: RowLine.Role) -> some View {
        layoutValue(key: RowLine.RoleKey.self, value: role)
    }
}


/// What the person said, in a bubble set in from the leading edge.
struct PromptBubble: View {
    @Environment(\.design) private var design
    @Environment(\.reportsIdentifiedElements) private var reportsElements
    let text: [ProsePart]
    var steered = false

    var body: some View {
        HStack {
            Spacer(minLength: 44)
            VStack(alignment: .trailing, spacing: 6) {
                SegmentsView(segments: text)
                    .padding(.horizontal, 14)
                    .padding(.vertical, 10)
                    .background {
                        RoundedRectangle(
                            cornerRadius: design.metrics.controlRadius + 3, style: .continuous)
                        .fill(design.sunken.color)
                    }
                if steered {
                    Text("steered")
                        .designFont(.caption, design)
                        .foregroundStyle(design.inkFaint.color)
                }
            }
        }
        // Combining drops the children that are buttons, as a sent review's
        // chip is, so the words are said here whole, every chip among them,
        // and the caption under a steered prompt after them.
        .accessibilityElement(children: .combine)
        .accessibilityLabel(
            steered
                ? "\(ChatWords.spoken(of: text)), \(String(localized: "steered"))"
                : ChatWords.spoken(of: text))
        .identified(
            "chat.row.prompt", label: reportsElements ? ChatWords.text(of: text) : nil,
            value: steered ? "steered" : nil)
    }
}

/// Text with attachment chips at their places.
struct SegmentsView: View {
    @Environment(\.design) private var design
    let segments: [ProsePart]

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            ForEach(Array(segments.enumerated()), id: \.offset) { _, segment in
                switch segment {
                case .text(let markdown):
                    if !markdown.source.allSatisfy(\.isWhitespace) {
                        Prose(markdown: markdown, inBubble: true)
                    }
                case .attachment(let view):
                    MessageAttachment(view: view)
                }
            }
        }
    }
}

/// An attachment as the composer and the rows show it: its name and size,
/// and a photo's thumbnail once its bytes are here.
public struct AttachmentChip: View {
    @Environment(\.design) private var design
    @Environment(\.dynamicTypeSize) private var typeSize
    /// The remove mark grows with the chip's words.
    @ScaledMetric(relativeTo: .caption) private var removeGlyph: CGFloat = 10
    let view: AttachmentView
    let bytes: (BlobRef) -> Data?
    var remove: (() -> Void)?

    public init(
        view: AttachmentView, bytes: @escaping (BlobRef) -> Data? = { _ in nil },
        remove: (() -> Void)? = nil
    ) {
        self.view = view
        self.bytes = bytes
        self.remove = remove
    }

    public var body: some View {
        HStack(spacing: 7) {
            if case .image(let blob) = view, let image = Thumbnail.image(blob, bytes: bytes) {
                image.resizable().scaledToFill()
                    .frame(width: 28, height: 28)
                    .clipShape(RoundedRectangle(cornerRadius: 6, style: .continuous))
            } else {
                Image(systemName: ChatWords.chipGlyph(view))
                    .font(.system(size: 12, weight: .medium))
                    .foregroundStyle(design.inkMuted.color)
            }
            words
            if let remove {
                // The mark is drawn small, but a thumb finds it: its target
                // is grown to 44 points around it, whatever the text size.
                let reach = max(0, (44 - removeGlyph) / 2).rounded(.up)
                Button(action: remove) {
                    Image(systemName: "xmark")
                        .font(.system(size: removeGlyph, weight: .semibold))
                        .foregroundStyle(design.inkFaint.color)
                        .frame(width: removeGlyph, height: removeGlyph)
                        .thumbTarget(x: reach, y: reach)
                }
                .buttonStyle(.amuxControl)
                .accessibilityLabel("Remove")
                .identified("chat.attachment.remove", label: "Remove")
                .reclaimingThumbTarget(x: reach, y: reach)
            }
        }
        .padding(.horizontal, 9)
        .padding(.vertical, 5)
        .background {
            Capsule().fill(design.raised.color)
                .overlay(Capsule().strokeBorder(design.hairline.color, lineWidth: 1))
        }
        .identified("chat.attachment", label: ChatWords.chip(view))
    }
}

extension AttachmentChip {
    /// The chip's words, read out as the one phrase they are, however many
    /// texts draw them.
    private var words: some View {
        wordsLaidOut
            .accessibilityElement(children: .ignore)
            .accessibilityLabel(ChatWords.chip(view))
    }

    /// The name, cut in its middle so its extension stays, and what it
    /// measures, never cut. At an accessibility size the name may take two
    /// lines and the size goes under it.
    @ViewBuilder
    private var wordsLaidOut: some View {
        let (name, detail) = ChatWords.chipParts(view)
        if typeSize.isAccessibilitySize {
            VStack(alignment: .leading, spacing: 1) {
                Text(verbatim: name)
                    .lineLimit(2)
                    .truncationMode(.middle)
                if !detail.isEmpty {
                    Text(verbatim: detail)
                        .foregroundStyle(design.inkFaint.color)
                        .lineLimit(1)
                }
            }
            .designFont(.caption, design)
            .foregroundStyle(design.inkMuted.color)
            .fixedSize(horizontal: false, vertical: true)
        } else {
            HStack(spacing: 0) {
                Text(verbatim: name)
                    .lineLimit(1)
                    .truncationMode(.middle)
                if !detail.isEmpty {
                    Text(verbatim: " · " + detail)
                        .lineLimit(1)
                        .fixedSize()
                }
            }
            .designFont(.caption, design)
            .foregroundStyle(design.inkMuted.color)
        }
    }
}

/// What the agent said, as markdown: the blocks its row carries, parsed
/// by the shared view layer when the row was built.
struct ProseRow: View {
    @Environment(\.design) private var design
    @Environment(\.reportsIdentifiedElements) private var reportsElements
    let text: [ProsePart]
    let streaming: Bool
    let workingNote: Bool

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            ForEach(Array(text.enumerated()), id: \.offset) { index, part in
                switch part {
                case .text(let markdown):
                    // Only the last of a streaming message's words are
                    // still arriving.
                    Prose(
                        markdown: markdown, muted: workingNote,
                        streaming: streaming && index == text.count - 1)
                case .attachment(let view):
                    MessageAttachment(view: view)
                }
            }
        }
        .identified(
            "chat.row.prose", label: reportsElements ? ChatWords.text(of: text) : nil,
            value: streaming ? "streaming" : (workingNote ? "working-note" : "final"))
    }
}

/// Markdown, rendered: headings, paragraphs, lists, quotes, rules, code
/// and tables that scroll sideways.
struct Prose: View {
    @Environment(\.design) private var design
    let markdown: Markdown
    var muted = false
    /// Whether the text is still arriving, so a code block it ends inside
    /// is the one still being written.
    var streaming = false
    /// A heading drawn above the document, for text whose title arrives
    /// apart from it, such as a plan's.
    var title: String?
    /// In your message's bubble: only as wide as its words.
    var inBubble = false

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            if let title {
                ProseBlockView(
                    design: design, block: .heading(level: 1, text: [InlineRun(title)]), muted: muted
                ).equatable()
            }
            ProseBlocks(design: design, blocks: markdown.blocks, muted: muted, streaming: streaming)
        }
        .frame(maxWidth: inBubble ? nil : .infinity, alignment: .leading)
        .tint(design.accent.color)
        // The blocks arrive parsed, so prose is drawn in its first frame;
        // the catalogue still waits on this before it photographs a row.
        .reported("chat.prose.render", value: "rendered")
    }
}

extension InlineRun {
    /// Words of the app's own, in no style.
    init(_ words: String) {
        self.init(text: words, strong: false, emphasis: false, strikethrough: false, code: false, link: nil)
    }
}

/// Blocks one under another: a document's, a quote's or a list item's.
private struct ProseBlocks: View {
    let design: Design
    let blocks: [ProseBlock]
    let muted: Bool
    var streaming = false
    var spacing: CGFloat = 12

    var body: some View {
        VStack(alignment: .leading, spacing: spacing) {
            ForEach(Array(blocks.enumerated()), id: \.offset) { index, block in
                ProseBlockView(
                    design: design, block: block, muted: muted,
                    streaming: streaming && index == blocks.count - 1
                ).equatable()
            }
        }
    }
}

private struct ProseBlockView: View, Equatable {
    let design: Design
    let block: ProseBlock
    let muted: Bool
    var streaming = false

    private var ink: Color { muted ? design.inkMuted.color : design.ink.color }

    var body: some View {
        switch block {
        case .heading(let level, let text):
            inlineText(text)
                .font(heading(Int(level)))
                .foregroundStyle(ink)
                .fixedSize(horizontal: false, vertical: true)
        case .paragraph(let text):
            inlineText(text)
                .designFont(.body, design)
                .foregroundStyle(ink)
                .lineSpacing(4)
                .fixedSize(horizontal: false, vertical: true)
                .textSelection(.enabled)
        case .list(let ordered, let start, _, let items):
            // One grid, so the marker column is as wide as the list's widest
            // marker and every item's words start at one edge, wrapped
            // lines hanging under them: `9.` stands over `10.`, numbers
            // right-aligned. A nested list sits in its item's words, so the
            // marker column indents it.
            let markers = ProseText.markers(ordered: ordered, start: start, items: items)
            Grid(alignment: .leadingFirstTextBaseline, horizontalSpacing: 8, verticalSpacing: 6) {
                ForEach(Array(items.enumerated()), id: \.offset) { index, item in
                    // SwiftUI's, not this package's chat-grid row.
                    SwiftUI.GridRow {
                        Text(markers[index])
                            .foregroundStyle(design.inkFaint.color)
                            .fixedSize()
                            .gridColumnAlignment(.trailing)
                            .accessibilityLabel(Self.taskLabel(item.task) ?? markers[index])
                        // The words take the rest of the row. Left flexible,
                        // the grid shares the width out between the columns
                        // and an item's words wrap in a column half the row.
                        ProseBlocks(
                            design: design, blocks: item.blocks, muted: muted || item.task == true,
                            streaming: streaming && index == items.count - 1, spacing: 6
                        )
                        .frame(maxWidth: .infinity, alignment: .leading)
                    }
                }
            }
            .designFont(.body, design)
        case .code(let language, let code, let closed):
            CodeBlock(language: language.isEmpty ? nil : language, text: code, streaming: streaming && !closed)
        case .quote(let blocks):
            HStack(alignment: .top, spacing: 10) {
                Capsule().fill(design.inkFaint.color.opacity(0.45)).frame(width: 2.5)
                ProseBlocks(design: design, blocks: blocks, muted: true, streaming: streaming, spacing: 4)
            }
            .fixedSize(horizontal: false, vertical: true)
        case .table(let alignments, let header, let rows):
            ScrollView(.horizontal) {
                VStack(alignment: .leading, spacing: 0) {
                    tableLine(header, alignments, emphasis: true)
                    ForEach(Array(rows.enumerated()), id: \.offset) { _, row in
                        Rectangle().fill(design.hairline.color)
                            .frame(height: design.metrics.hairline)
                        tableLine(row, alignments, emphasis: false)
                    }
                }
                .background {
                    let shape = RoundedRectangle(
                        cornerRadius: design.metrics.controlRadius, style: .continuous)
                    shape.fill(design.sunken.color.opacity(0.6))
                        .overlay(shape.strokeBorder(design.hairline.color, lineWidth: 1))
                }
            }
            .scrollIndicators(.hidden)
        case .rule:
            Rectangle().fill(design.hairline.color).frame(height: design.metrics.hairline)
        }
    }

    /// A task's glyph read as words; nil for any other item's marker.
    private static func taskLabel(_ task: Bool?) -> String? {
        switch task {
        case .some(true): String(localized: "Done")
        case .some(false): String(localized: "Not done")
        case .none: nil
        }
    }

    private func tableLine(_ cells: [[InlineRun]], _ alignments: [TableAlign], emphasis: Bool) -> some View {
        HStack(alignment: .top, spacing: 0) {
            ForEach(Array(cells.enumerated()), id: \.offset) { index, cell in
                inlineText(cell)
                    .designFont(emphasis ? .caption : .monoSmall, design)
                    .foregroundStyle(emphasis ? design.inkMuted.color : design.ink.color)
                    .frame(width: index == 0 ? 146 : 128, alignment: Self.alignment(alignments, index))
                    .padding(.horizontal, 10)
                    .padding(.vertical, 8)
            }
        }
    }

    private static func alignment(_ alignments: [TableAlign], _ column: Int) -> Alignment {
        switch column < alignments.count ? alignments[column] : .none {
        case .center: .center
        case .right: .trailing
        case .left, .none: .leading
        }
    }

    private func inlineText(_ runs: [InlineRun]) -> Text {
        if runs.isEmpty { return Text(verbatim: "") }
        if runs.count == 1, let only = runs.first,
            !only.strong, !only.emphasis, !only.strikethrough, !only.code, only.link == nil
        {
            return Text(verbatim: only.text)
        }
        return Text(design.inline(runs))
    }

    private func heading(_ level: Int) -> Font {
        BundledFonts.register()
        let size: CGFloat = level == 1 ? 21 : (level == 2 ? 18 : 15.5)
        return .custom(design.faces.display, size: size, relativeTo: level == 1 ? .title3 : .headline)
            .weight(.semibold)
    }
}


/// A fenced block: its language over its code, the code coloured by kind of
/// token as the shared view colours it. It draws what it has at once, plain
/// until the first colours come back, and its task asks again while they
/// are unsettled.
private struct CodeBlock: View {
    @Environment(\.design) private var design
    @Environment(\.codeHighlighting) private var highlighting
    let language: String?
    let text: String
    /// The block still being written: the open fence of text still
    /// arriving.
    let streaming: Bool
    @State private var answer: HighlightedCode?
    @State private var built = BuiltCode()

    private var request: CodeHighlighting.Request {
        .block(code: text, info: language ?? "", streaming: streaming)
    }

    private var code: AttributedString {
        let request = request
        let colours = highlighting.kept(request) ?? answer
        return built.text(for: request, colours, design: design) {
            let lines = CodeText.lines(text)
            let runs = colours?.runs(lines) ?? HighlightedCode.plain(lines)
            return CodeText.attributed(lines: runs) { design.ink($0).color }
        }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            if let language, !language.isEmpty {
                Text(language)
                    .designFont(.sectionTitle, design)
                    .foregroundStyle(design.inkFaint.color)
                    .padding(.horizontal, 12)
                    .padding(.top, 8)
            }
            ScrollView(.horizontal) {
                Text(code)
                    .designFont(.mono, design)
                    .foregroundStyle(design.ink.color)
                    .textSelection(.enabled)
                    .fixedSize()
                    .padding(.horizontal, 12)
                    .padding(.vertical, 10)
            }
            .scrollIndicators(.hidden)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .background {
            let shape = RoundedRectangle(
                cornerRadius: design.metrics.controlRadius, style: .continuous)
            shape.fill(design.sunken.color)
                .overlay(shape.strokeBorder(design.hairline.color, lineWidth: 1))
        }
        .task(id: request) { await highlighting.follow(request) { answer = $0 } }
    }
}

/// A code block's text as last built, kept until its code, colours, or theme
/// change.
@MainActor
private final class BuiltCode {
    private var request: CodeHighlighting.Request?
    private var colours: HighlightedCode?
    private var design: Design?
    private var text: AttributedString?

    func text(
        for request: CodeHighlighting.Request, _ colours: HighlightedCode?, design: Design,
        build: () -> AttributedString
    ) -> AttributedString {
        if let text, request == self.request, colours == self.colours, design == self.design {
            return text
        }
        let text = build()
        (self.request, self.colours, self.design, self.text) = (request, colours, design, text)
        return text
    }
}

/// A rule across the chat with what it marks written into it, the words
/// starting where every row's text starts.
private struct FeedRule: View {
    @Environment(\.design) private var design
    let kind: String
    let label: String

    var body: some View {
        HStack(spacing: RowGrid.spacing) {
            Rectangle().fill(design.hairline.color)
                .frame(width: RowGrid.cell, height: design.metrics.hairline)
            // The label wins the width over the trailing rule, which only fills what is left.
            Text(label)
                .designFont(.caption, design)
                .foregroundStyle(design.inkFaint.color)
                .lineLimit(1)
                .layoutPriority(1)
            Rectangle().fill(design.hairline.color).frame(height: design.metrics.hairline)
        }
        .padding(.top, 4)
        .padding(.bottom, RowGrid.afterRun)
        .accessibilityElement(children: .combine)
        .identified("chat.row.\(kind)", label: label)
    }
}

/// An opened command's output as the terminal shows a step's end: its last
/// lines, with how many came before them.
struct StepTail: Equatable {
    let lines: [String]
    /// The output's lines in all, of which `lines` are the last.
    let total: Int
    /// The output's start was dropped where it was recorded.
    let trimmed: Bool

    var earlier: Int { max(0, total - lines.count) }
}

/// A finished turn's line, between what opened it and its answer: "Worked
/// for 1m 31s ›" over a hairline, as Codex folds a turn. A tap opens the
/// turn's work under it, and closes it again; while the work loads, or when
/// its device cannot be reached, it says so beside the words. A failed
/// turn's line takes the removed ink, and the failure's words follow it.
struct TurnLineRow: View {
    let line: TurnLine
    let host: String
    let toggle: () -> Void

    var body: some View {
        FoldLineRow(
            words: ChatWords.turnLine(line), failed: line.outcome == .failed, open: line.open,
            state: ChatWords.turnLineState(line, host: host),
            value: FoldLineRow.value(
                open: line.open, loading: line.loading, unreachable: line.unreachable, failed: line.failed),
            // Named by its turn, so a reader can open one turn among
            // several; its words, which carry a measured duration, under one
            // name for every line, which a compared screenshot masks.
            identifier: "chat.row.turn-line:\(line.turn)", wordsIdentifier: "chat.row.turn-line",
            hint: line.open ? String(localized: "Hides the turn’s work") : String(localized: "Shows the turn’s work"),
            toggle: toggle)
    }
}

/// The running turn's earlier work, folded to one line between what opened
/// the turn and its newest steps ("Earlier work ›"): a tap draws the rest
/// of the turn under it, and folds it again.
struct EarlierWorkRow: View {
    let open: Bool
    let loading: Bool
    let unreachable: Bool
    let failed: Bool
    let host: String
    let toggle: () -> Void

    var body: some View {
        FoldLineRow(
            words: ChatWords.earlierWork, failed: false, open: open,
            state: ChatWords.readingState(unreachable: unreachable, failed: failed, loading: loading, host: host),
            value: FoldLineRow.value(open: open, loading: loading, unreachable: unreachable, failed: failed),
            identifier: "chat.row.earlier-work", wordsIdentifier: nil,
            hint: open ? String(localized: "Hides the earlier work") : String(localized: "Shows the earlier work"),
            toggle: toggle)
    }
}

/// A line over a hairline that folds work away under it, with a chevron
/// that turns as it opens and what keeps it from opening beside it.
struct FoldLineRow: View {
    @Environment(\.design) private var design
    let words: String
    /// Drawn in the failure's ink.
    let failed: Bool
    let open: Bool
    let state: String?
    let value: String
    let identifier: String
    /// The name the words are reported under on their own, when they are.
    let wordsIdentifier: String?
    let hint: String
    let toggle: () -> Void

    static func value(open: Bool, loading: Bool, unreachable: Bool, failed: Bool) -> String {
        unreachable ? "unreachable" : failed ? "failed" : loading ? "loading" : open ? "open" : "folded"
    }

    var body: some View {
        // The rule runs under the line, as the Mac draws it, closing what
        // the turn's opener began before its answer.
        VStack(alignment: .leading, spacing: 0) {
            Button(action: toggle) {
                HStack(spacing: 6) {
                    Text(words)
                        .designFont(.detail, design)
                        .foregroundStyle(failed ? design.removed.color : design.inkMuted.color)
                        .lineLimit(1)
                    Image(systemName: "chevron.right")
                        .font(.system(size: 10, weight: .semibold))
                        .foregroundStyle(design.inkFaint.color)
                        .rotationEffect(.degrees(open ? 90 : 0))
                    if let state {
                        Text(state)
                            .designFont(.caption, design)
                            .foregroundStyle(design.inkFaint.color)
                            .lineLimit(1)
                    }
                    Spacer(minLength: 0)
                }
                .frame(minHeight: 44)
                .contentShape(Rectangle())
                // Across the row, so where it is reported doesn't move with
                // how wide the duration in the words is.
                .reported(wordsIdentifier ?? "", enabled: wordsIdentifier != nil)
            }
            .buttonStyle(.amuxRow)
            .accessibilityElement(children: .combine)
            .accessibilityHint(hint)
            .identified(
                identifier, label: [words, state ?? ""].filter { !$0.isEmpty }.joined(separator: ", "), value: value)
            Rectangle().fill(design.hairline.color)
                .frame(maxWidth: .infinity)
                .frame(height: design.metrics.hairline)
                .accessibilityHidden(true)
        }
        .padding(.bottom, RowGrid.afterRun)
    }
}

/// A finished turn's closing words, a failure's or a provider's exit,
/// under the row the feed hands them over on.
struct TurnClosingWords: View {
    @Environment(\.design) private var design
    let closing: TurnClosing

    var body: some View {
        Text(closing.words)
            .designFont(.detail, design)
            .foregroundStyle(closing.failed ? design.removed.color : design.inkMuted.color)
            .fixedSize(horizontal: false, vertical: true)
            .textSelection(.enabled)
            .padding(.bottom, 6)
            .identified("chat.row.turn-detail", label: closing.words)
    }
}

/// An ask that is the work, resolved in place on the grid: questions and
/// their answers, a plan and its verdict, a form, a link, an access grant, or
/// a dialog this build could not read.
private struct AskRowView: View {
    @Environment(\.design) private var design
    let ask: AskRow
    let rail: RailJoin
    let expanded: Bool
    let toggle: () -> Void

    var body: some View {
        switch ask {
        case .questions(let questions, let answers, let skipped, let resolution, let reply):
            questionsRow(questions, answers, skipped: Int(skipped), resolution, reply)
        case .plan(let body, let verdict, let mode, let modeName, let writing, let note, let title):
            // An open plan reads whole under its heading while the decision
            // stands in the composer's place; once decided it folds to its
            // heading and opens on a tap.
            let open = verdict == .open
            let sentBack = verdict == .sentBack && !(note ?? "").isEmpty
            GridRow(
                kind: "plan", glyph: "list.bullet.rectangle", accented: open,
                rail: rail, verb: planVerb(verdict), subject: sentBack ? "" : title ?? "",
                subjectFace: .text,
                meta: RowMeta(verdict == .approvedSwitching
                    ? String(localized: "switched to \(modeName.isEmpty ? mode : modeName)") : ""),
                quote: sentBack ? ChatWords.firstLine(note ?? "") : nil,
                below: open || expanded ? AnyView(planBody(title, body, writing: writing)) : nil,
                opens: !open, open: expanded, toggle: toggle)
        case .form(let server, let message, let fields, let resolution):
            GridRow(
                kind: "form", glyph: "list.bullet.clipboard", accented: resolution == .open,
                rail: rail, verb: formVerb(resolution, count: fields.count, server: server),
                subject: resolution == .answered ? server : "",
                detail: expanded && !message.isEmpty ? message : nil, detailFace: .text,
                opens: !message.isEmpty, open: expanded, toggle: toggle)
        case .link(let server, let message, let url, let resolution):
            GridRow(
                kind: "link", glyph: "link", accented: resolution == .open, rail: rail,
                verb: resolution == .answered
                    ? String(localized: "Opened link from")
                    : resolution == .open
                        ? String(localized: "Link from")
                        : ChatWords.resolution(resolution, answered: ""),
                subject: server, detail: expanded ? "\(message)\n\(url)" : nil,
                opens: true, open: expanded, toggle: toggle)
        case .grant(let reason, let read, let write, let network, let hosts, let resolution, let granted):
            let asked = access(read: read, write: write, network: network, hosts: hosts)
            GridRow(
                kind: "grant", glyph: "lock", accented: resolution == .open, rail: rail,
                verb: resolution == .answered && granted != nil
                    ? String(localized: "Granted")
                    : resolution == .open
                        ? String(localized: "Wants access")
                        : ChatWords.resolution(resolution, answered: String(localized: "Denied")),
                subject: granted.map {
                    access(read: $0.read, write: $0.write, network: $0.network, hosts: hosts)
                } ?? asked,
                meta: RowMeta(granted.map {
                    $0.forSession ? String(localized: "this session") : String(localized: "this turn")
                } ?? ""),
                detail: expanded && !reason.isEmpty ? reason : nil, detailFace: .text,
                opens: !reason.isEmpty, open: expanded, toggle: toggle)
        }
    }

    /// One question names itself on the line; several say how many. The
    /// answers sit in a card under the line: each question's header, then
    /// the picks as pills and a typed answer in quotes, then the note.
    /// Says what happened to the questions ("Answered 2 of 3 questions"),
    /// with each answer under it and "Skipped" where one was left. A reply
    /// instead lists only what was answered before it.
    private func questionsRow(
        _ questions: [QuestionView], _ answers: [AnswerView], skipped: Int, _ resolution: Resolution,
        _ reply: String?
    ) -> some View {
        let single = questions.count == 1
        let given = answers.count - skipped
        let some = resolution == .answered && skipped > 0
        var pairs = Array(zip(questions, answers))
        if resolution == .replied { pairs = pairs.filter { !$0.1.skipped } }
        return GridRow(
            kind: "question", glyph: "questionmark.circle", accented: resolution == .open,
            rail: rail,
            verb: some && given == 0
                ? String(localized: "Skipped")
                : ChatWords.resolution(resolution, answered: String(localized: "Answered")),
            subject: some && given > 0
                ? String(localized: "\(given) of \(questions.count) questions")
                : single ? "" : String(localized: "\(questions.count) questions"),
            subjectFace: .text,
            below: pairs.isEmpty && reply == nil ? nil : AnyView(answerCard(pairs, reply: reply)))
    }

    private func answerCard(_ pairs: [(QuestionView, AnswerView)], reply: String?) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            ForEach(Array(pairs.enumerated()), id: \.offset) { index, pair in
                if index > 0 {
                    Rectangle().fill(design.hairline.color).frame(height: design.metrics.hairline)
                }
                VStack(alignment: .leading, spacing: 3) {
                    Text(design.inline(pairs.count == 1 || pair.0.header.isEmpty ? pair.0.questionRuns : pair.0.headerRuns))
                        .designFont(.detail, design)
                        .foregroundStyle(design.inkMuted.color)
                        .fixedSize(horizontal: false, vertical: true)
                    answer(pair.1)
                    if let note = pair.1.note, !note.isEmpty {
                        Text(String(localized: "Note: \(ChatWords.firstLine(note))"))
                            .designFont(.detail, design)
                            .foregroundStyle(design.inkMuted.color)
                    }
                }
            }
            if let reply {
                Text(String(localized: "Replied: \(ChatWords.firstLine(reply))"))
                    .designFont(.detail, design)
                    .foregroundStyle(design.inkMuted.color)
            }
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 10)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background {
            let shape = RoundedRectangle(cornerRadius: design.metrics.controlRadius + 2, style: .continuous)
            shape.fill(design.raised.color)
                .overlay(shape.strokeBorder(design.hairline.color, lineWidth: 1))
        }
        .padding(.top, 4)
    }

    /// Several picks are pills; one pick is the answer itself, and words the
    /// person typed read in quotes.
    @ViewBuilder
    private func answer(_ answer: AnswerView) -> some View {
        if answer.hidden || answer.picked.count + (answer.other == nil ? 0 : 1) < 2 {
            Text(answer.picked.isEmpty ? AttributedString(ChatWords.answer(answer)) : design.inline(answer.pickedRuns[0]))
                .designFont(.bodyEmphasis, design)
                .italic(answer.picked.isEmpty && !answer.hidden)
                .foregroundStyle(design.ink.color)
                .fixedSize(horizontal: false, vertical: true)
        } else {
            HStack(spacing: 6) {
                ForEach(Array(answer.pickedRuns.enumerated()), id: \.offset) { _, pick in
                    Text(design.inline(pick))
                        .designFont(.detail, design)
                        .foregroundStyle(design.ink.color)
                        .lineLimit(1)
                        .padding(.horizontal, 9)
                        .padding(.vertical, 2)
                        .overlay(Capsule().strokeBorder(design.hairline.color, lineWidth: 1))
                }
                if let other = answer.other {
                    Text("“\(other)”")
                        .designFont(.detail, design)
                        .italic()
                        .foregroundStyle(design.ink.color)
                        .lineLimit(1)
                }
            }
        }
    }

    private func planBody(_ title: String?, _ body: Markdown, writing: Bool) -> some View {
        Prose(markdown: body, streaming: writing, title: title)
            .padding(12)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background {
                RoundedRectangle(cornerRadius: design.metrics.controlRadius, style: .continuous)
                    .fill(design.sunken.color)
            }
            .padding(.top, 4)
    }

    private func access(read: [String], write: [String], network: Bool, hosts: [String]) -> String {
        var parts: [String] = []
        if !write.isEmpty { parts.append(String(localized: "write \(write.joined(separator: ", "))")) }
        if !read.isEmpty { parts.append(String(localized: "read \(read.joined(separator: ", "))")) }
        if network {
            parts.append(hosts.isEmpty
                ? String(localized: "network")
                : String(localized: "network \(hosts.joined(separator: ", "))"))
        }
        return parts.joined(separator: " · ")
    }

    private func formVerb(_ resolution: Resolution, count: Int, server: String) -> String {
        switch resolution {
        case .answered:
            count == 1
                ? String(localized: "Sent 1 field to")
                : String(localized: "Sent \(count) fields to")
        case .open: String(localized: "\(server) needs details")
        default:
            String(localized: "\(ChatWords.resolution(resolution, answered: "")) \(server)’s form")
        }
    }

    private func planVerb(_ verdict: PlanVerdict) -> String {
        switch verdict {
        case .open: String(localized: "Plan proposed")
        case .approved, .approvedSwitching: String(localized: "Plan approved")
        case .sentBack: String(localized: "Plan sent back")
        case .dismissed: String(localized: "Plan dismissed")
        }
    }
}

extension EnvironmentValues {
    /// The step drawn is a failure its turn left unfixed, kept in view by a
    /// folded run: its mark and verb take the removed ink.
    @Entry var unresolvedFailure = false
    /// The chat's agent's host, as its rows name it.
    @Entry var chatHost = ""
}
