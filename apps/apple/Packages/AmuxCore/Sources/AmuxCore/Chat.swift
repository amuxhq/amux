import AmuxApp
import AmuxValues
import Foundation

/// One open chat on the shared runtime, opened as the shared feed.
///
/// It opens whole, and then moves by the deltas the profile's steps hand
/// its owner: the rows that draw, by id, moved by splices. The chat's
/// window is counted in outline entries (a finished turn is one): while
/// the reader follows the newest row it keeps at most its cap and drops
/// the oldest as new ones arrive; while the reader is in history it stays
/// put, and what arrives is held apart until the reader returns. The owner
/// says which with `follow`. Close it before the runtime stops.
public final class Chat: ChatSource, @unchecked Sendable {
    private let handle: OpaquePointer
    private let loop: CoreLoop
    /// Held across every call into the library, so stopping waits for the
    /// calls in flight and none starts after it. Recursive, because a call
    /// may be made from inside another on the same thread.
    private let lock = NSRecursiveLock()
    private var open = true
    /// What the owner's wake names this chat by.
    public let id: UInt64

    init(handle: OpaquePointer, loop: CoreLoop) {
        self.handle = handle
        self.loop = loop
        self.id = amux_session_id(handle)
    }

    public func close() {
        let wasOpen = lock.withLock {
            defer { open = false }
            return open
        }
        guard wasOpen else { return }
        amux_session_close(handle)
    }

    deinit { close() }

    /// Runs a call on the open chat, or answers `closed` once it is not.
    private func call<T>(_ closed: T, _ body: (OpaquePointer) -> T) -> T {
        lock.withLock { open ? body(handle) : closed }
    }

    // MARK: - Requests

    /// Asks the chat something it answers at once, as `ChatRequest` says of
    /// each case, and answers whether it did.
    @discardableResult
    public func request(_ request: ChatRequest) -> Result<Nothing, RuntimeFailure> {
        self.request(request, as: Nothing.self)
    }

    /// Asks the chat something it answers at once: the case's answer
    /// (`ChatRequest` says each), or why there is none, as once the chat has
    /// closed.
    public func request<T: Decodable & Sendable>(
        _ request: ChatRequest, as type: T.Type
    ) -> Result<T, RuntimeFailure> {
        let request = Bridge.json(request)
        return call(.failure(RuntimeFailure(Bridge.stoppedReason))) { live in
            Bridge.reply(T.self, request.withCString { amux_session_request(live, $0) })
        }
    }

    /// Starts an act on the chat, on the core queue, and waits for the step
    /// that answers it, after what it moved in the chat: the case's answer
    /// (`ChatAct` says each), or why there is none, as once the chat or the
    /// runtime has closed.
    @discardableResult
    public func act<T: Decodable & Sendable>(
        _ act: ChatAct, as type: T.Type
    ) async -> Result<T, RuntimeFailure> {
        let act = Bridge.json(act)
        return await ticketed(T.self) { live in act.withCString { amux_session_act(live, $0) } }
    }

    // MARK: - The chat as a source

    public func opening() -> ChatDelta {
        let closed = ChatDelta(
            chat: id, rows: [], agents: nil, ask: nil, frame: nil, keptDraft: nil, keys: .reload([]),
            overview: nil, review: nil, settings: nil)
        return Intervals.measure(.chatOpening) {
            request(.opening, as: ChatDelta.self).answer ?? closed
        }
    }

    public func follow(_ following: Bool) { request(.follow(following)) }

    public func keptDraft() -> Draft? { request(.keptDraft, as: Draft?.self).answer ?? nil }

    /// Keeps the draft with this phone's daemon for the profile; saves go in
    /// order and an empty draft is forgotten.
    public func keep(_ draft: Draft) { request(.keepDraft(draft)) }

    public func rows(for keys: [String]) -> [Row] {
        Intervals.measure(.rowsRead) { request(.rowsFor(keys), as: [Row].self).answer ?? [] }
    }

