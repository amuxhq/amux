import AmuxFeed
import AmuxTerminal
import AmuxValues
import AmuxWords
import CryptoKit
import Foundation
import Observation

/// What a chat screen reads and acts on: an open chat on the runtime, or a
/// scripted stand-in where there is no runtime to open one on. The chat
/// opens whole; after that, whoever owns the model hands it each
/// `ChatDelta` the source moves by.
public protocol ChatSource: AnyObject, Sendable {
    /// The chat whole, for a model opening on it: every key, the frame and
    /// the views around it. Every delta after it says what moved since.
    func opening() -> ChatDelta
    /// Where the reader is: at the newest row, or in history.
    func follow(_ following: Bool)
    /// Rows for these keys, as the feed draws them: for a cell drawn for
    /// the first time, or after a reload.
    func rows(for keys: [String]) -> [Row]
    func send(_ draft: Draft) async -> Result<SendOutcome, RuntimeFailure>
    func answer(_ ask: String, choice: Int, note: String?) async -> ActOutcome?
    func answer(_ ask: String, responses: [QuestionResponse]) async -> ActOutcome?
    func replyInstead(_ ask: String, text: String, soFar: [QuestionResponse]) async -> ActOutcome?
    /// Opens or closes the run `member` sits in; the next delta carries its
    /// rows drawn so, and it stays open as it grows.
    func toggleRun(_ member: String)
    /// Opens or closes the group of calls that opened agents `member`
    /// belongs to ("4 subagents"); the next delta carries its rows drawn
    /// so. Opening one of those agents is a separate gesture.
    func toggleGroup(_ member: String)
    /// Opens or closes a finished turn by its id; the next delta splices
    /// its work in under its line, or takes it out, as the work is read.
    func toggleTurn(_ turn: UInt64)
    func answerForm(_ ask: String, values: [FormValue]) async -> ActOutcome?
    func withdraw(_ input: [UInt8]) async -> ActOutcome?
    /// A queued or sent prompt as the draft it came from, attachments whole.
    func draft(of input: [UInt8]) -> Draft?
    func sendNow(_ input: [UInt8]) async -> ActOutcome?
    func resend(_ input: [UInt8]) async -> SendOutcome?
    func discard(_ input: [UInt8])
    func interrupt() async -> ActOutcome?
    /// Stops one background job by the key its `JobStop` gives.
    func stopJob(_ key: String) async -> ActOutcome?
    func change(_ setting: SettingChange) async -> ActOutcome?
    func resume(with draft: Draft) async -> ActOutcome?
    /// Asks for the page before the oldest row; the runtime picks its size.
    func pageOlder() async -> PageOutcome?
    /// Asks for everything between the oldest row and the person's message
    /// at `order`; nothing arriving says the chat no longer goes back to it.
    func pageTo(_ order: UInt64) async -> PageOutcome?
    /// The person's messages at `orders` as small cards, without those
    /// nobody can give now.
    func messages(_ orders: [UInt64]) async -> [MessageCard]
    /// Why an attachment would be refused before anything of it is stored,
    /// in words naming the file; nil when it may go.
    func attachmentRefusal(name: String, mime: String, size: Int) -> String?
    func putBlob(_ data: Data, name: String, mime: String) async -> Result<BlobRef, RuntimeFailure>
    func blob(_ hash: [UInt8]) -> Data?
    func blobFailed(_ hash: [UInt8]) -> Bool
    func fetchBlob(_ hash: [UInt8])
    /// A file a page opened from the chat asked for, by its absolute path
    /// on the agent's device.
    func pageFile(_ path: String) async -> Result<PageFile, RuntimeFailure>
    /// Runs a draft that names a command the client runs itself (`/model`,
    /// `/effort`, `/rename`) or one the agent does not run; `.send` says to
    /// send it as typed.
    func command(_ draft: Draft) async -> CommandOutcome?
    /// The draft this device kept for the agent when the chat opened.
    func keptDraft() -> Draft?
    /// Keeps the draft as it now stands, past the chat and the app.
    func keep(_ draft: Draft)

    // The agent's review, read and changed at the agent's host. The page
    // open on the chat moves in the deltas' `review`.

    /// Sends the draft with the review's drafts after its words, naming
    /// exactly those comments; nothing goes when the review holds none.
    func sendWithReview(_ draft: Draft) async -> Result<SendOutcome, RuntimeFailure>
    /// Opens the review page on the chat, or opens the open one again:
    /// `baseBranch` picks the base anew, `refresh` takes a snapshot even
    /// with drafts, moving them onto it.
    func openReview(baseBranch: String?, refresh: Bool) async -> ReviewOutcome?
    /// Fetches these files' bodies for the view the page shows.
    func reviewFiles(_ paths: [String]) async -> ReviewOutcome?
    /// Loads lines of the file at `path` the page leaves out.
    func reviewLines(_ path: String, _ lines: ReviewLines) async -> ReviewOutcome?
    /// What in the change matches `words`; nil with no page open.
    func findInReview(_ words: String) -> ReviewFound?
    /// Makes changes to the review, all or none; with no page open too.
    func editReview(_ changes: [ReviewChange]) async -> ReviewOutcome?
    /// A choice made on the page; the next delta carries the page drawn so.
    func chooseInReview(_ choice: ReviewChoice)
    /// Re-prioritizes host file streaming around the visible files, cancelling
    /// any previous background stream.
    func prioritizeReviewFiles(_ paths: [String])
    /// The page open on the chat, as handed over from now; nil with none.
    func reviewPage() -> ReviewPage?
    /// The lines a selection of the handed page's rows, from one index to
    /// another, would be commented on; nil for a selection with no line or
    /// across files.
    func reviewAnchor(from: Int, to: Int) -> ReviewAnchor?
    /// Closes the page: no delta carries it again.
    func closeReview()
    /// The page of the round a review sent into the chat closed, read from
    /// the agent's host apart from any page open on the chat; nil once the
    /// host holds none of it, when the text the agent read is what shows.
    func reviewRound(_ sent: SentReviewRef) async -> ReviewPage?

    // The workspace's terminals: shells that run on the agent's host,
    // which emulates them, so every device draws the same screen. The list
    // and the open one move in the deltas' `terminals` and `terminal`.

    /// Follows the workspace's terminals until let go.
    func followTerminals()
    func unfollowTerminals()
    /// A terminal is about to be opened; keys typed from now on are held
    /// for it.
    func expectTerminal()
    /// Opens terminal `id`, or with none the one used last, or a new one
    /// when there is none or `new` asks, drawn `cols` by `rows`.
    func openTerminal(_ id: String?, new: Bool, cols: Int, rows: Int, dark: Bool) async -> TerminalOutcome?
    /// Leaves the open terminal; `onPurpose` (its tab closed) ends it too
    /// when it waits at its prompt and no other device views it.
    func closeTerminal(onPurpose: Bool)
    /// The tab of terminal `id`, left earlier for another, is closed: it
    /// ends as closing the open one on purpose would end it.
    func closeLeftTerminal(_ id: String)
    func endTerminal(_ id: String) async -> TerminalOutcome?
    func renameTerminal(_ id: String, to name: String) async -> TerminalOutcome?
    /// Captures a command, rows or the screen of the open terminal as an
    /// attachment for the composer.
    func captureTerminal(_ of: TerminalCaptureOf) async -> TerminalOutcome?
    func pressTerminal(_ press: TerminalKeyPress)
    /// A key of the phone's row above its keyboard.
    func terminalRowKey(_ key: TerminalRowKey)
    /// ⌃ on that row, tapped once or twice.
    func terminalControl(double: Bool)
    func pasteTerminal(_ text: String)
    /// A tap on the screen: in the command being typed it moves the cursor
    /// there, and answers true.
    func tapTerminal(line: UInt32, column: UInt32) -> Bool
    /// The scroll wheel, for a program that takes the mouse.
    func wheelTerminal(up: Bool, line: UInt32, column: UInt32)
    func focusTerminal(_ focused: Bool)
    func resizeTerminal(cols: Int, rows: Int)
    /// "Use this window": the terminal takes this view's size again.
    func raiseTerminal()
    func terminalAppearance(dark: Bool)
    /// The text of a selection or of a command's output, once the history
    /// it covers is fetched.
    func copyTerminal(_ of: TerminalCopyOf) async -> TerminalOutcome?
    func terminalCursorRoom() -> TerminalCursorRoom?
    func terminalWord(at point: TerminalPoint) -> TerminalSelection?
    /// History lines from row `first`, as far as they are held; the rest
    /// are fetched, and a delta says when they land.
    func terminalHistory(first: UInt64, count: UInt64) -> [TerminalHistoryLine]
}

extension ChatSource {
    public func pageFile(_ path: String) async -> Result<PageFile, RuntimeFailure> {
        .failure(RuntimeFailure("This chat reads no pages"))
    }

    /// A source holding its whole chat has nothing to page in.
    public func pageTo(_ order: UInt64) async -> PageOutcome? { .arrived(0) }
    public func messages(_ orders: [UInt64]) async -> [MessageCard] { [] }

