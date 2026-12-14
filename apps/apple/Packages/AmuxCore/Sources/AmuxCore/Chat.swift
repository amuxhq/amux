import AmuxValues
import Foundation

/// One open chat on the shared runtime, opened as the shared feed.
public final class Chat: ChatSource, @unchecked Sendable {
    private let handle: AmuxChat
    private let loop: CoreLoop
    private let lock = NSRecursiveLock()
    private var open = true
    public let id: UInt64

    init(handle: AmuxChat, loop: CoreLoop) {
        self.handle = handle
        self.loop = loop
        self.id = handle.id()
    }

    public func close() {
        let wasOpen = lock.withLock {
            defer { open = false }
            return open
        }
        guard wasOpen else { return }
        handle.shutdown()
    }

    deinit { close() }

    private func call<T>(_ closed: T, _ body: (AmuxChat) -> T) -> T {
        lock.withLock { open ? body(handle) : closed }
    }

    // MARK: - The chat as a source

    public func opening() -> ChatDelta {
        let closed = ChatDelta(
            chat: id, keys: .reload([]), rows: [], frame: nil, ask: nil, overview: nil, settings: nil,
            agents: nil, review: nil, keptDraft: nil)
        return Intervals.measure(.chatOpening) {
            call(closed) { (try? $0.opening()) ?? closed }
        }
    }

    public func follow(_ following: Bool) {
        call(()) { $0.follow(following: following) }
    }

    public func keptDraft() -> Draft? {
        call(nil) { $0.keptDraft() }
    }

    public func keep(_ draft: Draft) {
        call(()) { $0.keepDraft(draft: draft) }
    }

    public func rows(for keys: [String]) -> [Row] {
        Intervals.measure(.rowsRead) {
            call([]) { $0.rowsFor(keys: keys) }
        }
    }

    public func toggleRun(_ member: String) {
        call(()) { $0.toggleRun(member: member) }
    }

    public func toggleGroup(_ member: String) {
        call(()) { $0.toggleGroup(member: member) }
    }

    public func toggleTurn(_ turn: UInt64) {
        call(()) { $0.toggleTurn(turn: turn) }
    }

    public func send(_ draft: Draft) async -> Result<SendOutcome, RuntimeFailure> {
        Bridge.expectSendOutcome(await ticketed { $0.send(draft: draft) })
    }

    public func answer(
        _ ask: String, choice: Int, note: String? = nil
    ) async -> ActOutcome? {
        Bridge.expectActOutcome(
            await ticketed { $0.answer(ask: ask, choice: UInt32(choice), note: note ?? "") }
        ).answer
    }

    public func answer(_ ask: String, responses: [QuestionResponse]) async -> ActOutcome? {
        Bridge.expectActOutcome(
            await ticketed { $0.answerQuestions(ask: ask, responses: responses) }
        ).answer
    }

    public func replyInstead(
        _ ask: String, text: String, soFar: [QuestionResponse]
    ) async -> ActOutcome? {
        Bridge.expectActOutcome(
            await ticketed { $0.replyInstead(ask: ask, reply: text, soFar: soFar) }
        ).answer
    }

    public func answerForm(_ ask: String, values: [FormValue]) async -> ActOutcome? {
        Bridge.expectActOutcome(
            await ticketed { $0.answerForm(ask: ask, values: values) }
        ).answer
    }

    public func withdraw(_ input: [UInt8]) async -> ActOutcome? {
        Bridge.expectActOutcome(await ticketed { $0.withdraw(inputId: input) }).answer
    }

    public func sendNow(_ input: [UInt8]) async -> ActOutcome? {
        Bridge.expectActOutcome(await ticketed { $0.sendNow(inputId: input) }).answer
    }

    public func resend(_ input: [UInt8]) async -> SendOutcome? {
        Bridge.expectOptionalSendOutcome(await ticketed { $0.resend(inputId: input) }).answer ?? nil
    }

    public func draft(of input: [UInt8]) -> Draft? {
        call(nil) { $0.draftOf(inputId: input) }
    }

    public func discard(_ input: [UInt8]) {
        call(()) { $0.discard(inputId: input) }
    }