    public func toggleRun(_ member: String) { request(.toggleRun(member)) }

    public func toggleGroup(_ member: String) { request(.toggleGroup(member)) }

    public func toggleTurn(_ turn: UInt64) { request(.toggleTurn(turn)) }

    public func send(_ draft: Draft) async -> Result<SendOutcome, RuntimeFailure> {
        await act(.send(draft), as: SendOutcome.self)
    }

    /// Answers the head ask by the position of a choice on its card.
    public func answer(
        _ ask: String, choice: Int, note: String? = nil
    ) async -> ActOutcome? {
        await act(.answer(ask: ask, choice: UInt32(choice), note: note ?? ""), as: ActOutcome.self).answer
    }

    /// Answers a question card with one response per question, in order.
    public func answer(_ ask: String, responses: [QuestionResponse]) async -> ActOutcome? {
        await act(.answerQuestions(ask: ask, responses: responses), as: ActOutcome.self).answer
    }

    /// Replies to a question card in the person's own words instead of
    /// answering, with what they had answered so far.
    public func replyInstead(
        _ ask: String, text: String, soFar: [QuestionResponse]
    ) async -> ActOutcome? {
        await act(.replyInstead(ask: ask, reply: text, soFar: soFar), as: ActOutcome.self).answer
    }

    /// Submits a form ask with the person's values, one per field in the
    /// form's order; the shared view checks and encodes them.
    public func answerForm(_ ask: String, values: [FormValue]) async -> ActOutcome? {
        await act(.answerForm(ask: ask, values: values), as: ActOutcome.self).answer
    }

    public func withdraw(_ input: [UInt8]) async -> ActOutcome? {
        await act(.withdraw(input), as: ActOutcome.self).answer
    }

    public func sendNow(_ input: [UInt8]) async -> ActOutcome? {
        await act(.sendNow(input), as: ActOutcome.self).answer
    }

    public func resend(_ input: [UInt8]) async -> SendOutcome? {
        await act(.resend(input), as: SendOutcome?.self).answer ?? nil
    }

    public func draft(of input: [UInt8]) -> Draft? {
        request(.draftOf(input), as: Draft?.self).answer ?? nil
    }

    public func discard(_ input: [UInt8]) { request(.discard(input)) }

    public func interrupt() async -> ActOutcome? {
        await act(.interrupt, as: ActOutcome.self).answer
    }

    public func stopJob(_ key: String) async -> ActOutcome? {
        await act(.stopJob(key), as: ActOutcome.self).answer
    }

    /// Sends a pick from the settings view in the agent's kind.
    public func command(_ draft: Draft) async -> CommandOutcome? {
        await act(.command(draft), as: CommandOutcome.self).answer
    }

    public func change(_ setting: SettingChange) async -> ActOutcome? {
        await act(.changeSetting(setting), as: ActOutcome.self).answer
    }

    /// Starts an exited agent again with the composer's draft.
    public func resume(with draft: Draft) async -> ActOutcome? {
        await act(.resume(draft), as: ActOutcome.self).answer
    }

    /// The runtime picks a feed's page size itself, so the count is not
    /// read.
    public func pageOlder() async -> PageOutcome? {
        await act(.pageOlder, as: PageOutcome.self).answer
    }

    /// Sends the draft with the review's drafts after its words, naming
    /// exactly those, so the agent's host marks them sent when it accepts
    /// the message. Nothing is sent when the review cannot be read or holds
    /// no drafts.
    public func sendWithReview(_ draft: Draft) async -> Result<SendOutcome, RuntimeFailure> {
        await act(.sendWithReview(draft), as: SendOutcome.self)
    }