    /// A source with no client commands of its own sends every draft.
    public func command(_ draft: Draft) async -> CommandOutcome? { .send }
    /// A source that keeps no drafts opens with none and forgets what is
    /// typed.
    public func keptDraft() -> Draft? { nil }
    /// A source whose attachments are all at hand never fails to fetch one.
    public func blobFailed(_ hash: [UInt8]) -> Bool { false }
    public func fetchBlob(_ hash: [UInt8]) {}
    public func keep(_ draft: Draft) {}
    /// A source whose agent has no review: its host offers none, so there
    /// is never a page, a chip or drafts to send.
    public func sendWithReview(_ draft: Draft) async -> Result<SendOutcome, RuntimeFailure> {
        .failure(RuntimeFailure(String(localized: "This agent has no review to send.")))
    }
    public func openReview(baseBranch: String?, refresh: Bool) async -> ReviewOutcome? { .unavailable }
    public func reviewFiles(_ paths: [String]) async -> ReviewOutcome? { .unavailable }
    public func reviewLines(_ path: String, _ lines: ReviewLines) async -> ReviewOutcome? { .unavailable }
    public func findInReview(_ words: String) -> ReviewFound? { nil }
    public func editReview(_ changes: [ReviewChange]) async -> ReviewOutcome? { .unavailable }
    public func chooseInReview(_ choice: ReviewChoice) {}
    public func prioritizeReviewFiles(_ paths: [String]) {}
    public func reviewPage() -> ReviewPage? { nil }
    public func reviewAnchor(from: Int, to: Int) -> ReviewAnchor? { nil }
    public func closeReview() {}
    public func reviewRound(_ sent: SentReviewRef) async -> ReviewPage? { nil }
    /// A source whose host offers no terminals.
    public func followTerminals() {}
    public func unfollowTerminals() {}
    public func expectTerminal() {}
    public func openTerminal(
        _ id: String?, new: Bool, cols: Int, rows: Int, dark: Bool
    ) async -> TerminalOutcome? { nil }
    public func closeTerminal(onPurpose: Bool) {}
    public func closeLeftTerminal(_ id: String) {}
    public func endTerminal(_ id: String) async -> TerminalOutcome? { nil }
    public func renameTerminal(_ id: String, to name: String) async -> TerminalOutcome? { nil }
    public func captureTerminal(_ of: TerminalCaptureOf) async -> TerminalOutcome? { nil }
    public func pressTerminal(_ press: TerminalKeyPress) {}
    public func terminalRowKey(_ key: TerminalRowKey) {}
    public func terminalControl(double: Bool) {}
    public func pasteTerminal(_ text: String) {}
    public func tapTerminal(line: UInt32, column: UInt32) -> Bool { false }
    public func wheelTerminal(up: Bool, line: UInt32, column: UInt32) {}
    public func focusTerminal(_ focused: Bool) {}
    public func resizeTerminal(cols: Int, rows: Int) {}
    public func raiseTerminal() {}
    public func terminalAppearance(dark: Bool) {}
    public func copyTerminal(_ of: TerminalCopyOf) async -> TerminalOutcome? { nil }
    public func terminalCursorRoom() -> TerminalCursorRoom? { nil }
    public func terminalWord(at point: TerminalPoint) -> TerminalSelection? { nil }
    public func terminalHistory(first: UInt64, count: UInt64) -> [TerminalHistoryLine] { [] }
}

/// A review sent into the chat, as its chip names it, for opening its
/// round.
public struct SentRound: Identifiable, Equatable, Sendable {
    public let sent: SentReviewRef
    /// What the agent read, shown when its host no longer holds the round.
    public let text: String

    public init(sent: SentReviewRef, text: String) {
        self.sent = sent
        self.text = text
    }

    /// The review and the input that sent it name one message's round for
    /// good: the host records the round with the input whose taking closed
    /// it.
    public var id: String {
        let named = [sent.reviewId, sent.inputId]
        return named.map { $0.map { String(format: "%02x", $0) }.joined() }.joined(separator: "/")
    }
}

/// What a client command asks of the screen: a picker or the rename card.
public enum ChatAsk: Equatable, Sendable {
    case settings
    case rename
}

extension Row {
    /// It shows an attachment whose bytes it may be waiting on.
    fileprivate var holdsAttachment: Bool {
        let isAttachment: (ProsePart) -> Bool = {
            if case .attachment = $0 { true } else { false }
        }
        return switch kind {
        case .image: true
        case .prompt(let text, _): text.contains(where: isAttachment)
        case .prose(let text, _, _): text.contains(where: isAttachment)
        default: false
        }
    }
}

/// One row of the list, held by its key. A cell observes only its own row,
/// so a change to one item redraws one cell.
@MainActor
@Observable
public final class RowCell: Identifiable {
    public let id: String
    public fileprivate(set) var row: Row?
    /// The chat's revision when the row was last read: the list compares
    /// it with the revision it last laid out to find the rows to measure
    /// again, so a row read twice before the list looks is not missed.
    @ObservationIgnored public fileprivate(set) var revision: Int
    /// Moves when an attachment this row shows lands or fails. Its own
    /// value, because writing an equal row notifies no one.
    public fileprivate(set) var attachmentRevision = 0

    init(id: String, row: Row?, revision: Int) {
        self.id = id
        self.row = row
        self.revision = revision
    }
}

/// Asking for older rows, as the top of the list says it.
public enum ChatPaging: Equatable, Sendable {
    case idle
    case fetching
    /// Older history is held only by the agent's machine, which cannot be
    /// reached; the next scroll to the top asks again.
    case unreachable
    case failed(String)
}

/// One open chat as the phone's and the Mac's lists hold it.
///
/// The chat is the shared feed: the rows that draw, in order, each already
/// placed in its run, with each finished turn folded unless the reader
/// opened it. The model holds the sequence of row ids as the runtime's
/// splices move it, and each cell holds its row: handed over by the delta
/// of every change to it, so only that cell redraws. A splice can land
/// anywhere in the sequence (a turn opening or folding, a page of older
/// entries, a new row); a list keeps the reader's place by row id through
/// it. A Reset's swap, or the reload of a head that moved on while the
/// reader was in history, hands the whole sequence over again.
///
/// The sequence is the session's window. While the reader follows, the
/// window keeps the newest entries up to its cap and drops the oldest as
/// new ones arrive; in history it stays put and grows only by pages, and
/// what arrives meanwhile is held by the session, which the frame reports
/// and New activity shows. The model tells the session each time the
/// reader leaves or returns to the newest row.
///
/// The list lays out only the rows near the screen, so the whole sequence
/// is its data and nothing here bounds what it draws. It watches
/// `sequence` for the keys changing and reads `ids` when it does; a cell
/// watches its own row and never the sequence, so an arrival redraws the
/// cell it lands in and nothing else.
@MainActor
@Observable
public final class ChatModel: TerminalSurface {
    /// How long an empty chat waits before saying it is loading, so a chat
    /// that fills at once never flashes the hint.
    public static let loadingHintDelay: Duration = .milliseconds(300)

