import AmuxFeed
import AmuxFixtures
import AmuxMacScreens
import AmuxValues
import AmuxWords
import CryptoKit
import Foundation
import Observation

/// A chat that holds still: rows, a frame and perhaps an ask, for a story.
/// What the person does to it changes what it shows, so a story can be
/// clicked through, but nothing is sent anywhere.
///
/// It hands its screen a feed, as the runtime does: only the rows that
/// draw, each placed in its run. A story authors the folded chat, each
/// finished turn as its opener, its line and its answer, and each turn's
/// work apart, which opening the turn's line draws under it.
@MainActor
@Observable
final class StillChat: ChatSurface {
    private var rows: [Row]
    /// Each finished turn's work, by its id, drawn under its line once open.
    private let work: [UInt64: [Row]]
    /// The rows opened to their detail.
    private var open: Set<String>
    /// The finished turns opened, by id.
    private var openTurns: Set<UInt64>
    /// The runs opened, by their newest step.
    private var openRuns: Set<String>
    /// The groups of calls opened, by their first calls.
    private var openGroups: Set<String> = []
    /// What the fleet says of the agents the rows open, and of each group.
    private let agents: ChatAgents
    var frame: ChatFrame?
    var ask: AskCard?
    var message = Draft(parts: [])
    /// The bytes of the files the story shows, by hash.
    var files: [[UInt8]: Data] = [:]
    func take(_ data: Data, name: String, mime: String, image: Bool) -> DraftAttachment? {
        StillFiles.take(data, name: name, mime: mime, image: image, into: &files)
    }
    func pastesAsAttachment(_ words: String) -> Bool { StillFiles.pastesAsAttachment(words) }
    func bytes(of blob: BlobRef) -> Data? { files[blob.hash] }
    func open(attachment: BlobRef) {}
    var previewed: URL?
    var settings: SettingsView?
    func change(_ setting: SettingChange) {}
    var loadingHint = false
    var landing: [SentPrompt] = []
    var changes: ChangeTotals?
    var overview: Overview?
    var backgroundJobs: Int

    init(
        rows: [Row], work: [UInt64: [Row]] = [:], openTurns: Set<UInt64> = [], openRuns: Set<String> = [],
        opened: Set<String> = [], frame: ChatFrame?, ask: AskCard? = nil, changes: ChangeTotals? = nil,
        loading: Bool = false,
        settings: SettingsView? = nil, backgroundJobs: Int = 0, agents: ChatAgents = ChatAgents(
            agents: [], groups: [], live: .empty),
        live: LiveRow? = nil
    ) {
        // A call in flight carries the mark itself; any other row that
        // carries it is named by its story, as the runtime would.
        if live == nil, case .running(let key)? = frame?.composer.activity?.kind {
            self.live = LiveRow(row: key, timed: true)
        } else {
            self.live = live
        }
        self.settings = settings
        self.agents = agents
        self.rows = rows
        self.work = work
        self.openTurns = openTurns
        self.openRuns = openRuns
        self.open = opened
        self.backgroundJobs = backgroundJobs
        self.frame = frame
        self.ask = ask
        self.changes = changes
        self.loadingHint = loading
    }

    var ids: [String] { feed.map(\.id) }
    /// Moved by every toggle: any row may draw differently after one.
    private(set) var revision = 0
    func revision(of id: String) -> Int { revision }

    private(set) var heldRow: String?
    func readerMoved() { heldRow = nil }

    func toggleTurn(_ turn: UInt64, at id: String) {
        heldRow = id
        if openTurns.remove(turn) == nil { openTurns.insert(turn) }
        revision += 1
    }

