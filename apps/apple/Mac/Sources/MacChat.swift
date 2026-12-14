import AmuxCore
import AmuxFeed
import AmuxMacScreens
import AmuxValues
import AmuxWords
import Foundation
import Observation

/// The shared chat model as the Mac's screens read it.
///
/// Every read goes straight to the model, so the screens observe exactly
/// what they read: one row's cell, the frame, the draft.
@MainActor
@Observable
final class MacChat: ChatSurface {
    @ObservationIgnored let model: ChatModel
    /// The host's name, for what the chat says about reaching it.
    @ObservationIgnored let host: String
    @ObservationIgnored private let look: @MainActor () -> FilesModel?

    /// `look` opens the agent's files.
    init(model: ChatModel, host: String, look: @escaping @MainActor () -> FilesModel? = { nil }) {
        self.model = model
        self.host = host
        self.look = look
        // For as long as the chat is open: the card lists its
        // workspace's terminals, and the tools say whether its device
        // offers any.
        model.followTerminals()
    }

    // MARK: The rows

    var ids: [String] {
        _ = model.sequence
        return model.ids
    }

    func row(_ id: String) -> Row? { model.cell(for: id).row }
    func row(below id: String) -> Row? { model.row(below: id) }
    var revision: Int { model.revision }
    func revision(of id: String) -> Int { model.revision(of: id) }
    func attachmentRevision(of id: String) -> Int { model.cell(for: id).attachmentRevision }
    func isExpanded(_ id: String) -> Bool { model.isExpanded(id) }
    func toggle(_ id: String) { model.toggle(id) }
    func toggleRun(_ run: Run) { model.toggleRun(run) }
    func toggleGroup(_ group: SubagentGroup) { model.toggleGroup(group) }
    func opened(by row: Row) -> OpenedAgent? { model.opened(by: row) }
    func state(of group: SubagentGroup) -> GroupState? { model.state(of: group) }
    var liveSubagents: GroupState { model.liveSubagents }
    var live: LiveRow? { model.live }
    func toggleTurn(_ turn: UInt64, at id: String) { model.toggleTurn(turn, at: id) }
    var heldRow: String? { model.heldRow }
    func readerMoved() { model.readerMoved() }
    func bytes(of blob: BlobRef) -> Data? { model.bytes(of: blob) }
    func open(attachment: BlobRef) { model.open(attachment: attachment) }
    var previewed: URL? {
        get { model.opened }
        set { model.opened = newValue }
    }

    // MARK: Around the rows

    var frame: ChatFrame? { model.frame }
    var activity: Activity? { model.activity }
    var ask: AskCard? { model.ask }
    var backgroundJobs: Int { model.overview?.jobs.count ?? 0 }
    var empty: Bool { model.empty }
    var loadingHint: Bool { model.loadingHint }

    var olderNotice: String? {
        switch model.paging {
        case .idle: nil
        case .fetching: "Loading older messages…"
        case .unreachable: "Can’t reach \(host) for older messages"
        case .failed(let reason): reason
        }
    }

    var notice: String? { model.notice }
    var following: Bool { model.following }
    var newActivity: Bool { model.newActivity }
    var toNewest: Int { model.toNewest }
    func reading(atNewest: Bool) { model.reading(atNewest: atNewest) }
    func jumpToNewest() { model.jumpToNewest() }
    func reachedTop() { model.reachedTop() }
    var landing: [SentPrompt] { model.landingInFeed }

    // MARK: The person's messages

    var marks: [MessageMark] { model.marks }
    var seeking: UInt64? { model.seeking }
    var jump: MessageJump? { model.jump }
    func go(to order: UInt64) {
        model.go(to: order, unreachable: "Can’t reach \(host) for older messages")
    }
    func messageCard(_ order: UInt64) -> MessageCard? { model.messageCards[order] }
    func readCards(around index: Int, again: Bool) { model.readCards(around: index, again: again) }

    // MARK: The composer

    var takesReplies: Bool { model.takesReplies }
    var replied: Int { model.replied }
    func reply(quoting words: String) { model.reply(quoting: words) }

