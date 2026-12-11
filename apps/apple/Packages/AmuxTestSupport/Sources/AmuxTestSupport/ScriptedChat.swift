import AmuxCore
import Foundation

/// A chat with no runtime behind it: rows, a frame, a card and what
/// surrounds them set by whoever builds it. The component catalogue draws the real chat views
/// from one, and a test drives a model through it. What the script changes
/// is gathered as the runtime gathers it, and handed to a model as one
/// delta by `deliver(to:)`.
///
/// It hands over a feed, as the runtime does: only the rows that draw,
/// each placed in its run, the sequence moved by splices between what it
/// last handed over and what draws now.
public final class ScriptedChat: ChatSource, @unchecked Sendable {
    private let lock = NSLock()
    private var ordered: [Row]
    private var current: ChatFrame
    private var card: AskCard?
    private var facts: Overview
    /// The changed files the overview lists once it asks for them.
    private var files: Changes?
    private var offered: SettingsView?
    /// How the agents the rows open stand, as the fleet would say.
    private var agents: ChatAgents
    private var images: [[UInt8]: Data]
    /// Attachments whose fetch has failed, and those asked for again.
    public var failedBlobs: Set<[UInt8]> {
        get { lock.withLock { failed } }
        set { lock.withLock { failed = newValue } }
    }
    public var retriedBlobs: [[UInt8]] {
        get { lock.withLock { retried } }
        set { lock.withLock { retried = newValue } }
    }
    private var failed: Set<[UInt8]> = []
    private var retried: [[UInt8]] = []
    private var pending = Pending()
    /// What was sent, in order, for a test to read back.
    public private(set) var sent: [Draft] = []
    /// The settings picks sent, in order.
    public private(set) var changed: [SettingChange] = []
    /// The jobs asked to stop, by their keys, in order.
    public private(set) var stoppedJobs: [String] = []
    /// The most rows the window holds while the reader follows: past it the
    /// oldest go as new ones arrive.
    public var cap = Int.max
    /// What asking for older rows comes to.
    public var paged: PageOutcome = .arrived(0)
    /// Whether asking for older rows waits for `answerPage()`, for a test
    /// that looks at the chat while its page is on the way.
    public var holdsPage = false
    private var heldPage: CheckedContinuation<Void, Never>?

    public init(
        rows: [Row], frame: ChatFrame, card: AskCard? = nil,
        strip: Surroundings = ScriptedChat.strip(), settings: SettingsView? = nil,
        agents: ChatAgents = ChatAgents(
            agents: [], groups: [],
            live: GroupState(
                agents: 0, running: 0, needsYou: 0, idle: 0, finished: 0, ended: 0, failed: 0, unknown: 0,
                summary: SubagentGroupSummary(total: 0, parts: [], standing: .done))),
        images: [[UInt8]: Data] = [:]
    ) {
        ordered = rows
        self.agents = agents
        current = strip.applied(to: frame)
        self.card = card
        facts = strip.overview
        files = strip.changes
        offered = settings
        self.images = images
    }

    // MARK: - Building values

    public static let agent = AgentKey(
        host: Array(repeating: 1, count: 16), agent: Array(repeating: 2, count: 16))

    /// A fixture's agent program, as a host would name it, and what an
    /// agent of that kind can do: Claude, Codex, and for an ACP agent
    /// OpenCode.
    public static func provider(of kind: Kind) -> (ProviderLabel, Capabilities) {
        switch kind {
        case .codex:
            (ProviderLabel(provider: "codex", name: "Codex"),
             Capabilities(
                stopsJob: true, resumable: true, sendsNow: true,
                images: true, passesUnknownCommands: false))
        case .acp:
            (ProviderLabel(provider: "opencode", name: "OpenCode"),
             Capabilities(
                stopsJob: false, resumable: true, sendsNow: false,
                images: true, passesUnknownCommands: true))
        case .claude, .unspecified:
            (ProviderLabel(provider: "claude", name: "Claude"),
             Capabilities(
                stopsJob: true, resumable: true, sendsNow: true,
                images: true, passesUnknownCommands: true))
        }
    }