    /// The chat the model reads and acts on: until it has opened, one that
    /// holds nothing and refuses every act.
    @ObservationIgnored public private(set) var source: ChatSource
    /// Every row key the chat holds, oldest first. Not observed, so a cell
    /// that reads past its own row (for its rail) does not redraw when the
    /// sequence changes; the list watches `sequence` instead.
    /// The refused prompts already put back in the draft, so one the send's
    /// outcome and a later frame both report comes back once.
    @ObservationIgnored private var takenBack: Set<[UInt8]> = []
    @ObservationIgnored public private(set) var ids: [String] = []
    /// Bumped whenever `ids` changes: by a splice, or swapped whole.
    public private(set) var sequence = 0
    /// Bumped whenever cells were read again, each stamped with it: a cell
    /// redraws itself on its row, but the list decides its height and
    /// measures the rows stamped since it last laid out.
    public private(set) var revision = 0
    /// The attachment showing in the system's preview, as a file.
    public var opened: URL?
    /// The attachment asked to open whose bytes have not landed.
    @ObservationIgnored private var opening: BlobRef?
    /// Whether the chat holds no rows: what an empty chat's notices read,
    /// without watching the sequence.
    public private(set) var empty = true
    /// Each held key's index in `ids`.
    @ObservationIgnored private var places: [String: Int] = [:]
    /// How many rows the chat holds. Only a cell with nothing drawn below it
    /// reads this, so a row arriving under the newest drawn row redraws
    /// just that cell's rail.
    public private(set) var heldCount = 0
    @ObservationIgnored private var cells: [String: RowCell] = [:]
    /// The full latest frame, always current for direct reads.
    @ObservationIgnored private var latestFrame: ChatFrame?
    /// The latest frame with its fast-moving field (`composer.activity`)
    /// cleared, so views observing `frame` (headers, composers, footers) do
    /// not invalidate on every step of a streaming activity. Views that
    /// display activity observe `activity` directly.
    private var staticFrame: ChatFrame?
    public var frame: ChatFrame? {
        _ = staticFrame
        return latestFrame
    }
    /// What the agent is doing right now, tracked separately from `frame`.
    public private(set) var activity: Activity?
    public private(set) var ask: AskCard?
    /// Interactive ask reducer draft kept on the head ask so leaving the chat
    /// and coming back loses none of it, until that ask closes.
    @ObservationIgnored private var askKept: (ask: String, draft: AskDraft)?
    @ObservationIgnored private var askLastTransition: AskTransition?
    /// The tasks, background jobs, failed tool servers and usage near a
    /// limit around the chat.
    public private(set) var overview: Overview?
    /// What the agent offers to change, the current values marked.
    public private(set) var settings: SettingsView?
    /// How each agent a held row opens stands, by its id, as the fleet has
    /// it. A call row names its agent and nothing more, so the fleet moving
    /// changes no row: the delta's `agents` says what moved instead.
    public private(set) var openedAgents: [[UInt8]: OpenedAgent] = [:]
    /// How the agents the held rows open that are still at work or waiting
    /// on the person stand, for the activity line to say while one of them
    /// waits on the person.
    public private(set) var liveSubagents: GroupState = .empty
    /// The row carrying the live mark while the agent works; with none, its
    /// activity takes a line of its own under the rows.
    public private(set) var live: LiveRow?
    /// What each group of calls that opened agents comes to, by its first
    /// call, which is where its one row draws.
    public private(set) var groupStates: [String: GroupState] = [:]
    /// Rows the reader opened: a subagent's steps, or a row's detail.
    public private(set) var expanded: Set<String> = []
    public private(set) var paging: ChatPaging = .idle
    /// The chat is still empty a moment after opening.
    public private(set) var loadingHint = false
    /// The reader is at the newest row, so new rows are followed.
    public private(set) var following = true
    /// The line of the turn the reader last opened or closed, by row id:
    /// the list holds it where it stands on screen while the turn's work
    /// goes in under it, page by page, and comes out again, until the
    /// reader moves the list themselves.
    @ObservationIgnored public private(set) var heldRow: String?
    /// Rows arrived while the reader is in history: the session holds them
    /// apart until the reader returns.
    public var newActivity: Bool { !following && frame?.arrivalsHeld == true }
    /// Bumped whenever the list should go to its newest row: a swap, a send,
    /// or the reader asking.
    public private(set) var toNewest = 0
    public var draft = "" {
        didSet {
            guard draft != oldValue, !regathering else { return }
            movePlaces(from: oldValue, to: draft)
            keepDraft()
        }
    }
    public private(set) var attachments: [DraftAttachment] = [] {
        didSet { if attachments != oldValue, !regathering { keepDraft() } }
    }
    /// Where each of `attachments` sits among the draft's characters, in the
    /// same order, and where the sent text marks it. The field draws the
    /// chips among the words and gives each one its place (`compose`); one
    /// put back after every word has none, and follows every word typed
    /// after it.
    @ObservationIgnored private var attachmentPlaces: [Int?] = []
    /// Set while the draft, its attachments and their places change together,
    /// so none of them is read half changed.
    @ObservationIgnored private var regathering = false
    /// Told the draft as it stands each time it changes, so it can be kept
    /// past the session and the app: the phone's drafts live with its own
    /// daemon.
    @ObservationIgnored public var keeping: (@MainActor (Draft) -> Void)?
    /// Kept for the list that draws this chat, across the times it draws
    /// it: what it measured the rows at, so opening the chat again
    /// measures only the rows that changed. Only the list reads it.
    @ObservationIgnored public var listMemory: AnyObject?
    /// Attachments still being stored.
    public private(set) var uploading = 0
    /// The bytes of the attachments put in the draft and not stored yet, by
    /// hash: what shows them until the agent's host can.
    @ObservationIgnored private var storing: [[UInt8]: Data] = [:]
    /// The newest `store` on its way, which ends after those before it.
    @ObservationIgnored private var lastStore: Task<Void, Never>?
    /// A send or resume on its way.
    public private(set) var sending = false
    /// What went wrong with the last thing the person did, until the next.
    public private(set) var notice: String?
    /// Where the person's messages are in the whole chat, oldest first, the
    /// ones not loaded among them.
    public private(set) var marks: [MessageMark] = []
    /// The message the reader asked to go to, until its row is here.
    public private(set) var seeking: UInt64?
    /// Whether the reader followed the newest row when they asked, which
    /// they do again if they never get there.
    @ObservationIgnored private var followedBefore = false
    /// The message the list should go to now, its row here.
    public private(set) var jump: MessageJump?
    /// What the messages read so far say, by their orders.
    public private(set) var messageCards: [UInt64: MessageCard] = [:]
    /// The messages read or being read since the reader last came to look.
    @ObservationIgnored private var cardsAsked: Set<UInt64> = []
    /// Whether the opening is in; deltas before it wait in `early`.
    @ObservationIgnored private var openingIn = true
    /// The model has no chat to act on yet. A page drawn meanwhile, such as
    /// a review or a terminal left open beside the chat, asks for its own
    /// as it shows, which waits here for the chat.
    @ObservationIgnored private var stillOpening = false
    @ObservationIgnored private var early: [ChatDelta] = []
    /// The latest read of rows away from the main actor, for a test to
    /// wait on.
    @ObservationIgnored var reading: Task<Void, Never>?
    /// The agent's review page while it is open on the chat: the review
    /// read and written at the agent's host, which every client of the
    /// agent sees.
    public private(set) var reviewPage: ReviewSession?
    /// The chip a send carried the review's drafts under, held back until
    /// the agent's row says something new of them: the host marks the drafts
    /// sent as it accepts the message, and the chip would otherwise offer
    /// them again for the moment before the row says so.
    private var sentChip: ReviewChip?
    /// Dictation into the draft; the app's speech recogniser drives it.
    public var dictation = DictationState()

    /// - Parameters:
    ///   - loadingHintAfter: how long an empty chat waits before saying it
    ///     is loading; zero says so from the first frame.
    ///   - openingInBackground: read the chat's opening off the main actor.
    ///     The runtime builds the rows it hands over, parsing their
    ///     markdown, so the app's chats open this way; a delta arriving
    ///     first waits for the opening it follows.
    public init(
        source: ChatSource, loadingHintAfter: Duration = ChatModel.loadingHintDelay,
        openingInBackground: Bool = false
    ) {
        self.source = source
        guard openingInBackground else {
            open(source.opening())
            if ids.isEmpty { waitForRows(loadingHintAfter) }
            return
        }
        openingIn = false
        waitForRows(loadingHintAfter)
        readOpening(of: source)
    }

    /// A model for a chat still opening: a screen draws it at once, empty
    /// with its composer, and it fills once `connect` hands it the chat.
    public init(loadingHintAfter: Duration = ChatModel.loadingHintDelay) {
        source = Unopened()
        openingIn = false
        stillOpening = true
        waitForRows(loadingHintAfter)
    }

    /// The chat opened: the model reads its opening off the main actor and
    /// acts on it from now on.
    public func connect(_ source: ChatSource) {
        self.source = source
        if followingTerminals { source.followTerminals() }
        askForWhatWaited()
        readOpening(of: source)
    }

    /// The chat could not be opened; the screen says why.
    public func failedToOpen(_ failure: RuntimeFailure) {
        notice = failure.description
        askForWhatWaited()
    }

    /// What a page asked for before the chat opened, asked of the chat now;
    /// of one that could not open, so the page says so.
    private func askForWhatWaited() {
        stillOpening = false
        reviewPage?.connect(source)
        if let ask = terminalAsked { open(terminal: ask) }
    }

    /// The runtime builds the rows it hands over, parsing their markdown,
    /// so the opening is read off the main actor; a delta arriving first
    /// waits for the opening it follows.
    private func readOpening(of source: ChatSource) {
        reading = Task { [weak self] in
            let opening = await Task.detached { source.opening() }.value
            self?.open(opening)
        }
    }

    private func open(_ opening: ChatDelta) {
        if case .reload(let keys)? = opening.keys { hold(keys: keys) }
        fill(opening.rows)
        show(opening)
        if let marks = opening.marks { self.marks = marks }
        if let page = opening.review { reviewPage?.apply(page) }
        if let list = opening.terminals { terminals = list }
        if let moved = opening.terminal { terminalMoved(moved) }
        if let unsent = opening.terminalUnsent { terminalUnsent = unsent }
        openingIn = true
        let early = self.early
        self.early = []
        early.forEach(apply)
    }

    // MARK: - Reading

    /// What moved in the chat since the last delta: the sequence at its
    /// edges or whole, the rows that changed, and the frame, the card and
    /// the strip where they moved.
    public func apply(_ delta: ChatDelta) {
        guard openingIn else {
            early.append(delta)
            return
        }
        Intervals.measure(.deltaApply) { applyNow(delta) }
    }

    private func applyNow(_ delta: ChatDelta) {
        if delta.keys != nil || !delta.rows.isEmpty {
            Signposts.emit(.transcriptCommit)
        }
        switch delta.keys {
        case .reload(let keys)?: swap(keys, handed: Set(delta.rows.map(\.id)))
        case .splices(let splices)?: splice(splices)
        case nil: break
        }
        fill(delta.rows)
        show(delta)
        if let page = delta.review { reviewPage?.apply(page) }
        else if let patch = delta.reviewPatch { reviewPage?.apply(patch) }
        if let list = delta.terminals { terminals = list }
        if let moved = delta.terminal { terminalMoved(moved) }
        if let unsent = delta.terminalUnsent { terminalUnsent = unsent }
        // A row changes when an attachment it shows lands or fails.
        if !delta.rows.isEmpty { openIfLanded() }
        if let marks = delta.marks { self.marks = marks }
        arrive()
    }

    /// The cell for a key, its row read now if it never was. Every key a
    /// delta hands over comes with its row, so this read is a fallback for
    /// a source that hands over keys alone. It is on the main actor on
    /// purpose: the list lays a cell out the moment it asks, and a row
    /// arriving after would be measured empty and then jump.
    public func cell(for id: String) -> RowCell {
        if let cell = cells[id] { return cell }
        let row = Intervals.measure(.cellRead) { source.rows(for: [id]).first }
        let cell = RowCell(id: id, row: row, revision: revision)
        cells[id] = cell
        return cell
    }

    /// The revision a drawn row was last read at; a row not drawn has none
    /// to measure again.
    public func revision(of id: String) -> Int {
        cells[id]?.revision ?? 0
    }

    /// The row below this one: what decides whether its rail runs on. The
    /// feed holds only rows that draw, so it is the next one.
    public func row(below id: String) -> Row? {
        if let place = places[id], place + 1 < ids.count { return cell(for: ids[place + 1]).row }
        // Nothing below yet: the next row to arrive may be the one.
        _ = heldCount
        return nil
    }