    var message: Draft {
        get { model.composed }
        set { model.compose(newValue) }
    }

    func take(_ data: Data, name: String, mime: String, image: Bool) -> DraftAttachment? {
        model.store(data, name: name, mime: mime, image: image)
    }

    func pastesAsAttachment(_ words: String) -> Bool { Bridge.pastesAsAttachment(words) }
    var canSend: Bool { model.canSend }
    var hasMessage: Bool { model.hasMessage }
    var canResume: Bool { model.canResume }
    var sending: Bool { model.sending }
    var slashMatches: [CommandMatch] { model.slashMatches }
    func pick(_ match: CommandMatch) { model.pick(match) }
    func send() { _ = model.send() }
    func resume() { _ = model.resume() }
    func interrupt() { _ = model.interrupt() }
    func stopJob(_ key: String) { _ = model.stopJob(key) }
    func withdraw(_ queued: QueuedRow) { _ = model.withdraw(queued) }
    func sendNow(_ queued: QueuedRow) { _ = model.sendNow(queued) }

    // MARK: Asks

    func answer(choice: Int, note: String?) { _ = model.answer(choice: choice, note: note) }
    func answer(responses: [QuestionResponse]) { _ = model.answer(responses: responses) }
    func replyInstead(_ text: String, soFar: [QuestionResponse]) { _ = model.replyInstead(text, soFar: soFar) }
    func submit(form values: [FormValue]) { _ = model.submit(form: values) }
    func askTransition(for card: AskCard) -> AskTransition {
        model.askTransition(for: card, preselectRecommended: true)
    }
    func reduceAsk(for card: AskCard, event: AskEvent) -> AskTransition { model.reduceAsk(for: card, event: event) }

    // MARK: Changes

    var changes: ChangeTotals? { model.changes }

    // MARK: The agent's files

    /// The agent's files as they are looked through, opened when first
    /// wanted.
    @ObservationIgnored private(set) lazy var files: FilesModel? = look()
    /// The Files tabs open, by their ids.
    private(set) var filesTabs: [UUID: FilesTab] = [:]

    /// A new tab on the agent's files; nil while amux isn't running.
    func openFiles() -> UUID? {
        guard let files else { return nil }
        let tab = UUID()
        filesTabs[tab] = FilesTab(files)
        return tab
    }

    func closeFiles(_ tab: UUID) { filesTabs[tab] = nil }

    // MARK: The terminals in tabs

    /// A terminal's tab in the tool window.
    struct TerminalTab {
        /// The terminal it shows; nil until one is found or made.
        var terminal: String?
        /// With none yet, a new one is made rather than the one used last
        /// opened.
        var new: Bool
    }

    /// The terminal tabs open, by their ids.
    private(set) var terminalTabs: [UUID: TerminalTab] = [:]

    /// What the workspace's list says of the terminal in each tab, else how
    /// its screen was left.
    var terminalItems: [UUID: TerminalItem] {
        terminalTabs.compactMapValues { tab in
            guard let id = tab.terminal else { return nil }
            return model.terminals?.terminals.first { $0.id == id } ?? model.terminalScreen(id)?.header?.item
        }
    }

    /// The workspace's terminals no tab shows.
    var untabbedTerminals: [TerminalItem] {
        let tabbed = Set(terminalTabs.values.compactMap(\.terminal))
        return (model.terminals?.terminals ?? []).filter { $0.state != .exited && !tabbed.contains($0.id) }
    }

    /// A tab on `terminal`: the one it has, or a new one; with none named,
    /// a new tab for a `new` terminal, or for the one used last.
    func terminalTab(of terminal: String?, new: Bool) -> UUID {
        if let terminal, let tab = terminalTabs.first(where: { $0.value.terminal == terminal })?.key { return tab }
        let tab = UUID()
        terminalTabs[tab] = TerminalTab(terminal: terminal, new: new)
        return tab
    }

    /// The terminal `tab` asked for was found or made. One whose tab closed
    /// meanwhile is closed with it.
    func opened(_ terminal: String, in tab: UUID) {
        if terminalTabs[tab] == nil {
            model.closeTerminal(terminal)
        } else {
            terminalTabs[tab]?.terminal = terminal
        }
    }