    public static func frame(
        name: String = "refactor-auth", kind: Kind = .claude, phase: PhaseView = .idle,
        mode: Composer = .send, activity: Activity? = nil, caughtUp: Bool = true,
        hasOlder: Bool = false, queue: [QueuedRow] = [], underway: [SentPrompt] = [],
        refused: [RefusedPrompt] = [], reviewChip: ReviewChip? = nil
    ) -> ChatFrame {
        let (provider, capabilities) = provider(of: kind)
        return ChatFrame(
            agent: agent,
            name: name,
            provider: provider,
            capabilities: capabilities,
            phase: phase,
            exit: nil,
            composer: ComposerView(mode: mode, activity: activity),
            controls: ControlsSummary(model: nil, effort: nil, permission: nil, mode: nil),
            changes: nil,
            context: nil,
            signIn: nil,
            connection: .live,
            caughtUp: caughtUp,
            hasOlder: hasOlder,
            arrivalsHeld: false,
            queue: queue,
            underway: underway,
            refused: refused,
            askInput: nil,
            ended: nil,
            reviewChip: reviewChip)
    }

    /// The facts around a chat's rows: what the frame reports of the agent,
    /// and the overview.
    public struct Surroundings: Sendable {
        public var overview: Overview
        public var controls: ControlsSummary
        public var context: ContextView?
        public var signIn: SignInView?
        public var totals: ChangeTotals?
        /// What the overview lists once it asks for the changed files.
        public var changes: Changes?

        /// The frame reporting these facts.
        func applied(to frame: ChatFrame) -> ChatFrame {
            var frame = frame
            frame.controls = controls
            frame.context = context
            frame.signIn = signIn
            frame.changes = totals
            return frame
        }
    }

    public static func strip(
        tasks: TasksView? = nil, context: ContextView? = nil, model: String? = nil,
        effort: String? = nil, mode: String? = nil, limit: LimitReached? = nil,
        failedServers: [ServerView] = [], signIn: SignInView? = nil, background: UInt32? = nil,
        totals: ChangeTotals? = nil, changes: Changes? = nil
    ) -> Surroundings {
        let jobs = (0..<(background ?? 0)).map {
            JobRow(step: nil, command: "job \($0 + 1)", startedAtMs: 0, kind: .shell, stop: .unavailable)
        }
        return Surroundings(
            overview: Overview(
                tasks: tasks,
                jobs: jobs,
                failedServers: failedServers,
                limitReached: limit,
                changes: nil),
            controls: ControlsSummary(
                model: model,
                effort: effort,
                permission: mode.flatMap(Self.unusual),
                mode: nil),
            context: context, signIn: signIn, totals: totals, changes: changes)
    }

    /// A permission by its provider value as the controls summary carries
    /// it: only one that is not the provider's normal one.
    static func unusual(_ value: String) -> PermissionChoice? {
        let names = [
            "acceptEdits": "Accept edits", "plan": "Plan", "auto": "Auto",
            "bypassPermissions": "Bypass permissions", "read-only": "Read only",
            "full-access": "Full access",
        ]
        guard let name = names[value] else { return nil }
        return PermissionChoice(
            value: value, displayName: name, custom: false, current: true, unlisted: false,
            normal: false, neverAsks: value == "bypassPermissions" || value == "full-access",
            settable: true)
    }

    public static func row(
        _ id: String, _ order: UInt64, _ kind: RowKind, attention: Bool = false,
        decision: Decision? = nil, run: Run? = nil, opens: [UInt8]? = nil,
        group: SubagentGroup? = nil
    ) -> Row {
        // A scripted read names the file it read, as Claude's does.
        let reads: FileLink? = if case .explore(.read, let path, _, _) = kind { FileLink(path: path) } else { nil }
        return Row(
            id: id,
            order: order,
            atMs: 1_790_000_000_000 + Int64(order) * 1_000,
            kind: kind,
            run: run,
            placement: .own,
            decision: decision,
            attention: attention,
            opens: opens,
            reads: reads,
            group: group,
            closing: nil)
    }