    /// Opens or closes a row's own detail. Every drawn row is measured
    /// again, since what draws moved without the rows themselves changing.
    public func toggle(_ id: String) {
        if expanded.contains(id) {
            expanded.remove(id)
        } else {
            expanded.insert(id)
        }
        guard !cells.isEmpty else { return }
        revision += 1
        for cell in cells.values { cell.revision = revision }
    }

    public func isExpanded(_ id: String) -> Bool {
        expanded.contains(id)
    }

    /// Opens or closes a run, by the shared fold; its rows say which, as
    /// the next delta hands them over.
    public func toggleRun(_ run: Run) {
        source.toggleRun(run.last)
    }

    /// The agent a call row opens, as the fleet has it: nil when the row
    /// opens none, or this client's fleet does not hold the agent yet, and
    /// then the row's own state is all there is to say.
    public func opened(by row: Row) -> OpenedAgent? {
        row.opens.flatMap { openedAgents[$0] }
    }

    /// What a group's agents come to, by the fleet.
    public func state(of group: SubagentGroup) -> GroupState? {
        groupStates[group.first]
    }

    /// Opens or closes a group of calls that opened agents, by the shared
    /// fold; its rows say which, as the next delta hands them over.
    public func toggleGroup(_ group: SubagentGroup) {
        source.toggleGroup(group.first)
    }

    /// Opens or closes a finished turn's work under its line, or the
    /// running turn's earlier work under its row, that row being `id`; the
    /// row says which, and the next deltas splice the work in as it is
    /// read. Nothing on screen moves for it: the work pushes what is below
    /// the line down, so the reader no longer follows the newest row, and
    /// the list holds the line where it is.
    public func toggleTurn(_ turn: UInt64, at id: String) {
        heldRow = id
        setFollowing(false)
        source.toggleTurn(turn)
    }

    /// The reader moved the list: it holds whatever they read from now on,
    /// not the turn line they last tapped.
    public func readerMoved() {
        heldRow = nil
        stopSeeking()
    }

    /// An attachment's bytes where this phone holds them; asking starts the
    /// fetch, and the row changes when they land.
    public func bytes(of blob: BlobRef) -> Data? {
        storing[blob.hash] ?? source.blob(blob.hash)
    }

    /// Fetching an attachment's bytes failed.
    public func fetchFailed(of blob: BlobRef) -> Bool {
        source.blobFailed(blob.hash)
    }

    /// Opens an attachment in the system's preview, as soon as its bytes are
    /// here: after a failure this fetches it again.
    public func open(attachment blob: BlobRef) {
        if let data = storing[blob.hash] {
            opened = Self.saved(data, as: blob)
            return
        }
        if source.blobFailed(blob.hash) { source.fetchBlob(blob.hash) }
        opening = blob
        openIfLanded()
    }

    private func openIfLanded() {
        guard let blob = opening else { return }
        if let data = source.blob(blob.hash) {
            opening = nil
            opened = Self.saved(data, as: blob)
        } else if source.blobFailed(blob.hash) {
            opening = nil
        }
    }

    /// The preview reads a file, and chooses how by its extension, so the
    /// bytes are written under the attachment's own name, in a folder of
    /// their own so that two files with one name do not meet.
    private static func saved(_ data: Data, as blob: BlobRef) -> URL? {
        let folder = FileManager.default.temporaryDirectory
            .appendingPathComponent("attachments", isDirectory: true)
            .appendingPathComponent(
                blob.hash.map { String(format: "%02x", $0) }.joined(), isDirectory: true)
        let file = folder.appendingPathComponent(savedFileName(name: blob.name, mime: blob.mime))
        do {
            try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
            try data.write(to: file, options: .atomic)
            return file
        } catch {
            return nil
        }
    }

    /// The feed's rows moved: each splice, top first, replaces the rows it
    /// removes after its anchor with the rows it inserts. Rows both sides
    /// hold never trade places, so a splice only ever takes out the rows
    /// straight after its anchor.
    private func splice(_ splices: [Splice]) {
        guard !splices.isEmpty else { return }
        var keys = ids
        for splice in splices {
            let at = splice.after.flatMap { after in keys.firstIndex(of: after).map { $0 + 1 } } ?? 0
            let removed = Set(splice.removed)
            var end = at
            while end < keys.count, removed.contains(keys[end]) { end += 1 }
            keys.replaceSubrange(at..<end, with: splice.inserted)
        }
        for key in Set(ids).subtracting(keys) { cells[key] = nil }
        if !keys.isEmpty { loadingHint = false }
        hold(keys: keys)
    }

    /// A Reset's transcript was swapped in: every key may be new. Cells the
    /// new sequence keeps take the rows the swap handed over, any it did not
    /// hand over are read again in place, and the list goes to the newest
    /// row.
    private func swap(_ keys: [String], handed: Set<String>) {
        hold(keys: keys)
        cells = cells.filter { places[$0.key] != nil }
        refresh(cells.keys.filter { !handed.contains($0) })
        loadingHint = false
        // Its origin may number the messages afresh.
        messageCards = [:]
        cardsAsked = []
        // A message asked for may be one of the new rows: it stays sought.
        setFollowing(true)
        toNewest += 1
    }

    /// Where the reader is, told to the session whenever it changes.
    private func setFollowing(_ value: Bool) {
        guard following != value else { return }
        following = value
        source.follow(value)
    }

    private func hold(keys: [String]) {
        ids = keys
        places = Dictionary(uniqueKeysWithValues: keys.enumerated().map { ($1, $0) })
        sequenceChanged()
    }

    /// `ids` changed: what watches the sequence, and what watches its
    /// count or its emptiness, is told only if that moved.
    private func sequenceChanged() {
        sequence += 1
        if heldCount != ids.count { heldCount = ids.count }
        if empty != ids.isEmpty { empty = ids.isEmpty }
    }

    /// Reads every held cell again and stamps it, so the list measures it
    /// again: after a swap, what each kept key draws may have moved. The
    /// rows are read off the main actor, since reading them builds them
    /// and parses their markdown, and each cell keeps its row until they
    /// come; a cell a delta handed a newer row meanwhile keeps that one.
    private func refresh(_ keys: [String]) {
        guard !keys.isEmpty else { return }
        let asked = revision
        let source = self.source
        reading = Task { [weak self] in
            let rows = await Task.detached { source.rows(for: keys) }.value
            self?.refreshed(rows, askedAt: asked)
        }
    }

    private func refreshed(_ rows: [Row], askedAt asked: Int) {
        let next = revision + 1
        var moved = false
        for row in rows {
            guard let cell = cells[row.id], cell.revision <= asked else { continue }
            cell.row = row
            cell.revision = next
            moved = true
        }
        if moved {
            revision = next
        }
    }

    /// Rows a delta handed over, each into its cell, made now for a row not
    /// yet drawn: the runtime hands over the row of every key it hands
    /// over, built off the main actor, so a list draws from what it holds
    /// and reads nothing as it scrolls. A new cell is stamped with the
    /// revision too, which a list that never measured it passes over. A row
    /// that reads as it did passes: an item arrives as it streams and again
    /// whole, usually drawing the same row, and measuring it again would lay
    /// the whole list out again for nothing.
    private func fill(_ rows: [Row]) {
        let next = revision + 1
        var moved = false
        for row in rows {
            guard places[row.id] != nil else { continue }
            guard let cell = cells[row.id] else {
                cells[row.id] = RowCell(id: row.id, row: row, revision: next)
                moved = true
                continue
            }
            guard cell.row != row else {
                // An attachment landing or failing changes nothing a row
                // holds: being handed the same row again is how it is told.
                // Stamp the cell and model revision too so native feeds
                // reconfigure and remeasure this row immediately.
                if row.holdsAttachment {
                    cell.attachmentRevision += 1
                    cell.revision = next
                    moved = true
                }
                continue
            }
            cell.row = row
            cell.revision = next
            moved = true
        }
        if moved {
            revision = next
        }
    }

    /// The views a delta says moved. The runtime hands over only what
    /// moved, since an assignment redraws everything that reads it.
    private func show(_ delta: ChatDelta) {
        let before = latestFrame
        if var frame = delta.frame {
            if !frame.refused.isEmpty {
                frame.refused.forEach(takeBack)
                frame.refused = []
            }
            self.latestFrame = frame
            if self.activity != frame.composer.activity { self.activity = frame.composer.activity }
            var stripped = frame
            stripped.composer.activity = nil
            if self.staticFrame != stripped { self.staticFrame = stripped }
            if sentChip != nil, frame.reviewChip != sentChip { sentChip = nil }
        }
        if let moved = delta.ask {
            ask = moved.card
            if let kept = askKept?.ask, kept != ask?.key { askKept = nil }
        }
        if let moved = delta.live, moved.row != live { live = moved.row }
        if let overview = delta.overview { self.overview = overview }
        if let settings = delta.settings { self.settings = settings }
        // The draft kept for the agent, read after the chat opened: put back
        // unless the person has started another meanwhile.
        if let kept = delta.keptDraft, !hasDraft { reopen(kept) }
        if let agents = delta.agents { hold(agents) }
    }

    /// How the agents the rows open stand moved: the rows that draw them
    /// say something new without being handed over, so the list measures
    /// them again.
    private func hold(_ agents: ChatAgents) {
        if agents.live != liveSubagents { liveSubagents = agents.live }
        let opened = Dictionary(
            agents.agents.map { ($0.agent.agent, $0) }, uniquingKeysWith: { first, _ in first })
        let groups = Dictionary(
            agents.groups.map { ($0.first, $0.state) }, uniquingKeysWith: { first, _ in first })
        guard opened != openedAgents || groups != groupStates else { return }
        openedAgents = opened
        groupStates = groups
        let next = revision + 1
        var moved = false
        for cell in cells.values where cell.row?.opens != nil || cell.row?.group != nil {
            cell.revision = next
            moved = true
        }
        if moved { revision = next }
    }