    /// Closes a terminal's tab, which ends one left idle at its prompt
    /// unless `kept`, as another chat's tab shows it too.
    func closeTerminal(_ tab: UUID, kept: Bool) {
        guard let terminal = terminalTabs.removeValue(forKey: tab)?.terminal, !kept else { return }
        model.closeTerminal(terminal)
    }

    // MARK: The agent's review

    /// The page drawn for the review open on the chat, kept for as long as
    /// that review is: what the person is writing on it lives here.
    @ObservationIgnored private var shown: MacReviewPage?

    var reviewPage: (any ReviewPageSurface)? {
        guard let session = model.reviewPage else { return nil }
        if shown?.session !== session { shown = MacReviewPage(session: session) }
        return shown
    }

    func openReviewPage() {
        // The page says the agent has changed files since, and stays put
        // under the comment.
        if let shown, shown.session === model.reviewPage, shown.writing || shown.reading.editing { return }
        model.openReviewPage()
    }
    func closeReviewPage() {
        model.closeReviewPage()
        shown = nil
    }
    var reviewChip: ReviewChip? { model.reviewChip }
    func discardReviewDrafts() { model.discardReviewDrafts() }
    func reviewRound(_ sent: SentReviewRef) async -> ReviewPage? { await model.reviewRound(sent) }

    // MARK: Settings

    var settings: SettingsView? { model.settings }
    func change(_ setting: SettingChange) { model.change(setting) }
}

/// The shared review page as the Mac's screens read it, and the comment
/// being written on it.
@MainActor
@Observable
final class MacReviewPage: ReviewPageSurface {
    @ObservationIgnored let session: ReviewSession
    @ObservationIgnored private var cachedSectionsRevision: UInt64 = .max
    @ObservationIgnored private var cachedSections: [ReviewSectionSnapshot] = []
    var writing = false
    var words = ""
    @ObservationIgnored let reading = ReviewReading()

    init(session: ReviewSession) { self.session = session }

    var page: ReviewPage { session.page }
    var pageRevision: UInt64 { session.revision }
    var sections: [ReviewSectionSnapshot] {
        let rev = session.revision
        if cachedSectionsRevision != rev {
            cachedSections = session.fileSections.map {
                ReviewSectionSnapshot(path: $0.path, rowOffset: $0.rowOffset, rows: $0.rows, revision: $0.revision)
            }
            cachedSectionsRevision = rev
        }
        return cachedSections
    }
    var selected: ClosedRange<Int>? { session.selected }
    var anchor: ReviewAnchor? { session.anchor }
    var waiting: Int { session.waiting }
    var notice: String? { session.notice }

    func refresh() { session.refresh() }
    func open(_ lines: ReviewLines, of path: String) { session.open(lines, of: path) }
    func show(_ view: ReviewView) { session.show(view) }
    func fold(_ path: String, _ folded: Bool) { session.fold(path, folded) }
    func onlyChanges(_ path: String) { session.onlyChanges(path) }
    func mark(_ path: String, read: Bool) -> String? { session.mark(path, read: read) }
    func find(_ words: String) -> ReviewFound? { session.find(words) }
    func toggleComment(_ id: [UInt8]) { session.toggleComment(id) }
    func select(_ row: Int) { session.select(row) }
    func extend(to row: Int) { session.extend(to: row) }
    func prioritize(_ paths: [String]) { session.prioritize(paths) }

    func clearSelection() {
        session.clearSelection()
        writing = false
        words = ""
    }

    func comment(_ text: String) {
        guard let task = session.comment(text) else { return }
        Task { [weak self] in
            // Written: the field closes with the selection. Not: the words
            // stay to try again, with the page's notice saying why.
            guard await task.value == .done, let self, self.session.selected == nil else { return }
            self.writing = false
            self.words = ""
        }
    }

    func reword(_ id: [UInt8], as text: String) { session.reword(id, as: text) }
    func delete(_ id: [UInt8]) { session.delete(id) }
    func discardDrafts() { session.discardDrafts() }
    func startOver() { session.startOver() }
}