    /// Opens the agent's review page on the chat, or opens the open one
    /// again; from then the chat's deltas carry the page whenever it moves.
    public func openReview(baseBranch: String?, refresh: Bool) async -> ReviewOutcome? {
        await act(.openReview(refresh: refresh, baseBranch: baseBranch), as: ReviewOutcome.self).answer
    }

    /// Fetches the bodies of `paths` for the view the page shows; the page
    /// moves as each batch lands.
    public func reviewFiles(_ paths: [String]) async -> ReviewOutcome? {
        await act(.reviewFiles(paths), as: ReviewOutcome.self).answer
    }

    public func reviewContext(_ ask: ReviewContextAsk) async -> ReviewOutcome? {
        await act(.reviewContext(ask), as: ReviewOutcome.self).answer
    }

    public func editReview(_ changes: [ReviewChange]) async -> ReviewOutcome? {
        await act(.editReview(changes), as: ReviewOutcome.self).answer
    }

    public func chooseInReview(_ choice: ReviewChoice) { request(.chooseInReview(choice)) }

    public func reviewPage() -> ReviewPage? {
        request(.reviewPage, as: ReviewPage?.self).answer ?? nil
    }

    public func reviewAnchor(from: Int, to: Int) -> ReviewAnchor? {
        guard let from = UInt32(exactly: from), let to = UInt32(exactly: to) else { return nil }
        return request(.reviewAnchor(from: from, to: to), as: ReviewAnchor?.self).answer ?? nil
    }

    public func closeReview() { request(.closeReview) }

    public func reviewRound(_ sent: SentReviewRef) async -> ReviewPage? {
        await act(.reviewRound(sent), as: ReviewPage?.self).answer ?? nil
    }

    /// Fetches the files changed for `comparison`, without a patch; the
    /// overview lists them from then on.
    public func openOverview(_ comparison: Comparison) async -> Result<Overview, RuntimeFailure> {
        await act(.openOverview(comparison), as: Overview.self)
    }

    public func attachmentRefusal(name: String, mime: String, size: Int) -> String? {
        request(.attachmentRefusal(name: name, mime: mime, size: UInt64(size)), as: String?.self)
            .answer ?? nil
    }

    public func blobFailed(_ hash: [UInt8]) -> Bool {
        request(.blobFailed(hash), as: Bool.self).answer ?? false
    }

    public func fetchBlob(_ hash: [UInt8]) { request(.fetchBlob(hash)) }

    // MARK: - Attachment bytes

    /// Stores an attachment's bytes, answering the reference a draft carries.
    /// A call of its own, not a `ChatAct`: the bytes cross as bytes.
    public func putBlob(
        _ data: Data, name: String, mime: String
    ) async -> Result<BlobRef, RuntimeFailure> {
        await ticketed(BlobRef.self) { live in
            data.withUnsafeBytes { bytes in
                name.withCString { name in
                    mime.withCString { mime in
                        amux_session_put_blob(
                            live, bytes.bindMemory(to: UInt8.self).baseAddress, bytes.count,
                            name, mime)
                    }
                }
            }
        }
    }

    /// An attachment's bytes, where this phone holds them. A call of its
    /// own, not a `ChatRequest`: the bytes cross as bytes.
    public func blob(_ hash: [UInt8]) -> Data? {
        let bytes = call(AmuxBytes(data: nil, len: 0)) { live in
            Bridge.json(hash).withCString { amux_session_blob(live, $0) }
        }
        guard let data = bytes.data else { return nil }
        defer { amux_bytes_free(bytes) }
        return Data(bytes: data, count: bytes.len)
    }

    /// Starts an act on the core queue and waits for its `{"Ok": T}` or
    /// `{"Err": reason}`.
    private func ticketed<T: Decodable & Sendable>(
        _ type: T.Type, _ start: @escaping @Sendable (OpaquePointer) -> UInt64
    ) async -> Result<T, RuntimeFailure> {
        Bridge.answer(T.self, await loop.answer { [self] _ in call(nil) { start($0) } })
    }
}