    // MARK: - Changes

    /// What the agent has changed as of its last turn end, as its review
    /// counts it; nil with nothing to count.
    public var changes: ChangeTotals? { frame?.changes }

    private func waitForRows(_ delay: Duration) {
        if delay == .zero {
            loadingHint = true
            return
        }
        Task { [weak self] in
            try? await Task.sleep(for: delay)
            guard let self else { return }
            // A new agent's first message, drawn as sent, is something to
            // read already.
            self.loadingHint = self.ids.isEmpty && self.landingInFeed.isEmpty
        }
    }

    // MARK: - Scrolling

    /// Where the reader is: at the bottom of the list or above it.
    public func reading(atNewest: Bool) {
        setFollowing(atNewest)
    }

    /// Takes the reader to the newest row, and nowhere else they had asked
    /// to go.
    public func jumpToNewest() {
        if seeking != nil { seeking = nil }
        setFollowing(true)
        toNewest += 1
    }

    /// The oldest rows came near the top of the reader's view: ask for the
    /// page before them. One arrival at the top asks for one page at most.
    @discardableResult
    public func reachedTop() -> Task<Void, Never>? {
        askOlder()
    }

    private func askOlder() -> Task<Void, Never>? {
        guard frame?.hasOlder == true, paging != .fetching else { return nil }
        paging = .fetching
        return Task {
            let outcome = await source.pageOlder()
            switch outcome {
            case .arrived?: paging = .idle
            case .originUnreachable?: paging = .unreachable
            case .failed(let reason)?: paging = .failed(reason)
            case nil: paging = .failed("the chat is closed")
            }
        }
    }

    // MARK: - The person's messages

    /// Takes the reader to their message at `order`, reading the chat back
    /// to it first if it is not here; `unreachable` is what to say when the
    /// device that has it cannot be asked.
    public func go(to order: UInt64, unreachable: String) {
        guard marks.contains(where: { $0.order == order }) else { return }
        notice = nil
        if seeking == nil { followedBefore = following }
        seeking = order
        if arrive() { return }
        // A message that came while the reader was in history is held for
        // them below the rows, not above.
        if let newest = ids.last.flatMap({ cell(for: $0).row?.order }), order > newest {
            setFollowing(true)
            return
        }
        setFollowing(false)
        Task {
            let outcome = await source.pageTo(order)
            guard seeking == order else { return }
            if case .arrived(let count)? = outcome, count > 0 {
                arrive()
                return
            }
            stopSeeking()
            switch outcome {
            case .originUnreachable?: notice = unreachable
            case .failed(let reason)?: notice = reason
            case .arrived?, nil: break
            }
        }
    }

    /// Gives up on the message being sought: the reader stays where they
    /// are, following again if that is the newest row.
    private func stopSeeking() {
        guard seeking != nil else { return }
        seeking = nil
        setFollowing(followedBefore)
    }

    /// Goes to the message being sought, once its row is here.
    @discardableResult
    private func arrive() -> Bool {
        guard let order = seeking,
            let row = marks.first(where: { $0.order == order })?.row, places[row] != nil
        else { return false }
        seeking = nil
        heldRow = nil
        setFollowing(false)
        jump = MessageJump(order: order, row: row, number: (jump?.number ?? 0) + 1)
        return true
    }

    /// Reads what the messages around the one at `index` say, a stretch at
    /// a time, as the reader looks over them. Looking `again`, the loaded
    /// ones and those with no answer are read anew: one may have come since.
    public func readCards(around index: Int, again: Bool) {
        if again {
            let loaded = Set(marks.lazy.filter { $0.row != nil }.map(\.order))
            cardsAsked = cardsAsked.filter { messageCards[$0]?.answer.isEmpty == false && !loaded.contains($0) }
        }
        let first = max(0, index - Self.cardsBeside) / Self.cardsRead
        let last = min(marks.count - 1, index + Self.cardsBeside) / Self.cardsRead
        guard first <= last else { return }
        for stretch in first...last {
            let from = stretch * Self.cardsRead
            let asked = marks[from..<min(marks.count, from + Self.cardsRead)]
                .filter { cardsAsked.insert($0.order).inserted }
            // The loaded ones are answered at once, so they do not wait for
            // those another device may have to be asked for.
            for orders in [asked.filter { $0.row != nil }, asked.filter { $0.row == nil }] where !orders.isEmpty {
                Task {
                    let cards = await source.messages(orders.map(\.order))
                    guard !cards.isEmpty else { return }
                    messageCards.merge(cards.map { ($0.order, $0) }) { $1 }
                }
            }
        }
    }

    /// How many messages are read at a time, and how near the end of those
    /// the reader comes before the next are read.
    private static let cardsRead = 32
    private static let cardsBeside = 8

    // MARK: - Writing

    /// Keeps the head ask's interactive reducer draft.
    public func keep(_ draft: AskDraft, onAsk key: String) {
        guard ask?.key == key else { return }
        askKept = (key, draft)
    }

    /// The interactive reducer draft kept on this ask, if any.
    public func askDraft(onAsk key: String) -> AskDraft? {
        askKept?.ask == key ? askKept?.draft : nil
    }

    /// Initializes or restores the shared Rust reducer state for `card`.
    public func askTransition(for card: AskCard, preselectRecommended: Bool = false) -> AskTransition {
        let kept = askDraft(onAsk: card.key)
        let transition = Bridge.askInit(
            spec: card.spec, kept: kept, preselectRecommended: preselectRecommended)
        keep(transition.draft, onAsk: card.key)
        askLastTransition = transition
        return transition
    }

    /// Runs one `AskEvent` through Rust's shared reducer, saves the resulting
    /// draft, and submits automatically when `transition.submit` is present.
    public func reduceAsk(for card: AskCard, event: AskEvent) -> AskTransition {
        let base: AskTransition = if let last = askLastTransition, last.draft.askKey == card.key {
            last
        } else {
            askTransition(for: card)
        }
        let transition = Bridge.askReduce(spec: card.spec, draft: base.draft, event: event)
        keep(transition.draft, onAsk: card.key)
        askLastTransition = transition
        if let intent = transition.submit {
            switch intent {
            case .choice(let choice, let note):
                _ = answer(choice: Int(choice), note: note.isEmpty ? nil : note)
            case .questions(let responses):
                _ = answer(responses: responses)
            case .reply(let text, let soFar):
                _ = replyInstead(text, soFar: soFar)
            case .form(let values):
                _ = submit(form: values)
            }
        }
        return transition
    }

    /// Sending waits for the rows to be current and the agent live; the draft
    /// never does. A chat that is not current sends nothing: the draft stays
    /// in the composer, which says why, until the chat is current again. A new
    /// agent's chat sends from the start, behind its first message.
    public var canSend: Bool {
        guard let frame, !sending, uploading == 0, hasMessage else { return false }
        return frame.composer.mode == .send
    }

    /// Whether the composer takes words: a provider subagent's chat, and
    /// one its program cannot reopen, have nowhere to type, so a selection
    /// in them offers no Reply.
    public var takesReplies: Bool {
        guard let mode = frame?.composer.mode else { return false }
        return mode.nativeStop == nil && mode != .ended
    }

    /// Bumped each time a reply quoting the chat lands in the draft, for the
    /// composer to take the keyboard to it.
    public private(set) var replied = 0

    /// Quotes `words` at the draft's end, the reply to be typed after them.
    public func reply(quoting words: String) {
        guard takesReplies, !words.allSatisfy(\.isWhitespace) else { return }
        draft = Bridge.quoteReply(draft: draft, words: words)
        replied += 1
    }

    /// Names lines of a file at the draft's end, for the person to go on
    /// writing after: what the agent reads as a place in its folder, and
    /// the chat draws as a link once sent. `typing` is false where the
    /// message is about to open on a page of its own, not under this one.
    public func addReference(to page: FilePage, lines: ClosedRange<Int>?, typing: Bool = true) {
        guard takesReplies else { return }
        let reference = fileReference(
            path: page.place, first: lines.map { UInt32($0.lowerBound) }, last: lines.map { UInt32($0.upperBound) })
        if let last = draft.last, !last.isWhitespace { draft += " " }
        draft += reference + " "
        if typing { replied += 1 }
    }

    public var canResume: Bool {
        guard let frame, !sending, uploading == 0 else { return false }
        return frame.composer.mode == .resume
    }

    public var hasDraft: Bool {
        !draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty || !attachments.isEmpty
    }

    /// Something to send: the draft, or the review's drafts under the chip,
    /// which go with or without words.
    public var hasMessage: Bool { hasDraft || reviewChip != nil }

    /// The composer's chip while the agent's review holds drafts: "Review ·
    /// 3 comments". From the agent's row, so it shows on every client of
    /// the agent, and the next send carries the drafts. Its ✕ discards them,
    /// once the person confirms; there is no sending without them.
    public var reviewChip: ReviewChip? {
        guard let chip = frame?.reviewChip, chip != sentChip else { return nil }
        return chip
    }

    /// The draft as it is sent: each attachment at its place among the
    /// words, and those with none after them.
    public var composed: Draft {
        Draft(words: draft, attachments: attachments, places: attachmentPlaces)
    }

    /// The draft as a field that draws the attachments among the words has
    /// it, each one staying where the person put it, at the end too.
    public func compose(_ written: Draft) {
        guard written != composed else { return }
        var places: [Int?] = []
        var count = 0
        for part in written.parts {
            switch part {
            case .text(let words): count += words.count
            case .attachment: places.append(count)
            }
        }
        regathering = true
        draft = written.words
        attachments = written.attachments ?? []
        attachmentPlaces = places
        regathering = false
        keepDraft()
    }