    /// A finished turn's line, as the feed draws it between what opened the
    /// turn and its answer. `closing` is the words a turn that left no final
    /// message closes with, which its line carries.
    public static func turnLine(
        _ turn: UInt64, _ order: UInt64, outcome: TurnEnding = .completed, durationMs: Int64? = 91_000,
        closing: String? = nil, open: Bool = false, loading: Bool = false,
        unreachable: Bool = false, failed: Bool = false
    ) -> Row {
        var line = row(
            "turn-line:\(turn)", order,
            .turnLine(TurnLine(
                turn: turn,
                durationMs: durationMs,
                outcome: outcome,
                work: true,
                open: open,
                loading: loading,
                unreachable: unreachable,
                failed: failed)),
            attention: outcome == .failed)
        line.closing = closing.map { TurnClosing(words: $0, failed: outcome == .failed) }
        return line
    }

    /// Calls of one turn that each opened an agent, folded into one group
    /// as the shared view folds them: every call carries the group, which
    /// draws at the first.
    public static func group(_ rows: [Row]) -> [Row] {
        let calls = rows.filter { $0.opens != nil }
        guard let first = calls.first else { return rows }
        var agents: [[UInt8]] = []
        for call in calls where !agents.contains(call.opens!) { agents.append(call.opens!) }
        let group = SubagentGroup(first: first.id, agents: agents, open: false)
        return rows.map { row in
            var row = row
            if row.opens != nil { row.group = group }
            return row
        }
    }

    // MARK: - Changing it

    /// What moved since the last delta, beside the sequence, which is
    /// compared whole with what was last handed over.
    private struct Pending {
        var rows: [String] = []
        var session = false
        /// The review page moved.
        var review = false
    }

    /// The ids last handed over, which the next delta splices from.
    private var handed: [String] = []

    /// Rows arriving at the newest edge, as the session takes them: while
    /// the reader follows they join the rows and the next delta hands them
    /// over; in history they are held apart until the reader returns, and
    /// the frame says they are.
    public func append(_ rows: [Row]) {
        lock.withLock {
            if following {
                ordered.append(contentsOf: rows)
                trim()
            } else {
                held.append(contentsOf: rows)
                current.arrivalsHeld = true
                pending.session = true
            }
        }
    }

    private func trim() {
        if ordered.count > cap { ordered.removeFirst(ordered.count - cap) }
    }

    /// Puts rows before the oldest, as a page of older history lands, for
    /// the next delta to hand over.
    public func prepend(_ rows: [Row]) {
        lock.withLock {
            ordered.insert(contentsOf: rows, at: 0)
        }
    }

    /// Replaces rows in place, for the next delta to hand over.
    public func revise(_ rows: [Row]) {
        lock.withLock {
            for row in rows {
                if let index = ordered.firstIndex(where: { $0.id == row.id }) { ordered[index] = row }
            }
            pending.rows.append(contentsOf: rows.map(\.id))
        }
    }

    /// What moved since the last delta, as the runtime hands it over; nil
    /// when nothing did.
    public func delta() -> ChatDelta? {
        lock.withLock {
            defer { pending = Pending() }
            let drawn = feed()
            let ids = drawn.map(\.id)
            let splices = Self.splices(from: handed, to: ids)
            handed = ids
            let keys: KeysMoved? = splices.isEmpty ? nil : .splices(splices)
            // The rows inserted and those whose content moved, as the
            // runtime hands them over.
            let wanted = Set(pending.rows).union(splices.flatMap(\.inserted))
            let rows = drawn.filter { wanted.contains($0.id) }
            let review = pending.review ? reviewShown : nil
            guard keys != nil || !rows.isEmpty || pending.session || review != nil else { return nil }
            let session = pending.session
            return ChatDelta(
                chat: 0,
                keys: keys,
                rows: rows,
                frame: session ? current : nil,
                ask: session ? AskMoved(card: card) : nil,
                overview: session ? facts : nil,
                settings: session ? offered : nil,
                agents: session ? agents : nil,
                review: review,
                keptDraft: nil)
        }
    }

    /// Hands a model what moved since the last delta, if anything did.
    @MainActor
    public func deliver(to model: ChatModel) {
        if let delta = delta() { model.apply(delta) }
    }

