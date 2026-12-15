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
public protocol ChatSurface: AnyObject {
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
    /// An attachment's bytes, once they are here.
    func bytes(of blob: BlobRef) -> Data?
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
    /// The reader moved the list: whether they are at its newest row, and
    /// the row at the line they read from with how far below that line it
    /// begins (less than nothing when part of it is above).
    func reading(atNewest: Bool, at: (row: String, below: CGFloat)?)
    func jumpToNewest()
    /// There are rows older than the oldest held, to read in above it.
    var hasOlder: Bool { get }
    /// The reader reached the oldest row held.
    func reachedTop()
    /// This client's prompts on their way at the feed's end.
    var landing: [SentPrompt] { get }

    // MARK: The person's messages

    /// Where their messages are in the whole chat, oldest first, the ones
    /// not loaded among them.
    var marks: [MessageMark] { get }
    /// The message being read: the one being or just gone to, else the
    /// last to begin by where the reader reads, or the newest while they
    /// follow.
    var messageRead: UInt64? { get }
    /// The message the feed should go to now.
    var jump: MessageJump? { get }
    func go(to order: UInt64)
    /// What a message says, once it has been read.
    func messageCard(_ order: UInt64) -> MessageCard?
    /// Reads what the messages around the one at `index` say; `again` as
    /// the person comes to look, when an answer may have come since.
    func readCards(around index: Int, again: Bool)

    /// Whether the composer takes words, for a selection's Reply.
    var takesReplies: Bool { get }
    /// Quotes `words` in the composer, the reply to be typed after them.
    func reply(quoting words: String)
}

public extension ChatSurface {
    var activity: Activity? { frame?.composer.activity }
    func attachmentRevision(of id: String) -> Int { 0 }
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