    /// Something a command the client runs asked the screen to open; the
    /// screen opens it and clears this.
    public var asks: ChatAsk?

    /// Each action that waits on the agent's host returns the task that
    /// waits, so a test can wait for its outcome rather than guess how long
    /// the host takes. A screen drops it: the task belongs to no view, so
    /// leaving the chat does not cancel a send on its way.
    @discardableResult
    public func send() -> Task<Void, Never>? {
        guard canSend else { return nil }
        dictation.stop()
        if draft.trimmingCharacters(in: .whitespaces).hasPrefix("/") {
            return runCommand(composed)
        }
        return sendAsTyped()
    }

    /// A draft that starts with "/" goes to the client library first: its
    /// own commands run here and never reach the agent, and one the agent
    /// does not run is refused with the draft kept.
    private func runCommand(_ typed: Draft) -> Task<Void, Never> {
        sending = true
        notice = nil
        return Task {
            let outcome = await source.command(typed)
            sending = false
            switch outcome {
            case .send?:
                if composed == typed { await sendAsTyped().value }
                return
            case .pick?:
                if composed == typed { clearDraft() }
                asks = .settings
            case .askName?:
                if composed == typed { clearDraft() }
                asks = .rename
            case .acted(let acted)?:
                switch acted {
                case .done: if composed == typed { clearDraft() }
                case .rejected(let reason): notice = Self.notSent(reason)
                case .failed(let reason): notice = reason
                case .notConfirmed: notice = Self.notConfirmed
                }
            case .refused(let command, let offered, let hint)?:
                notice = Self.refused(command: command, offered: offered, hint: hint, agent: frame?.provider.name)
            case .unknown(let command, let value, let offered)?:
                notice = Self.unknown(command, value: value, offered: offered)
            case nil:
                notice = Self.closed
            }
        }
    }

    /// "Codex does not run /status here. It runs /compact, /clear." or, for a
    /// skill, "Codex takes a skill as a mention: type $lint."
    static func refused(command: String, offered: [String], hint: String? = nil, agent named: String?) -> String {
        let name = command.hasPrefix("/") ? command : "/" + command
        let agent = named.flatMap { $0.isEmpty ? nil : $0 } ?? String(localized: "This agent")
        if let hint { return String(localized: "\(agent) takes a skill as a mention: type \(hint).") }
        let runs = offered.map { $0.hasPrefix("/") || $0.hasPrefix("$") ? $0 : "/" + $0 }
        guard !runs.isEmpty else { return String(localized: "\(agent) does not run \(name) here.") }
        return String(localized: "\(agent) does not run \(name) here. It runs \(runs.joined(separator: ", ")).")
    }

    /// "No model named fast. It offers sonnet, opus."
    static func unknown(_ command: ClientCommand, value: String, offered: [String]) -> String {
        let list = offered.joined(separator: ", ")
        switch command {
        case .effort:
            return offered.isEmpty
                ? String(localized: "No effort level named \(value).")
                : String(localized: "No effort level named \(value). It offers \(list).")
        default:
            return offered.isEmpty
                ? String(localized: "No model named \(value).")
                : String(localized: "No model named \(value). It offers \(list).")
        }
    }

    private func sendAsTyped() -> Task<Void, Never> {
        let sent = composed
        let chip = reviewChip
        clearDraft()
        sending = true
        notice = nil
        jumpToNewest()
        if chip != nil { sentChip = chip }
        return Task {
            let outcome = chip == nil ? await source.send(sent) : await source.sendWithReview(sent)
            sending = false
            switch outcome {
            case .failure(let failure):
                restore(sent)
                notice = failure.description
                if chip != nil { sentChip = nil }
            case .success(let outcome):
                // Refused, or not known to have landed: the drafts are still
                // the review's on the agent's computer, which marks them sent
                // only once the agent takes the message, so the chip shows
                // them again rather than hiding what may never have gone.
                switch outcome.state {
                case .rejected, .uncertain: if chip != nil { sentChip = nil }
                case .sent, .queued, .settled: break
                }
                // Refused at once, as an attachment the agent does not take
                // is: the draft comes back with why, as a prompt refused
                // later does, and only once whichever says so first.
                if case .rejected(let reason) = outcome.state,
                   takenBack.insert(outcome.inputId).inserted
                {
                    restore(sent)
                    notice = Self.notSent(reason)
                    source.discard(outcome.inputId)
                }
            }
        }
    }

    /// The exited composer's one tap: the draft starts the agent again as its
    /// first prompt.
    @discardableResult
    public func resume() -> Task<Void, Never>? {
        guard canResume else { return nil }
        dictation.stop()
        let sent = composed
        sending = true
        notice = nil
        return Task {
            let outcome = await source.resume(with: sent)
            sending = false
            switch outcome {
            case .done?:
                if composed == sent { clearDraft() }
                jumpToNewest()
            case .rejected(let reason)?: notice = Self.notSent(reason)
            case .failed(let reason)?: notice = reason
            case .notConfirmed?: notice = Self.notConfirmed
            case nil: notice = Self.closed
            }
        }
    }

    // MARK: - Slash commands and pastes

    /// How many commands the slash rows offer at once.
    public static let slashRows = 5

    /// The agent's commands that match the word being typed, as the shared
    /// view finds them: a "/" command when the draft is one "/word", a
    /// Codex "$" skill when the draft ends in a "$word" mention. Each comes
    /// with the draft a pick leaves. A draft with neither sigil asks for
    /// nothing, so typing words costs no call.
    public var slashMatches: [CommandMatch] {
        guard let commands = settings?.commands, !commands.isEmpty,
              draft.contains(where: { $0 == "/" || $0 == "$" }) else { return [] }
        return Array(Bridge.commandMatches(commands: commands, draft: draft).prefix(Self.slashRows))
    }

    /// Puts a picked command in the draft as the agent reads one.
    public func pick(_ match: CommandMatch) {
        draft = match.picked
    }

    /// The whole of what dictation has heard so far.
    public func heard(_ text: String) {
        dictation.receive(text, draft: &draft)
    }

    public func clearDraft() {
        let held = !draft.isEmpty || !attachments.isEmpty
        regathering = true
        (draft, attachmentPlaces, attachments) = ("", [], [])
        regathering = false
        if held { keepDraft() }
    }

    /// Puts back a draft kept from an earlier session, ahead of anything
    /// typed since.
    public func reopen(_ kept: Draft) {
        restore(kept)
    }

    /// An attachment still being stored is left out of what is kept: its
    /// bytes are nowhere yet, so a chat opened again would hold a name for
    /// nothing. Once stored, the draft is kept again with it.
    private func keepDraft() {
        guard let keeping else { return }
        var kept = composed
        if !storing.isEmpty {
            kept.parts.removeAll { part in
                guard case .attachment(let attachment) = part, let blob = attachment.blob else { return false }
                return storing[blob.hash] != nil
            }
        }
        keeping(kept)
    }

    /// Puts a draft's words and attachments back ahead of what the composer
    /// holds, each paste where it was among its words.
    private func restore(_ sent: Draft) {
        let words = sent.words
        let joined =
            if draft.isEmpty { words } else if words.isEmpty { draft } else { words + "\n" + draft }
        // What the composer holds moves down past the words put back ahead
        // of it, and past the line break that parts them from its own words.
        // With words or a placed paste in the composer, the photos and files
        // put back stay with their own words rather than falling to the end
        // of everything.
        let ahead = words.isEmpty ? 0 : draft.isEmpty ? words.count : words.count + 1
        let anchored = !draft.isEmpty || attachmentPlaces.contains { $0 != nil }
        let returned: [Int?] = sent.places.map { place in anchored ? Optional(place ?? words.count) : place }
        regathering = true
        draft = joined
        attachmentPlaces = returned + attachmentPlaces.map { $0.map { $0 + ahead } }
        attachments = (sent.attachments ?? []) + attachments
        regathering = false
        keepDraft()
    }

    /// Moves each placed attachment with the words around it as the draft
    /// goes from `old` to `new`, words changed from outside the field
    /// (dictated, quoted, picked from the commands): one before the change
    /// stays, one after it moves by what the change added or took away, and
    /// one inside words that were replaced goes to the end of what replaced
    /// them. The change is read from the two texts.
    private func movePlaces(from old: String, to new: String) {
        guard attachmentPlaces.contains(where: { $0 != nil }) else { return }
        let (a, b) = (Array(old), Array(new))
        let edit = DraftEdit(from: a, to: b)
        attachmentPlaces = attachmentPlaces.map { place in
            guard let place else { return nil }
            if place <= edit.start { return place }
            if place >= edit.removedEnd { return min(max(place + b.count - a.count, 0), b.count) }
            return edit.insertedEnd
        }
    }

    /// Whether the shared layer refuses an attachment before anything of it
    /// is read: too large, or a kind the agent takes none of. Its words go
    /// in the notice.
    public func refuses(name: String, mime: String, size: Int) -> Bool {
        guard let refusal = source.attachmentRefusal(name: name, mime: mime, size: size) else { return false }
        notice = refusal
        return true
    }