    public func show(
        frame: ChatFrame? = nil, card: AskCard?? = nil, strip: Surroundings? = nil,
        settings: SettingsView? = nil, agents: ChatAgents? = nil
    ) {
        lock.withLock {
            if let frame { current = frame }
            if let agents { self.agents = agents }
            if let card { self.card = card }
            if let strip {
                facts = strip.overview
                files = strip.changes
                current = strip.applied(to: current)
            }
            if let settings { offered = settings }
            pending.session = true
        }
    }

    // MARK: - ChatSource

    public func opening() -> ChatDelta {
        lock.withLock {
            pending = Pending()
            handed = feed().map(\.id)
            return ChatDelta(
                chat: 0,
                keys: .reload(handed),
                rows: [],
                frame: current,
                ask: AskMoved(card: card),
                overview: facts,
                settings: offered,
                agents: agents,
                review: reviewShown,
                keptDraft: nil)
        }
    }

    /// Where the reader was last said to be, in order, for a test to read.
    public private(set) var follows: [Bool] = []
    private var following = true
    private var held: [Row] = []
    /// The runs the reader opened, by their newest step.
    private var openRuns: Set<String> = []
    /// The groups of calls the reader opened, by their first call.
    private var openGroups: Set<String> = []

    public func follow(_ following: Bool) {
        lock.withLock {
            follows.append(following)
            self.following = following
            guard following, !held.isEmpty else { return }
            ordered.append(contentsOf: held)
            trim()
            held = []
            current.arrivalsHeld = false
            pending.session = true
        }
    }

    public func rows(for keys: [String]) -> [Row] {
        lock.withLock {
            let wanted = Set(keys)
            return feed().filter { wanted.contains($0.id) }
        }
    }

    /// The rows that draw, in order, each as the shared fold leaves it.
    private func feed() -> [Row] {
        ordered.compactMap { row in
            if case .hidden = row.kind { return nil }
            return folding(row)
        }
    }

    /// A row as the shared fold leaves it, or nil when the fold holds it. A
    /// step's row comes placed as its run folded places it (see `run`):
    /// folded, the run draws only the steps placed apart and its newest;
    /// opened, every step, its oldest under the line that folds it again. A
    /// folded group of calls draws at its first call alone.
    private func folding(_ row: Row) -> Row? {
        var row = row
        if var group = row.group {
            group.open = openGroups.contains(group.first)
            row.group = group
            return !group.open && row.id != group.first ? nil : row
        }
        guard let run = row.run else { return row }
        if openRuns.contains(run.last) {
            let steps = ordered.filter { $0.run?.last == run.last }
            guard row.id == steps.first?.id else {
                row.placement = .own
                return row
            }
            var counts = Self.none
            var clauses: [RunClause] = []
            if case .folded(let all, let c, _) = steps.last?.placement {
                counts = all
                clauses = c
            }
            row.placement = .under(counts: counts, clauses: clauses, open: true)
            return row
        }
        if case .own = row.placement, run.recent != 0 { return nil }
        return row
    }

    private static let none = RunCounts(
        commands: 0, edits: 0, reads: 0, searches: 0, lists: 0, fetches: 0, subagents: 0, other: 0, denied: 0)

    /// The splices that take one sequence of ids to another, top first, as
    /// the shared feed finds them: the ids both hold stand in the same
    /// order, and the splices fall between them.
    static func splices(from before: [String], to after: [String]) -> [Splice] {
        guard before != after else { return [] }
        let inAfter = Set(after)
        let inBefore = Set(before)
        var splices: [Splice] = []
        var old = before[...]
        var new = after[...]
        var anchor: String?
        while true {
            var removed: [String] = []
            var inserted: [String] = []
            while let id = old.first, !inAfter.contains(id) {
                removed.append(id)
                old.removeFirst()
            }
            while let id = new.first, !inBefore.contains(id) {
                inserted.append(id)
                new.removeFirst()
            }
            if !removed.isEmpty || !inserted.isEmpty {
                splices.append(Splice(after: anchor, removed: removed, inserted: inserted))
            }
            guard let was = old.first, let id = new.first else { break }
            // A script never moves a row past another; were it to, the
            // change is one splice of everything.
            guard was == id else {
                return [Splice(after: nil, removed: before, inserted: after)]
            }
            anchor = id
            old.removeFirst()
            new.removeFirst()
        }
        return splices
    }