    public func interrupt() async -> ActOutcome? {
        Bridge.expectActOutcome(await ticketed { $0.interrupt() }).answer
    }

    public func stopJob(_ key: String) async -> ActOutcome? {
        Bridge.expectActOutcome(await ticketed { $0.stopJob(key: key) }).answer
    }

    public func command(_ draft: Draft) async -> CommandOutcome? {
        Bridge.expectCommandOutcome(await ticketed { $0.command(draft: draft) }).answer
    }

    public func change(_ setting: SettingChange) async -> ActOutcome? {
        Bridge.expectActOutcome(await ticketed { $0.changeSetting(change: setting) }).answer
    }

    public func resume(with draft: Draft) async -> ActOutcome? {
        Bridge.expectActOutcome(await ticketed { $0.resume(draft: draft) }).answer
    }

    public func pageOlder() async -> PageOutcome? {
        Bridge.expectPageOutcome(await ticketed { $0.pageOlder() }).answer
    }

    public func pageTo(_ order: UInt64) async -> PageOutcome? {
        Bridge.expectPageOutcome(await ticketed { $0.pageTo(order: order) }).answer
    }

    public func messages(_ orders: [UInt64]) async -> [MessageCard] {
        Bridge.expectMessages(await ticketed { $0.messages(orders: orders) }).answer ?? []
    }

    public func sendWithReview(_ draft: Draft) async -> Result<SendOutcome, RuntimeFailure> {
        Bridge.expectSendOutcome(await ticketed { $0.sendWithReview(draft: draft) })
    }

    public func openReview(baseBranch: String?, refresh: Bool) async -> ReviewOutcome? {
        Bridge.expectReviewOutcome(
            await ticketed { $0.openReview(baseBranch: baseBranch, refresh: refresh) }
        ).answer
    }

    public func reviewFiles(_ paths: [String]) async -> ReviewOutcome? {
        Bridge.expectReviewOutcome(await ticketed { $0.reviewFiles(paths: paths) }).answer
    }

    public func reviewLines(_ path: String, _ lines: ReviewLines) async -> ReviewOutcome? {
        Bridge.expectReviewOutcome(
            await ticketed { $0.reviewLines(path: path, start: lines.start, end: lines.end) }).answer
    }

    public func findInReview(_ words: String) -> ReviewFound? {
        call(nil) { $0.findInReview(words: words) }
    }

    public func editReview(_ changes: [ReviewChange]) async -> ReviewOutcome? {
        Bridge.expectReviewOutcome(await ticketed { $0.editReview(changes: changes) }).answer
    }

    public func chooseInReview(_ choice: ReviewChoice) {
        call(()) { $0.chooseInReview(choice: choice) }
    }

    public func prioritizeReviewFiles(_ paths: [String]) {
        call(()) { $0.prioritizeReviewFiles(paths: paths) }
    }

    public func reviewPage() -> ReviewPage? {
        call(nil) { $0.reviewPage() }
    }

    public func reviewAnchor(from: Int, to: Int) -> ReviewAnchor? {
        guard let from = UInt32(exactly: from), let to = UInt32(exactly: to) else { return nil }
        return call(nil) { $0.reviewAnchor(from: from, to: to) }
    }

    public func closeReview() {
        call(()) { $0.closeReview() }
    }

    public func reviewRound(_ sent: SentReviewRef) async -> ReviewPage? {
        Bridge.expectReviewPage(await ticketed { $0.reviewRound(sent: sent) }).answer ?? nil
    }

    // MARK: - Terminals

    public func followTerminals() { call(()) { $0.followTerminals() } }
    public func unfollowTerminals() { call(()) { $0.unfollowTerminals() } }
    public func expectTerminal() { call(()) { $0.expectTerminal() } }

    public func openTerminal(
        _ id: String?, new: Bool, cols: Int, rows: Int, dark: Bool
    ) async -> TerminalOutcome? {
        Bridge.expectTerminalOutcome(
            await ticketed {
                $0.openTerminal(id: id, new: new, cols: UInt32(cols), rows: UInt32(rows), dark: dark)
            }
        ).answer
    }