    /// Takes a photo or file for the field to place among the words at once,
    /// and stores it behind: what names it is its bytes' hash, which needs no
    /// answer from the agent's host. Nil when it is refused: the shared
    /// layer refuses one too large, or of a kind the agent takes none of,
    /// before anything of it is read, in the notice. One that cannot be
    /// stored leaves the draft with its name and the reason in the notice.
    public func store(_ data: Data, name: String, mime: String, image: Bool) -> DraftAttachment? {
        if refuses(name: name, mime: mime, size: data.count) { return nil }
        let blob = BlobRef(naming: data, name: name, mime: mime)
        uploading += 1
        storing[blob.hash] = data
        let earlier = lastStore
        lastStore = Task {
            let stored = await source.putBlob(data, name: name, mime: mime)
            uploading -= 1
            storing[blob.hash] = nil
            if case .failure(let failure) = stored {
                var left = composed
                left.parts.removeAll { part in
                    if case .attachment(let attachment) = part { attachment.blob?.hash == blob.hash } else { false }
                }
                compose(left)
                notice = Self.notAttached(name, failure)
            } else {
                keepDraft()
            }
            await earlier?.value
        }
        return image ? .image(blob) : .file(blob)
    }

    /// Returns once everything `store` took has been stored or has left the
    /// draft.
    public func stored() async {
        await lastStore?.value
    }

    // MARK: - The workspace's terminals

    /// The workspace's terminals, while the list is followed; nil until it
    /// arrives.
    public private(set) var terminals: TerminalListView?
    /// The terminal open on the chat, its screen moved by the chat's
    /// deltas; nil with none open.
    public private(set) var terminal: TerminalScreen?
    /// Why opening a terminal came to nothing; cleared by the next open.
    public private(set) var terminalProblem: String?
    /// What was typed last at the terminal was dropped, its device being out
    /// of reach.
    public private(set) var terminalUnsent = false
    /// The screen each terminal opened on the chat was left with, by its
    /// id: what it draws, opened again, until it answers.
    private var screens: [String: TerminalScreen] = [:]
    /// Between an open asked for and the terminal left, which terminal's
    /// deltas draw; one of another still on its way draws nothing.
    @ObservationIgnored private var terminalWanted: Wanted?
    private enum Wanted: Equatable {
        case one(String)
        /// One the host makes, so none seen before.
        case new
        case any
    }
    /// How many opens were asked for: the newest is the one to leave.
    @ObservationIgnored private var terminalOpenings = 0
    /// The list was asked for, perhaps before the chat had opened.
    @ObservationIgnored private var followingTerminals = false

    /// Follows the workspace's terminals for as long as a list of them is
    /// on screen.
    public func followTerminals() {
        followingTerminals = true
        source.followTerminals()
    }

    public func unfollowTerminals() {
        followingTerminals = false
        source.unfollowTerminals()
        terminals = nil
    }

    public func terminalScreen(_ id: String) -> TerminalScreen? { screens[id] }

    /// Opens terminal `id` on the chat, or with none the one used last, or
    /// a new one, drawn `cols` by `rows`. The screen follows in deltas.
    @discardableResult
    public func openTerminal(
        _ id: String?, new: Bool, cols: Int, rows: Int, dark: Bool, opened: @escaping @MainActor (String) -> Void
    ) -> Int {
        terminalWanted = new ? .new : id.map(Wanted.one) ?? .any
        terminalOpenings += 1
        source.expectTerminal()
        let opening = terminalOpenings
        terminalProblem = nil
        terminalUnsent = false
        terminal?.leave()
        terminal = new ? nil : id.flatMap { screens[$0] }
        terminal?.reopen()
        let ask = TerminalAsk(id: id, new: new, cols: cols, rows: rows, dark: dark, opened: opened)
        if stillOpening { terminalAsked = ask } else { open(terminal: ask) }
        return opening
    }

    /// A terminal as a page asked to open it.
    private struct TerminalAsk {
        var id: String?
        var new: Bool
        var cols: Int
        var rows: Int
        var dark: Bool
        var opened: @MainActor (String) -> Void
    }

    /// The terminal asked for while the chat was still opening.
    @ObservationIgnored private var terminalAsked: TerminalAsk?

    private func open(terminal ask: TerminalAsk) {
        terminalAsked = nil
        let opening = terminalOpenings
        Task {
            let outcome = await source.openTerminal(
                ask.id, new: ask.new, cols: ask.cols, rows: ask.rows, dark: ask.dark)
            if case .opened(let id)? = outcome { ask.opened(id) }
            guard opening == terminalOpenings, terminalWanted != nil else { return }
            switch outcome {
            case .opened(let id)?: terminalWanted = .one(id)
            case .failed(let reason)?:
                terminalProblem = reason
                // The one open before comes back.
                terminalWanted = .any
            default: terminalProblem = String(localized: "The terminal could not be opened.")
            }
        }
    }

    public func leaveTerminal(_ opening: Int) {
        guard terminalWanted != nil, opening == terminalOpenings else { return }
        letGoOfTerminal(onPurpose: false)
    }

    /// The person closed terminal `id`, on screen or behind another tab,
    /// which ends one left idle at its prompt.
    public func closeTerminal(_ id: String) {
        if terminalWanted == .one(id) {
            letGoOfTerminal(onPurpose: true)
        } else {
            source.closeLeftTerminal(id)
        }
        screens[id] = nil
    }

    private func letGoOfTerminal(onPurpose: Bool) {
        terminalWanted = nil
        terminalAsked = nil
        source.closeTerminal(onPurpose: onPurpose)
        terminal?.leave()
        terminal = nil
        terminalProblem = nil
        terminalUnsent = false
    }

    private func terminalMoved(_ moved: TerminalDelta) {
        let id = moved.header.id
        switch terminalWanted {
        case .one(let wanted) where wanted == id: break
        case .new where screens[id] == nil, .any: terminalWanted = .one(id)
        default: return
        }
        if terminal?.header?.id != id {
            terminal = screens[id] ?? TerminalScreen { [weak self] first, count in
                // Only the open one's history can be read.
                guard let self, self.terminal?.header?.id == id else { return [] }
                return self.source.terminalHistory(first: first, count: count)
            }
        }
        terminal?.apply(moved)
        if screens[id] !== terminal { screens[id] = terminal }
    }

    /// Captures what `of` names at the terminal's host and puts it in the
    /// composer as an attachment; the person sends it. The notice says why
    /// when it could not be captured.
    public func sendToChat(_ of: TerminalCaptureOf) {
        Task {
            switch await source.captureTerminal(of) {
            case .captured(let attachment)?: add(attachment)
            case .failed(let reason)?: notice = reason
            default: notice = String(localized: "That could not be added to the message.")
            }
        }
    }

    /// Puts an attachment made elsewhere at the end of the draft.
    public func add(_ attachment: DraftAttachment) {
        var written = composed
        if case .text(let words)? = written.parts.last, let last = words.last, !last.isWhitespace {
            written.parts.append(.text(" "))
        }
        written.parts.append(.attachment(attachment))
        compose(written)
        keepDraft()
    }

    public func endTerminal(_ id: String) { Task { await source.endTerminal(id) } }
    public func renameTerminal(_ id: String, to name: String) { Task { await source.renameTerminal(id, to: name) } }
    public func pressTerminal(_ press: TerminalKeyPress) { source.pressTerminal(press) }
    public func terminalRowKey(_ key: TerminalRowKey) { source.terminalRowKey(key) }
    public func terminalControl(double: Bool) { source.terminalControl(double: double) }
    public func pasteTerminal(_ text: String) { source.pasteTerminal(text) }
    public func tapTerminal(line: UInt32, column: UInt32) -> Bool { source.tapTerminal(line: line, column: column) }
    public func wheelTerminal(up: Bool, line: UInt32, column: UInt32) {
        source.wheelTerminal(up: up, line: line, column: column)
    }
    public func focusTerminal(_ focused: Bool) { source.focusTerminal(focused) }
    public func resizeTerminal(cols: Int, rows: Int) {
        terminalAsked?.cols = cols
        terminalAsked?.rows = rows
        source.resizeTerminal(cols: cols, rows: rows)
    }
    public func raiseTerminal() { source.raiseTerminal() }
    public func terminalAppearance(dark: Bool) { source.terminalAppearance(dark: dark) }
    public func copyTerminal(_ of: TerminalCopyOf) async -> String? {
        switch await source.copyTerminal(of) {
        case .copied(let text)?: return text
        case .failed(let reason)?: notice = reason
        default: notice = String(localized: "The text could not be read.")
        }
        return nil
    }
    public func terminalCursorRoom() -> TerminalCursorRoom? { source.terminalCursorRoom() }
    public func terminalWord(at point: TerminalPoint) -> TerminalSelection? { source.terminalWord(at: point) }

    // MARK: - The agent's review

    /// Opens the agent's review page for a look, on the page already open
    /// on the chat when there is one. The page moves with the chat's deltas
    /// until `closeReviewPage`.
    @discardableResult
    public func openReviewPage() -> ReviewSession {
        let page = reviewPage.flatMap { $0.closed ? nil : $0 } ?? ReviewSession(source: source)
        reviewPage = page
        if !stillOpening { page.open() }
        return page
    }

    /// The review page left the screen: the chat stops following the
    /// review for it. The review, its drafts and the chip stay.
    public func closeReviewPage() {
        reviewPage?.close()
        reviewPage = nil
    }

    /// The round of a review sent into the chat, opened from its chip; the
    /// screen raises it and clears this.
    public var roundOpened: SentRound?

    public func open(round: SentRound) {
        roundOpened = round
    }

    /// The page of a sent review's round, read from the agent's host apart
    /// from the page open on the chat; nil once the host holds none of it.
    public func reviewRound(_ sent: SentReviewRef) async -> ReviewPage? {
        await source.reviewRound(sent)
    }

    /// The chip's ✕, once the person confirmed it: deletes the review's
    /// drafts at the agent's host, with or without its page open. The chip
    /// goes when the agent's row says they did.
    @discardableResult
    public func discardReviewDrafts() -> Task<Void, Never> {
        notice = nil
        let source = self.source
        return Task {
            let outcome = await source.editReview([.discardDrafts])
            notice = ChatWords.reviewNotice(outcome)
        }
    }