    /// Rows of one run of tool steps, each with its run and its place as
    /// the shared fold gives them while the run is folded: every row carries
    /// the run, only its two newest steps say how many follow, a finished
    /// run draws its line on its newest step, counting what the steps did,
    /// and a live run its newest step under what the rest did. `failed`
    /// names steps the turn left unfixed, which a finished run keeps in
    /// view.
    public static func run(
        _ rows: [Row], live: Bool = false, openBelow: Bool = false, failed: Set<String> = []
    ) -> [Row] {
        let steps = rows.filter { !passesThrough($0.kind) }
        guard let last = steps.last else { return rows }
        let total = UInt32(steps.count)
        let hidden = steps.count > 1 ? counted(steps.dropLast()) : nil
        return rows.map { row in
            var row = row
            let index = steps.firstIndex { $0.id == row.id }
            let after = index.map { total - 1 - UInt32($0) }
            let kept = !live && failed.contains(row.id)
            row.run = Run(
                last: last.id, steps: total, live: live, openBelow: openBelow, gapBelow: false,
                recent: after.flatMap { $0 < 2 ? $0 : nil })
            if row.id != last.id {
                row.placement = kept ? .kept : .own
            } else if live {
                row.placement = hidden.map { .under(counts: $0, clauses: [], open: false) } ?? .own
            } else {
                row.placement = .folded(counts: counted(steps[...]), clauses: [], kept: kept)
            }
            return row
        }
    }

    /// Inside a run of tool steps, this neither counts nor ends the run:
    /// thinking, a retry notice, and what no client draws.
    private static func passesThrough(_ kind: RowKind) -> Bool {
        switch kind {
        case .thinking, .error, .hidden: true
        default: false
        }
    }

    /// What steps did, as the shared fold counts them.
    private static func counted(_ steps: ArraySlice<Row>) -> RunCounts {
        var counts = RunCounts(
            commands: 0, edits: 0, reads: 0, searches: 0, lists: 0, fetches: 0, subagents: 0, other: 0,
            denied: 0)
        var edited = Set<String>()
        var read = Set<String>()
        for step in steps {
            if denied(step.kind) {
                counts.denied += 1
                continue
            }
            switch step.kind {
            case .command, .background: counts.commands += 1
            case .fileChange(let files, _):
                for file in files where edited.insert(file.path).inserted { counts.edits += 1 }
            case .explore(.read, let subject, _, _):
                if read.insert(subject).inserted { counts.reads += 1 }
            case .explore(.search, _, _, _), .explore(.webSearch, _, _, _): counts.searches += 1
            case .explore(.list, _, _, _): counts.lists += 1
            case .explore(.fetch, _, _, _): counts.fetches += 1
            case .subagent, .child: counts.subagents += 1
            case .hidden: break
            default: counts.other += 1
            }
        }
        return counts
    }

    /// A step refused before it ran, which the shared fold counts as denied
    /// and not as what it would have done.
    private static func denied(_ kind: RowKind) -> Bool {
        switch kind {
        case .toolCall(_, _, _, let state, _), .child(_, _, _, _, let state, _),
            .subagent(_, _, _, let state, _, _), .fileChange(_, let state),
            .command(_, _, let state, _, _, _, _, _), .explore(_, _, let state, _):
            state == .denied
        default: false
        }
    }

    public func send(_ draft: Draft) async -> Result<SendOutcome, RuntimeFailure> {
        lock.withLock { sent.append(draft) }
        return .success(SendOutcome(inputId: [1], state: .sent))
    }