    public func closeTerminal(onPurpose: Bool) { call(()) { $0.closeTerminal(onPurpose: onPurpose) } }
    public func closeLeftTerminal(_ id: String) { call(()) { $0.closeLeftTerminal(id: id) } }

    public func endTerminal(_ id: String) async -> TerminalOutcome? {
        Bridge.expectTerminalOutcome(await ticketed { $0.endTerminal(id: id) }).answer
    }

    public func renameTerminal(_ id: String, to name: String) async -> TerminalOutcome? {
        Bridge.expectTerminalOutcome(await ticketed { $0.renameTerminal(id: id, name: name) }).answer
    }

    public func captureTerminal(_ of: TerminalCaptureOf) async -> TerminalOutcome? {
        Bridge.expectTerminalOutcome(await ticketed { $0.terminalCapture(of: of) }).answer
    }

    public func pressTerminal(_ press: TerminalKeyPress) { call(()) { $0.terminalPress(press: press) } }
    public func terminalRowKey(_ key: TerminalRowKey) { call(()) { $0.terminalRowKey(key: key) } }
    public func terminalControl(double: Bool) { call(()) { $0.terminalControl(twice: double) } }
    public func pasteTerminal(_ text: String) { call(()) { $0.terminalPaste(text: text) } }

    public func tapTerminal(line: UInt32, column: UInt32) -> Bool {
        call(false) { $0.terminalTap(line: line, column: column) }
    }

    public func wheelTerminal(up: Bool, line: UInt32, column: UInt32) {
        call(()) { $0.terminalWheel(up: up, line: line, column: column) }
    }

    public func focusTerminal(_ focused: Bool) { call(()) { $0.terminalFocus(focused: focused) } }

    public func resizeTerminal(cols: Int, rows: Int) {
        call(()) { $0.terminalResize(cols: UInt32(cols), rows: UInt32(rows)) }
    }

    public func raiseTerminal() { call(()) { $0.terminalRaise() } }
    public func terminalAppearance(dark: Bool) { call(()) { $0.terminalAppearance(dark: dark) } }

    public func copyTerminal(_ of: TerminalCopyOf) async -> TerminalOutcome? {
        Bridge.expectTerminalOutcome(await ticketed { $0.terminalCopy(of: of) }).answer
    }

    public func terminalCursorRoom() -> TerminalCursorRoom? {
        call(nil) { $0.terminalCursorRoom() }
    }

    public func terminalWord(at point: TerminalPoint) -> TerminalSelection? {
        call(nil) { $0.terminalWordAt(point: point) }
    }

    public func terminalHistory(first: UInt64, count: UInt64) -> [TerminalHistoryLine] {
        call([]) { $0.terminalHistory(first: first, count: count) }
    }

    // MARK: - Files

    /// A file a page opened from the chat asked for, by its absolute path
    /// on the agent's device.
    public func pageFile(_ path: String) async -> Result<PageFile, RuntimeFailure> {
        Bridge.expectPageFile(await ticketed { $0.pageFile(path: path) })
    }

    public func attachmentRefusal(name: String, mime: String, size: Int) -> String? {
        call(nil) { $0.attachmentRefusal(name: name, mime: mime, size: UInt64(size)) }
    }

    public func blobFailed(_ hash: [UInt8]) -> Bool {
        call(false) { $0.blobFailed(hash: hash) }
    }

    public func fetchBlob(_ hash: [UInt8]) {
        call(()) { $0.fetchBlob(hash: hash) }
    }

    // MARK: - Attachment bytes

    public func putBlob(
        _ data: Data, name: String, mime: String
    ) async -> Result<BlobRef, RuntimeFailure> {
        Bridge.expectBlobRef(await ticketed { $0.putBlob(bytes: data, name: name, mime: mime) })
    }

    public func blob(_ hash: [UInt8]) -> Data? {
        call(nil) { $0.blob(hash: hash) }
    }

    private func ticketed(_ start: @escaping @Sendable (AmuxChat) -> UInt64) async -> ActResult {
        await loop.answer { [self] _ in call(nil) { start($0) } }
    }
}
