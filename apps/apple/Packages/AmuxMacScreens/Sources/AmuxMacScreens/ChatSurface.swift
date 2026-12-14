import AmuxFeed
import AmuxValues
import AmuxWords
import Foundation

/// An open chat as the Mac's screens read and drive it.
///
/// The app hands in the shared chat model behind this; the storybook hands
/// in a still one. Reads go straight through to the model, so a view that
/// reads one row redraws when that row moves and no other.
@MainActor
public protocol ChatSurface: DraftSurface {
    // MARK: The rows

    /// The id of every row the chat's feed draws, oldest first.
    var ids: [String] { get }
    func row(_ id: String) -> Row?
    /// The row below this one.
    func row(below id: String) -> Row?
    /// Moves whenever a row may draw differently. A row read since the
    /// feed last looked has a later revision of its own, and is measured
    /// again; one never drawn has none.
    var revision: Int { get }
    func revision(of id: String) -> Int
    func attachmentRevision(of id: String) -> Int
    func isExpanded(_ id: String) -> Bool
    func toggle(_ id: String)
    func toggleRun(_ run: Run)
    /// Opens or closes the group of calls that opened agents ("4 subagents")
    /// a row heads; opening one of those agents is the call's own row.
    func toggleGroup(_ group: SubagentGroup)
    /// The agent a call row opens, as the fleet has it; nil when the row
    /// opens none or the fleet does not hold it yet.
    func opened(by row: Row) -> OpenedAgent?
    /// What a group's agents come to, by the fleet.
    func state(of group: SubagentGroup) -> GroupState?
    /// How the agents the rows open that are still at work or waiting on
    /// the person stand, by the fleet: what the activity line says while
    /// one of them waits on the person.
    var liveSubagents: GroupState { get }
    /// The row carrying the live mark while the agent works; nil gives the
    /// activity a line of its own under the rows.
    var live: LiveRow? { get }
    /// Opens or closes a finished turn's work under its line.
    /// Opens or closes a finished turn, or the running turn's earlier work,
    /// its fold being the row `id`, which the feed then holds where it
    /// stands until the reader moves the list.
    func toggleTurn(_ turn: UInt64, at id: String)
    /// The turn line the reader last opened or closed, held where it is on
    /// screen while its work goes in and out.
    var heldRow: String? { get }
    /// The reader moved the list themselves.
    func readerMoved()
    /// Shows an attachment in the system's preview, once its bytes are here.
    func open(attachment: BlobRef)
    /// The attachment showing in the preview, as a file.
    var previewed: URL? { get set }

    // MARK: Around the rows

    var frame: ChatFrame? { get }
    /// What the agent is doing now, tracked separately from `frame` so
    /// streaming activity changes do not invalidate static frame observers.
    var activity: Activity? { get }
    /// The ask at the head of the queue, while one is open.
    var ask: AskCard? { get }
    /// How many jobs the agent runs in the background: the agent's, said
    /// beside what it does now and never on a turn.
    var backgroundJobs: Int { get }
    /// Whether the chat holds no rows yet.
    var empty: Bool { get }
    /// The chat is still empty a moment after opening.
    var loadingHint: Bool { get }
    /// Said above the oldest row while older history is coming or cannot.
    var olderNotice: String? { get }
    /// What went wrong with the last thing the person did.
    var notice: String? { get }
    /// The reader is at the newest row, so new rows are followed.
    var following: Bool { get }
    /// Rows arrived below a reader in history and are held for them.
    var newActivity: Bool { get }
    /// Bumped whenever the list should go to its newest row.
    var toNewest: Int { get }
    func reading(atNewest: Bool)
    func jumpToNewest()
    /// The reader reached the oldest row held.
    func reachedTop()
    /// This client's prompts on their way at the feed's end.
    var landing: [SentPrompt] { get }

    // MARK: The person's messages

    /// Where their messages are in the whole chat, oldest first, the ones
    /// not loaded among them.
    var marks: [MessageMark] { get }
    /// The message being gone to, while the chat is read back to it.
    var seeking: UInt64? { get }
    /// The message the feed should go to now.
    var jump: MessageJump? { get }
    func go(to order: UInt64)
    /// What a message says, once it has been read.
    func messageCard(_ order: UInt64) -> MessageCard?
    /// Reads what the messages around the one at `index` say; `again` as
    /// the person comes to look, when an answer may have come since.
    func readCards(around index: Int, again: Bool)

    // MARK: The composer