    public func answer(_ ask: String, choice: Int, note: String?) async -> ActOutcome? { .done }
    public func answer(_ ask: String, responses: [QuestionResponse]) async -> ActOutcome? { .done }
    public func replyInstead(_ ask: String, text: String, soFar: [QuestionResponse]) async -> ActOutcome? { .done }
    /// Opens or closes a run by its newest step, for the next delta to hand
    /// its rows over; a script's runs do not grow.
    public func toggleRun(_ member: String) {
        lock.withLock {
            guard let last = ordered.first(where: { $0.id == member })?.run?.last else { return }
            if openRuns.remove(last) == nil { openRuns.insert(last) }
            pending.rows.append(contentsOf: ordered.filter { $0.run?.last == last }.map(\.id))
        }
    }
    /// Opens or closes the group `member` sits in, for the next delta to
    /// hand its calls over.
    public func toggleGroup(_ member: String) {
        lock.withLock {
            guard let first = ordered.first(where: { $0.id == member })?.group?.first else { return }
            if openGroups.remove(first) == nil { openGroups.insert(first) }
            pending.rows.append(contentsOf: ordered.filter { $0.group?.first == first }.map(\.id))
        }
    }
    /// The turns opened, by id: a script's turn lines are authored as they
    /// stand, and opening one only marks it so.
    public private(set) var toggledTurns: [UInt64] = []
    public func toggleTurn(_ turn: UInt64) {
        lock.withLock {
            toggledTurns.append(turn)
            guard let index = ordered.firstIndex(where: { $0.id == "turn-line:\(turn)" }),
                  case .turnLine(var line) = ordered[index].kind
            else { return }
            line.open.toggle()
            ordered[index].kind = .turnLine(line)
            pending.rows.append(ordered[index].id)
        }
    }
    public func answerForm(_ ask: String, values: [FormValue]) async -> ActOutcome? { .done }
    public func withdraw(_ input: [UInt8]) async -> ActOutcome? { .done }
    public func sendNow(_ input: [UInt8]) async -> ActOutcome? { .done }
    public func resend(_ input: [UInt8]) async -> SendOutcome? { nil }
    /// Forgets a prompt on its way or refused, as the session does.
    public func discard(_ input: [UInt8]) {
        lock.withLock {
            current.underway.removeAll { $0.inputId == input }
            current.refused.removeAll { $0.inputId == input }
            pending.session = true
        }
    }

    /// The words of a refused prompt, by its id: what a session keeps of
    /// what it sent.
    public var refusedWords: [[UInt8]: String] = [:]

    /// The words of the queued, underway or refused prompt with this id; a
    /// scripted chat holds no attachments behind its rows.
    public func draft(of input: [UInt8]) -> Draft? {
        let frame = lock.withLock { current }
        if let words = refusedWords[input] { return Draft(words: words, attachments: []) }
        let queued = frame.queue.first { $0.inputId == input }?.text.map { segment -> String? in
            if case .text(let text) = segment { text } else { nil }
        }
        let underway = frame.underway.first { $0.inputId == input }?.text.map { part -> String? in
            if case .text(let markdown) = part { markdown.source } else { nil }
        }
        return (queued ?? underway).map { words in
            Draft(words: words.compactMap { $0 }.joined(), attachments: [])
        }
    }
    public func interrupt() async -> ActOutcome? { .done }
    public func stopJob(_ key: String) async -> ActOutcome? {
        lock.withLock { stoppedJobs.append(key) }
        return .done
    }

    public func change(_ setting: SettingChange) async -> ActOutcome? {
        lock.withLock { changed.append(setting) }
        return .done
    }
    public func resume(with draft: Draft) async -> ActOutcome? { .done }
    public func pageOlder() async -> PageOutcome? {
        await withCheckedContinuation { continuation in
            let holds = lock.withLock {
                if holdsPage { heldPage = continuation }
                return holdsPage
            }
            if !holds { continuation.resume() }
        }
        return lock.withLock { paged }
    }

    /// Answers a page `holdsPage` kept waiting, and any asked for after it.
    public func answerPage() {
        let held = lock.withLock {
            holdsPage = false
            defer { heldPage = nil }
            return heldPage
        }
        held?.resume()
    }

    /// A scripted chat takes every attachment: what the live chat refuses
    /// is the shared layer's to say.
    public func attachmentRefusal(name: String, mime: String, size: Int) -> String? { nil }

    public func putBlob(
        _ data: Data, name: String, mime: String
    ) async -> Result<BlobRef, RuntimeFailure> {
        let blob = BlobRef(hash: Array(name.utf8), name: name, mime: mime, size: UInt64(data.count))
        lock.withLock { images[blob.hash] = data }
        return .success(blob)
    }