    /// The rows that draw, in order: each finished turn opened by the reader
    /// with its work under its line, and the running turn's earlier work
    /// under its row once opened.
    private var feed: [Row] {
        var drawn: [Row] = []
        for row in rows {
            guard var row = folded(row) else { continue }
            if case .turnLine(var line) = row.kind {
                line.open = openTurns.contains(line.turn)
                row.kind = .turnLine(line)
                drawn.append(row)
                if line.open { drawn += (work[line.turn] ?? []).compactMap(folded) }
            } else if case .earlierWork(let turn, _, let loading, let unreachable, let failed) = row.kind {
                let open = openTurns.contains(turn)
                row.kind = .earlierWork(
                    turn: turn, open: open, loading: loading, unreachable: unreachable, failed: failed)
                drawn.append(row)
                if open { drawn += (work[turn] ?? []).compactMap(folded) }
            } else {
                drawn.append(row)
            }
        }
        return drawn
    }

    /// A row as the shared fold leaves it, or nil when it does not draw: a
    /// folded group draws at its first call, a run as the feed places it.
    /// A step's row comes placed as its run folded places it; folded, the
    /// run draws only the steps placed apart and its newest.
    private func folded(_ row: Row) -> Row? {
        var row = row
        switch row.kind {
        case .hidden: return nil
        default: break
        }
        if let first = row.group?.first {
            let opened = openGroups.contains(first)
            row.group?.open = opened
            if !opened, row.id != first { return nil }
        }
        if let run = row.run {
            if openRuns.contains(run.last) {
                row.placement = placementOpen(row, in: run)
            } else if case .own = row.placement, run.recent != 0 {
                return nil
            }
        }
        return row
    }

    /// Where a step of an opened run stands: its oldest step under the line
    /// that folds it again, counting what the folded run's line counts.
    private func placementOpen(_ row: Row, in run: Run) -> Placement {
        let steps = (rows + work.values.flatMap { $0 }).filter { $0.run?.last == run.last }
        guard row.id == steps.first?.id else { return .own }
        if case .folded(let counts, let clauses, _) = steps.last?.placement {
            return .under(counts: counts, clauses: clauses, open: true)
        }
        return .under(
            counts: RunCounts(
                commands: 0, edits: 0, reads: 0, searches: 0, lists: 0, fetches: 0, subagents: 0, other: 0,
                denied: 0),
            clauses: [],
            open: true)
    }

    func row(_ id: String) -> Row? { feed.first { $0.id == id } }


    func row(below id: String) -> Row? {
        let drawn = feed
        guard let at = drawn.firstIndex(where: { $0.id == id }), at + 1 < drawn.count else { return nil }
        return drawn[at + 1]
    }

    func isExpanded(_ id: String) -> Bool { open.contains(id) }

    func toggle(_ id: String) {
        if open.contains(id) { open.remove(id) } else { open.insert(id) }
        revision += 1
    }

    func toggleRun(_ run: Run) {
        if openRuns.remove(run.last) == nil { openRuns.insert(run.last) }
        revision += 1
    }
    func toggleGroup(_ group: SubagentGroup) {
        if openGroups.remove(group.first) == nil { openGroups.insert(group.first) }
        revision += 1
    }
    func opened(by row: Row) -> OpenedAgent? {
        row.opens.flatMap { id in agents.agents.first { $0.agent.agent == id } }
    }
    func state(of group: SubagentGroup) -> GroupState? {
        agents.groups.first { $0.first == group.first }?.state
    }
    var liveSubagents: GroupState { agents.live }
    let live: LiveRow?

    var empty: Bool { rows.isEmpty }
    var olderNotice: String? { nil }
    var notice: String? { nil }
    var following: Bool { true }
    var newActivity: Bool { false }
    var toNewest: Int { 0 }
    func reading(atNewest: Bool) {}
    func jumpToNewest() {}
    func reachedTop() {}

    // MARK: The person's messages