    /// What the agent offers to change, the current values marked.
    var settings: SettingsView? { get }
    func change(_ setting: SettingChange)
    var canSend: Bool { get }
    /// Something to send: words, an attachment, or the review's drafts
    /// under the chip, which go with or without words.
    var hasMessage: Bool { get }
    var canResume: Bool { get }
    var sending: Bool { get }
    var slashMatches: [CommandMatch] { get }
    func pick(_ match: CommandMatch)
    func send()
    /// Whether the composer takes words, for a selection's Reply.
    var takesReplies: Bool { get }
    /// Bumped each time a reply quoting the chat lands in the draft.
    var replied: Int { get }
    /// Quotes `words` at the draft's end, the reply to be typed after them.
    func reply(quoting words: String)
    func resume()
    /// Stops the turn under way.
    func interrupt()
    /// Stops one job by the key its `JobStop` gives: a provider subagent's
    /// own, from its composer.
    func stopJob(_ key: String)
    func withdraw(_ queued: QueuedRow)
    func sendNow(_ queued: QueuedRow)

    // MARK: Asks

    func answer(choice: Int, note: String?)
    func answer(responses: [QuestionResponse])
    func replyInstead(_ text: String, soFar: [QuestionResponse])
    func submit(form values: [FormValue])
    /// Initializes or restores the shared Rust reducer state for `card`.
    func askTransition(for card: AskCard) -> AskTransition
    /// Applies one `AskEvent` through the shared Rust reducer and submits
    /// automatically when the transition produces an `AskSubmit`.
    func reduceAsk(for card: AskCard, event: AskEvent) -> AskTransition

    // MARK: Changes

    /// The header's change totals, counted as the review counts them.
    var changes: ChangeTotals? { get }

    // MARK: The agent's review

    /// The agent's review page, read and written at the agent's host, from
    /// its tab opening until it is closed.
    var reviewPage: (any ReviewPageSurface)? { get }
    /// The review page comes on screen: opened, or for one open already,
    /// looked at again, which brings it up to date unless a comment is
    /// being written on it.
    func openReviewPage()
    /// The page's tab closed. The review and its drafts stay.
    func closeReviewPage()
    /// The composer's chip while the agent's review holds drafts, which
    /// the next send carries.
    var reviewChip: ReviewChip? { get }
    /// The chip's ✕, once the person confirmed it: the drafts are deleted.
    func discardReviewDrafts()
    /// The round a review sent into the chat closed, read from the agent's
    /// host apart from the page open on the chat; nil once the host holds
    /// none of it, when the text the agent read stands in.
    func reviewRound(_ sent: SentReviewRef) async -> ReviewPage?
}

/// A reply quoting the chat's own words: the Mac's chat quotes through the
/// shared runtime, as the terminal and the phones do; a chat drawn from
/// still values takes none.
public extension ChatSurface {
    var takesReplies: Bool { false }
    var replied: Int { 0 }
    func reply(quoting words: String) {}
}

public extension ChatSurface {
    var activity: Activity? { frame?.composer.activity }
    func attachmentRevision(of id: String) -> Int { 0 }
}

/// One file's slice of a review page, carrying a per-file revision so the
/// Mac scroll view updates only the file sections that actually changed.
public struct ReviewSectionSnapshot: Sendable {
    public let path: String
    public let rowOffset: Int
    public let rows: [ReviewRow]
    public let revision: UInt64

    public init(path: String, rowOffset: Int, rows: [ReviewRow], revision: UInt64) {
        self.path = path
        self.rowOffset = rowOffset
        self.rows = rows
        self.revision = revision
    }
}

/// The agent's review page as the runtime composed it, and what the person
/// does on it. Rows, banners and the header are drawn as handed; a
/// selection is held by the rows' indices in `page`, and the runtime says
/// which lines it is.
@MainActor
public protocol ReviewPageSurface: AnyObject {
    var page: ReviewPage { get }
    /// Per-file sections kept in sync with `page.rows` with monotonic revisions.
    var sections: [ReviewSectionSnapshot] { get }
    /// Monotonic revision bumped whenever `page` or `sections` changes.
    var pageRevision: UInt64 { get }
    /// The rows selected, first to last.
    var selected: ClosedRange<Int>? { get }
    /// Where a comment on the selection goes: nil with nothing selected,
    /// and for a selection with no line or across files.
    var anchor: ReviewAnchor? { get }
    /// Acts on their way to the agent's host.
    var waiting: Int { get }
    /// Why the last act came to nothing, when the page does not say it.
    var notice: String? { get }
    /// The comment being written on the selection, while its field is open.
    var writing: Bool { get set }
    var words: String { get set }
    /// The page as its reader has it, kept while another tab or chat shows.
    var reading: ReviewReading { get }