    public func blob(_ hash: [UInt8]) -> Data? { lock.withLock { images[hash] } }

    public func blobFailed(_ hash: [UInt8]) -> Bool { lock.withLock { failed.contains(hash) } }

    public func fetchBlob(_ hash: [UInt8]) { lock.withLock { retried.append(hash) } }

    public func openOverview() async -> Result<Overview, RuntimeFailure> {
        .success(lock.withLock {
            facts.changes = files
            return facts
        })
    }

    /// The files this chat's host has, by the path a link names. One that is
    /// not here is not on the host.
    public var hostFiles: [String: FilePage] {
        get { lock.withLock { scriptedFiles } }
        set { lock.withLock { scriptedFiles = newValue } }
    }

    public func readFile(_ link: FileLink) async -> Result<FilePage, RuntimeFailure> {
        guard var page = lock.withLock({ scriptedFiles[link.path] }) else {
            return .failure(RuntimeFailure("there is no file at \(link.path)"))
        }
        page.line = link.line
        page.lastLine = link.lastLine
        return .success(page)
    }

    // MARK: - The review page

    /// The page opening the review shows. The script's page never composes
    /// itself, and every act on it is done.
    public var reviewOnOpening: ReviewPage? {
        get { lock.withLock { scriptedReview } }
        set { lock.withLock { scriptedReview = newValue } }
    }
    /// Where any selection's comment goes.
    public var anchorForAnySelection: ReviewAnchor? {
        get { lock.withLock { anchoring } }
        set { lock.withLock { anchoring = newValue } }
    }
    private var scriptedFiles: [String: FilePage] = [:]
    private var scriptedReview: ReviewPage?
    private let answering: ReviewOutcome = .done
    private var anchoring: ReviewAnchor?
    /// The page open on the chat, as handed over last.
    private var reviewShown: ReviewPage?
    /// What was asked of the review, in order, for a test to read back.
    public private(set) var reviewOpens: [(base: String?, refresh: Bool)] = []
    public private(set) var reviewEdits: [[ReviewChange]] = []
    public private(set) var sentWithReview: [Draft] = []

    /// A page already open on the chat, as a model opening on the chat
    /// finds it: for a story drawn with no open to wait for.
    public func openedReview(_ page: ReviewPage) {
        lock.withLock {
            scriptedReview = page
            reviewShown = page
        }
    }

    public func sendWithReview(_ draft: Draft) async -> Result<SendOutcome, RuntimeFailure> {
        lock.withLock { sentWithReview.append(draft) }
        return .success(SendOutcome(inputId: [1], state: .sent))
    }

    public func openReview(baseBranch: String?, refresh: Bool) async -> ReviewOutcome? {
        lock.withLock {
            reviewOpens.append((baseBranch, refresh))
            reviewShown = scriptedReview
            pending.review = scriptedReview != nil
            return answering
        }
    }

    public func reviewFiles(_ paths: [String]) async -> ReviewOutcome? {
        answering
    }

    public func reviewContext(_ ask: ReviewContextAsk) async -> ReviewOutcome? {
        answering
    }

    public func editReview(_ changes: [ReviewChange]) async -> ReviewOutcome? {
        lock.withLock {
            reviewEdits.append(changes)
            return answering
        }
    }

    public func chooseInReview(_ choice: ReviewChoice) {}

    public func reviewPage() -> ReviewPage? { lock.withLock { reviewShown } }

    public func reviewAnchor(from: Int, to: Int) -> ReviewAnchor? {
        lock.withLock { reviewShown == nil ? nil : anchoring }
    }

    public func closeReview() {
        lock.withLock { reviewShown = nil }
    }

    /// What opening a sent review's round shows: nil for a host that no
    /// longer holds it, when the review's text is what shows.
    public var roundOnOpening: ReviewPage? {
        get { lock.withLock { scriptedRound } }
        set { lock.withLock { scriptedRound = newValue } }
    }
    private var scriptedRound: ReviewPage?
    public private(set) var roundsOpened: [SentReviewRef] = []

    public func reviewRound(_ sent: SentReviewRef) async -> ReviewPage? {
        lock.withLock {
            roundsOpened.append(sent)
            return scriptedRound
        }
    }
}