    /// The messages among the story's rows.
    var marks: [MessageMark] {
        rows.compactMap { row in
            guard case .prompt = row.kind else { return nil }
            return MessageMark(order: row.order, row: row.id)
        }
    }
    var seeking: UInt64? { nil }
    private(set) var jump: MessageJump?
    func go(to order: UInt64) {
        guard let row = marks.first(where: { $0.order == order })?.row else { return }
        jump = MessageJump(order: order, row: row, number: (jump?.number ?? 0) + 1)
    }
    func messageCard(_ order: UInt64) -> MessageCard? {
        guard let at = rows.firstIndex(where: { $0.order == order }), case .prompt(let text, _) = rows[at].kind
        else { return nil }
        let answer = rows[(at + 1)...].lazy.compactMap { row -> String? in
            guard case .prose(let text, _, _) = row.kind else { return nil }
            return ChatWords.text(of: text)
        }.first
        return MessageCard(order: order, atMs: rows[at].atMs, text: ChatWords.text(of: text), answer: answer ?? "")
    }
    func readCards(around index: Int, again: Bool) {}

    var canSend: Bool {
        if case .native? = frame?.composer.mode { return false }
        return true
    }
    var canResume: Bool {
        if case .resume? = frame?.composer.mode { return true }
        return false
    }
    var hasMessage: Bool {
        !message.isBlank || reviewChip != nil
    }
    var sending: Bool { false }
    var slashMatches: [CommandMatch] { [] }
    func pick(_ match: CommandMatch) {}
    func send() { message = Draft(parts: []) }
    func resume() { message = Draft(parts: []) }
    func interrupt() {}
    func stopJob(_ key: String) {}
    func withdraw(_ queued: QueuedRow) {}
    func sendNow(_ queued: QueuedRow) {}
    func answer(choice: Int, note: String?) { ask = nil }
    func answer(responses: [QuestionResponse]) { ask = nil }
    func replyInstead(_ text: String, soFar: [QuestionResponse]) { ask = nil }
    func submit(form values: [FormValue]) { ask = nil }

    func askTransition(for card: AskCard) -> AskTransition {
        let questions: [QuestionDraftItem]
        let formValues: [FormValue]
        switch card.body {
        case .question(let qs):
            questions = qs.map { _ in
                QuestionDraftItem(
                    picked: [],
                    other: nil,
                    highlighted: nil,
                    skipped: false,
                    confirmedEmpty: false,
                    note: "",
                    noteOpen: false)
            }
            formValues = []
        case .form(_, _, let fields):
            questions = []
            formValues = fields.map(\.initial)
        default:
            questions = []
            formValues = []
        }
        let draft = AskDraft(
            askKey: card.key, mode: .normal, note: "", reply: "", planAutoAccept: false,
            grantForSession: false, linkOpened: false, step: 0, reviewing: false,
            questions: questions, formValues: formValues, formTouched: [], formSubmitAttempted: false)
        let view = AskViewState(
            mode: .normal,
            canSendReply: false,
            permission: nil,
            plan: nil,
            access: nil,
            link: nil,
            denyNote: nil,
            questions: nil,
            form: nil)
        return AskTransition(draft: draft, view: view, submit: nil)
    }

    func reduceAsk(for card: AskCard, event: AskEvent) -> AskTransition {
        switch event {
        case .choose, .confirmDeny, .approvePlan, .grantAccess, .submitQuestions, .skipAllQuestions,
             .sendReply, .submitForm:
            ask = nil
        default:
            break
        }
        return askTransition(for: card)
    }

    /// The agent's review page a story shows, and the chip its drafts put
    /// in the composer.
    var page: StillReviewPage?
    /// The Files tabs open beside it.
    var filesTabs: [UUID: FilesTab] = [:]
    /// The agent's files, which every tab of them looks through.
    @ObservationIgnored lazy var folders: FilesModel = look.model()
    @ObservationIgnored var look = StillLook.relay()

    /// A Files tab on `link`, or on the folders.
    func openFiles(_ link: FileLink? = nil, in id: UUID = UUID()) -> UUID {
        let tab = FilesTab(folders)
        if let link { tab.open(link) }
        filesTabs[id] = tab
        return id
    }

    var reviewPage: (any ReviewPageSurface)? { page }
    func openReviewPage() {}
    func closeReviewPage() {}
    var reviewChip: ReviewChip?
    func discardReviewDrafts() { reviewChip = nil }
    /// The round a sent review in the story's chat opens.
    var round: ReviewPage?
    func reviewRound(_ sent: SentReviewRef) async -> ReviewPage? { round }
}