    /// Takes a queued prompt back; its words and attachments return to the
    /// draft. What it held is read before it leaves the queue. A review it
    /// carried does not come back with it: withdrawn, it closed no round,
    /// so its comments are drafts still, the chip shows them again, and the
    /// next send reads them as they are then.
    @discardableResult
    public func withdraw(_ queued: QueuedRow) -> Task<Void, Never>? {
        let taken = source.draft(of: queued.inputId)
        let carriedReview = queued.text.contains { segment in
            if case .attachment(.sentReview) = segment { return true }
            return false
        }
        return act({ await $0.withdraw(queued.inputId) }) { [weak self] in
            if let taken { self?.restore(taken) }
            if carriedReview { self?.sentChip = nil }
        }
    }

    /// Steers a queued prompt into the running turn.
    @discardableResult
    public func sendNow(_ queued: QueuedRow) -> Task<Void, Never>? {
        return act({ await $0.sendNow(queued.inputId) })
    }

    /// Sends an input that was not confirmed again, under a new id.
    @discardableResult
    public func resend(_ input: [UInt8]) -> Task<Void, Never> {
        notice = nil
        return Task {
            _ = await source.resend(input)
        }
    }

    public func discard(_ input: [UInt8]) {
        source.discard(input)
    }

    /// A prompt the agent refused, back into the draft with the reason
    /// said: its words and attachments to change and send again.
    private func takeBack(_ refused: RefusedPrompt) {
        guard takenBack.insert(refused.inputId).inserted else { return }
        if let sent = source.draft(of: refused.inputId) { restore(sent) }
        // A refused prompt marked nothing sent: the chip is back.
        sentChip = nil
        notice = Self.notSent(refused.reason)
        source.discard(refused.inputId)
    }

    /// Why an input was not sent, as a notice.
    static func notSent(_ refused: Refusal) -> String {
        String(localized: "Not sent: \(refusal(refused))")
    }

    /// Why the agent or its host refused an input: the refusal's own words
    /// when it has them.
    public static func refusal(_ refused: Refusal) -> String {
        if let detail = refused.detail { return detail }
        return switch refused.reason {
        case .exited: String(localized: "it had exited")
        case .exiting: String(localized: "it was exiting")
        case .agentClosed: String(localized: "it is settled")
        case .draining: String(localized: "its device is shutting down")
        case .hostUnreachable: String(localized: "its device is away")
        case .unsupported: String(localized: "this agent can’t take it")
        case .closedAsk: String(localized: "the ask had already closed")
        case .notQueued: String(localized: "it was no longer queued")
        case .tooLong: String(localized: "it is longer than the agent takes")
        case .unspecified: String(localized: "it was refused")
        }
    }

    /// This client's prompts on their way that are drawn at the feed's
    /// end, as they will stand once the agent has them.
    public var landingInFeed: [SentPrompt] {
        (frame?.underway ?? []).filter { $0.lands == .feed }
    }

    /// Those waiting in the queue, behind the agent's own queue.
    public var landingInQueue: [SentPrompt] {
        (frame?.underway ?? []).filter { $0.lands == .queue }
    }

    /// Stop: the interrupt. The turn ends, an open ask is dismissed, and the
    /// agent stays.
    @discardableResult
    public func interrupt() -> Task<Void, Never>? {
        return act({ await $0.interrupt() })
    }

    /// Stops one background job; the agent keeps running. The job reads
    /// stopping once the agent says so.
    @discardableResult
    public func stopJob(_ key: String) -> Task<Void, Never>? {
        return act({ await $0.stopJob(key) })
    }

    /// Sends a pick from the settings card. Nothing changes here until the
    /// agent reports the new value, which moves the current mark and the
    /// strip together.
    @discardableResult
    public func change(_ setting: SettingChange) -> Task<Void, Never>? {
        return act({ await $0.change(setting) })
    }

    // MARK: - Answering

    @discardableResult
    public func answer(choice: Int, note: String? = nil) -> Task<Void, Never>? {
        guard let ask else { return nil }
        return act({ await $0.answer(ask.key, choice: choice, note: note) })
    }

    /// Answers the head question card: one response per question.
    @discardableResult
    public func answer(responses: [QuestionResponse]) -> Task<Void, Never>? {
        guard let ask else { return nil }
        return act({ await $0.answer(ask.key, responses: responses) })
    }

    /// Replies to the head question card in the person's own words.
    @discardableResult
    public func replyInstead(_ text: String, soFar: [QuestionResponse]) -> Task<Void, Never>? {
        guard let ask else { return nil }
        return act({ await $0.replyInstead(ask.key, text: text, soFar: soFar) })
    }

    /// Submits the head form with one value per field, which the shared
    /// view checks and encodes.
    @discardableResult
    public func submit(form values: [FormValue]) -> Task<Void, Never>? {
        guard let ask else { return nil }
        return act({ await $0.answerForm(ask.key, values: values) })
    }

    /// Sends the head ask's answer again after the connection dropped.
    public func resendAnswer() {
        guard let input = frame?.askInput else { return }
        resend(input)
    }

    public func discardAnswer() {
        guard let input = frame?.askInput else { return }
        discard(input)
    }

    private func act(
        _ body: @escaping @Sendable (ChatSource) async -> ActOutcome?,
        done: (@MainActor () -> Void)? = nil
    ) -> Task<Void, Never> {
        notice = nil
        let source = self.source
        return Task {
            let outcome = await body(source)
            switch outcome {
            case .done?: done?()
            case .rejected(let reason)?: notice = Self.notSent(reason)
            case .failed(let reason)?: notice = reason
            case .notConfirmed?:
                // An answer the card itself now says was not confirmed, with
                // Resend and Discard, is not said a second time above it.
                if case .notConfirmed? = ask?.state {} else { notice = Self.notConfirmed }
            case nil: notice = Self.closed
            }
        }
    }

    private static func notAttached(_ name: String, _ failure: RuntimeFailure) -> String {
        String(localized: "\(name) is not attached: \(failure.description)")
    }

    static let notConfirmed = String(
        localized: "The connection dropped before the agent answered.")
    static let closed = String(localized: "This chat is closed.")
}

/// One edit of the draft: the characters from `start` to `removedEnd` of
/// the old text became those from `start` to `insertedEnd` of the new.
struct DraftEdit: Equatable {
    let start: Int
    let removedEnd: Int
    let insertedEnd: Int

    init(start: Int, removedEnd: Int, insertedEnd: Int) {
        (self.start, self.removedEnd, self.insertedEnd) = (start, removedEnd, insertedEnd)
    }

    /// The edit read from the texts alone: the characters between what the
    /// two share at the start and at the end.
    init(from old: [Character], to new: [Character]) {
        var head = 0
        while head < old.count, head < new.count, old[head] == new[head] { head += 1 }
        var tail = 0
        while tail < old.count - head, tail < new.count - head,
              old[old.count - 1 - tail] == new[new.count - 1 - tail] { tail += 1 }
        self.init(start: head, removedEnd: old.count - tail, insertedEnd: new.count - tail)
    }
}

/// The source of a chat still opening: it holds nothing, and every act
/// answers that the chat is not open, as a closed chat's do.
private final class Unopened: ChatSource, @unchecked Sendable {
    private var notOpen: RuntimeFailure { RuntimeFailure(String(localized: "This chat is still opening.")) }

    func opening() -> ChatDelta {
        ChatDelta(
            chat: 0, keys: nil, rows: [], frame: nil, ask: nil, overview: nil, settings: nil,
            agents: nil, review: nil, keptDraft: nil)
    }
    func follow(_ following: Bool) {}
    func rows(for keys: [String]) -> [Row] { [] }
    func send(_ draft: Draft) async -> Result<SendOutcome, RuntimeFailure> { .failure(notOpen) }
    func answer(_ ask: String, choice: Int, note: String?) async -> ActOutcome? { nil }
    func answer(_ ask: String, responses: [QuestionResponse]) async -> ActOutcome? { nil }
    func replyInstead(_ ask: String, text: String, soFar: [QuestionResponse]) async -> ActOutcome? { nil }
    func toggleRun(_ member: String) {}
    func toggleGroup(_ member: String) {}
    func toggleTurn(_ turn: UInt64) {}
    func answerForm(_ ask: String, values: [FormValue]) async -> ActOutcome? { nil }
    func withdraw(_ input: [UInt8]) async -> ActOutcome? { nil }
    func draft(of input: [UInt8]) -> Draft? { nil }
    func sendNow(_ input: [UInt8]) async -> ActOutcome? { nil }
    func resend(_ input: [UInt8]) async -> SendOutcome? { nil }
    func discard(_ input: [UInt8]) {}
    func interrupt() async -> ActOutcome? { nil }
    func stopJob(_ key: String) async -> ActOutcome? { nil }
    func change(_ setting: SettingChange) async -> ActOutcome? { nil }
    func resume(with draft: Draft) async -> ActOutcome? { nil }
    func pageOlder() async -> PageOutcome? { nil }
    func attachmentRefusal(name: String, mime: String, size: Int) -> String? { nil }
    func putBlob(_ data: Data, name: String, mime: String) async -> Result<BlobRef, RuntimeFailure> {
        .failure(notOpen)
    }
    func blob(_ hash: [UInt8]) -> Data? { nil }
}

extension BlobRef {
    /// The reference the agent's host gives these bytes when it stores them:
    /// it names a file by what is in it.
    public init(naming data: Data, name: String, mime: String) {
        self.init(hash: Array(SHA256.hash(data: data)), name: name, mime: mime, size: UInt64(data.count))
    }
}