    /// Takes a new snapshot, moving any drafts onto it.
    func refresh()
    /// Draws lines of a file around its changes that are not shown.
    func open(_ lines: ReviewLines, of path: String)
    func show(_ view: ReviewView)
    func fold(_ path: String, _ folded: Bool)
    /// Puts away the lines opened around a file's changes.
    func onlyChanges(_ path: String)
    /// Marks a file read, or no longer; answers the next one to read.
    func mark(_ path: String, read: Bool) -> String?
    /// What `words` find in the review; nil while there is none.
    func find(_ words: String) -> ReviewFound?
    func toggleComment(_ id: [UInt8])
    func select(_ row: Int)
    func extend(to row: Int)
    func clearSelection()
    /// Writes a draft on the selection; the selection ends once the host
    /// has it.
    func comment(_ text: String)
    func reword(_ id: [UInt8], as text: String)
    func delete(_ id: [UInt8])
    func discardDrafts()
    func startOver()
    /// Prioritizes fetching the given unfetched file paths near the viewport.
    func prioritize(_ paths: [String])
}

/// How a review page is being read: its rows laid out and scrolled, the
/// file at the top, and the comments open for editing.
@MainActor
@Observable
public final class ReviewReading {
    @ObservationIgnored let feed = ReviewFeedView()
    /// The file at the top of the page, which the list of files lights.
    @ObservationIgnored let following = FollowedFile()
    /// The comments being edited, whose rows come and go as the page
    /// scrolls.
    @ObservationIgnored let edits = CommentEdits()
    /// The list of files stands beside the code, or over it where there is
    /// no room beside.
    var floating = false
    /// What is searched for in the review; nil while nothing is.
    public var search: String?
    /// The field it is searched in has the keyboard.
    var searching = false
    /// The files whose definitions the person opened in the list, or shut;
    /// the rest list them while they are read.
    var outlined: [String: Bool] = [:]
    /// What the list says of each file aloud, worked out once for the file
    /// as it is: the list is made again at every definition scrolled past.
    @ObservationIgnored private var spoken: [String: (file: ReviewFileHead, words: String)] = [:]
    /// Opens a file of the review in Files, at a line of it.
    @ObservationIgnored public var wholeFile: @MainActor (_ path: String, _ line: UInt32?) -> Void = { _, _ in }

    public init() {}

    func spoken(_ file: ReviewFileHead) -> String {
        if let kept = spoken[file.path], kept.file == file { return kept.words }
        let words = "\(file.path), \(ChatWords.reviewFileState(file))"
        spoken[file.path] = (file, words)
        return words
    }

    /// Puts the keyboard in the search, opening the list it is over.
    public func find() {
        if search == nil { search = "" }
        searching = true
        finds += 1
    }
    /// Moves each time the search is asked for, so a pane without room for
    /// the list floats it.
    private(set) var finds = 0

    /// Brings a file to the top of the page, open.
    public func go(to path: String) { feed.go(to: "f/\(path)") }

    /// Whether a comment on the page is being edited.
    public var editing: Bool { !edits.drafts.isEmpty }
}

extension ReviewPageSurface {
    public var sections: [ReviewSectionSnapshot] {
        var result: [ReviewSectionSnapshot] = []
        var currentPath = ""
        var currentOffset = 0
        var currentRows: [ReviewRow] = []
        for (idx, row) in page.rows.enumerated() {
            if case .file(let head) = row.of {
                if !currentRows.isEmpty {
                    result.append(
                        ReviewSectionSnapshot(
                            path: currentPath, rowOffset: currentOffset, rows: currentRows, revision: 0))
                }
                currentPath = head.path
                currentOffset = idx
                currentRows = [row]
            } else {
                if currentRows.isEmpty {
                    currentPath = ""
                    currentOffset = idx
                }
                currentRows.append(row)
            }
        }
        if !currentRows.isEmpty {
            result.append(
                ReviewSectionSnapshot(
                    path: currentPath, rowOffset: currentOffset, rows: currentRows, revision: 0))
        }
        return result
    }

    public var pageRevision: UInt64 { 0 }

    public func prioritize(_ paths: [String]) {}
}

extension ChatSurface {
    /// Why the agent failed, once it has and nothing runs: nobody asked for
    /// it to end, and the composer under it says nothing of it, so the
    /// feed's last line does.
    var failedExit: String? {
        guard activity == nil, case .exited(.failed(let why))? = frame?.phase else { return nil }
        return ChatWords.exited(.failed(why))
    }
}