/// The agent's review page holding still, as the runtime would hand it:
/// lines can be picked and a comment opened on them, but nothing is
/// written anywhere.
@MainActor
@Observable
final class StillReviewPage: ReviewPageSurface {
    var page: ReviewPage
    private(set) var selected: ClosedRange<Int>?
    private var from: Int?
    var writing: Bool
    var words: String
    @ObservationIgnored let reading = ReviewReading()
    var waiting = 0
    var notice: String?

    init(page: ReviewPage, selected: ClosedRange<Int>? = nil, words: String? = nil) {
        self.page = page
        self.selected = selected
        from = selected?.lowerBound
        writing = words != nil
        self.words = words ?? ""
    }

    /// The selection's lines, worked out as the runtime does for a story:
    /// a file's head alone is the whole file, else the snapshot's lines of
    /// one file.
    var anchor: ReviewAnchor? {
        guard let selected, let header = page.header else { return nil }
        let rows = selected.map { page.rows[$0].of }
        if rows.count == 1, case .file(let file) = rows[0] {
            return ReviewAnchor(commit: header.snapshot, path: file.path, start: 0, end: 0)
        }
        let lines: [ReviewCodeLine] = rows.compactMap {
            if case .line(let line) = $0 { return line }
            return nil
        }
        guard let path = lines.first?.path, lines.allSatisfy({ $0.path == path }) else { return nil }
        let numbers = lines.compactMap { $0.newLine ?? $0.oldLine }
        guard let start = numbers.min(), let end = numbers.max() else { return nil }
        return ReviewAnchor(commit: header.snapshot, path: path, start: start, end: end)
    }

    func refresh() {}
    func open(_ lines: ReviewLines, of path: String) {}
    func show(_ view: ReviewView) {}
    func fold(_ path: String, _ folded: Bool) { change(path) { $0.folded = folded } }
    func onlyChanges(_ path: String) {}

    func mark(_ path: String, read: Bool) -> String? {
        change(path) { $0.read = read }
        let heads = page.rows.compactMap { if case .file(let head) = $0.of { head } else { nil } }
        page.header?.read = UInt32(heads.filter(\.read).count)
        guard read, let at = heads.firstIndex(where: { $0.path == path }) else { return nil }
        return heads[(at + 1)...].first { !$0.read }?.path
    }

    private func change(_ path: String, _ change: (inout ReviewFileHead) -> Void) {
        guard let at = page.rows.firstIndex(where: { $0.key == "f/\(path)" }), case .file(var head) = page.rows[at].of
        else { return }
        change(&head)
        page.rows[at].of = .file(head)
    }

    func find(_ words: String) -> ReviewFound? { words.isEmpty ? nil : StillReview.found(words, in: page) }
    func toggleComment(_ id: [UInt8]) {}

    func select(_ row: Int) {
        from = row
        selected = row...row
    }

    func extend(to row: Int) {
        guard let from else { return }
        selected = min(from, row)...max(from, row)
    }

    func clearSelection() {
        from = nil
        selected = nil
        writing = false
        words = ""
    }

    func comment(_ text: String) { clearSelection() }
    func reword(_ id: [UInt8], as text: String) {}
    func delete(_ id: [UInt8]) {}
    func discardDrafts() {}
    func startOver() {}
}

/// Files attached in a story: held where they are dropped, and named by what
/// is in them as an agent's host names them.
enum StillFiles {
    static func take(
        _ data: Data, name: String, mime: String, image: Bool, into files: inout [[UInt8]: Data]
    ) -> DraftAttachment? {
        let blob = BlobRef(hash: Array(SHA256.hash(data: data)), name: name, mime: mime, size: UInt64(data.count))
        files[blob.hash] = data
        return image ? .image(blob) : .file(blob)
    }

    /// About where the clients' shared rule draws the line, which a story
    /// has no runtime to ask.
    static func pastesAsAttachment(_ words: String) -> Bool { DraftAttachment.lines(words) >= 8 }
}
