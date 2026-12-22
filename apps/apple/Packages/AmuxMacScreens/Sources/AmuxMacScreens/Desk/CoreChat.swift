import AmuxAppCore
import AmuxFeed
import AmuxMirror
import AmuxValues
import AmuxWords
import Foundation
import Observation

/// A chat the core has open, as the feed reads and drives it: its rows and
/// what stands around them from the mirror, and every press as the core's
/// own act.
@MainActor
@Observable
public final class CoreChat: ChatSurface {
    public let chat: ChatMirror
    @ObservationIgnored private let desk: DeskDoing
    /// The turn line last opened or closed, held where it is on screen until
    /// the reader moves the list.
    @ObservationIgnored public private(set) var heldRow: String?
    @ObservationIgnored private var placed: (revision: Int, ids: [String], at: [String: Int])?
    @ObservationIgnored private var cachedOpenedSource: [OpenedAgent] = []
    @ObservationIgnored private var cachedOpenedMap: [[UInt8]: OpenedAgent] = [:]
    @ObservationIgnored private var cachedGroupsSource: [GroupView] = []
    @ObservationIgnored private var cachedGroupsMap: [String: GroupState] = [:]
    @ObservationIgnored private var cachedMarksSource: [AmuxAppCore.MessageMark] = []
    @ObservationIgnored private var cachedMarks: [AmuxValues.MessageMark] = []

    public init(_ chat: ChatMirror, desk: DeskDoing) {
        self.chat = chat
        self.desk = desk
    }

    private var feed: FeedView { chat.parts.feed }
    private func send(_ act: FeedAct) { desk.act(.feed(chat.id, act)) }

    // MARK: The rows

    private var places: (ids: [String], at: [String: Int]) {
        let now = chat.orderRevision
        if let placed, placed.revision == now { return (placed.ids, placed.at) }
        let ids = chat.rows.map(\.id)
        var at: [String: Int] = [:]
        at.reserveCapacity(ids.count)
        for (index, id) in ids.enumerated() { at[id] = index }
        placed = (now, ids, at)
        return (ids, at)
    }

    public var ids: [String] { places.ids }

    public func row(_ id: String) -> Row? {
        places.at[id].map { chat.rows[$0] }
    }

    public func row(below id: String) -> Row? {
        guard let at = places.at[id], at + 1 < chat.rows.count else { return nil }
        return chat.rows[at + 1]
    }

    public func rowId(above id: String) -> String? {
        guard let at = places.at[id], at > 0 else { return nil }
        return chat.rows[at - 1].id
    }

    public var revision: Int { chat.revision }
    public var orderRevision: Int { chat.orderRevision }
    public var lastChangedIds: [String]? { chat.lastChangedIds }
    public func revision(of id: String) -> Int { chat.revisions[id] ?? 0 }

    /// Moves when any picture's or file's bytes arrive, so the rows that
    /// show one draw it.
    public var attachmentRevision: Int {
        chat.parts.bytes.count { $0.status == .ready }
    }

    public func attachmentRevision(of id: String) -> Int {
        attachmentRevision
    }

    /// The bytes if they are here. If they were never asked for, they are
    /// now, and ``attachmentRevision`` moves when they land.
    public func bytes(of blob: BlobRef) -> Data? {
        if let data = desk.blob(blob.hash) { return data }
        if blob.size <= Thumbnails.limit, !chat.parts.bytes.contains(where: { $0.key == blob.hash }) {
            // Rows ask while they are being drawn, and the core answers an
            // act at once with every change it holds, which would land in
            // the middle of the drawing.
            DispatchQueue.main.async { [self] in send(.fetch(blob.hash)) }
        }
        return nil
    }

    public func isExpanded(_ id: String) -> Bool { feed.expanded.contains(id) }

    /// The row is drawn anew once the core has it open or shut: its own
    /// contents did not change, so nothing else would.
    public func toggle(_ id: String) {
        send(.detail(id))
        chat.restamp(id)
    }

    public func toggleRun(_ run: Run) { send(.run(run.last)) }
    public func toggleGroup(_ group: SubagentGroup) { send(.group(group.first)) }

    public func opened(by row: Row) -> OpenedAgent? {
        guard let opens = row.opens else { return nil }
        return feed.agents.agents.first { $0.agent.agent == opens }
    }

    public func state(of group: SubagentGroup) -> GroupState? {
        feed.agents.groups.first { $0.first == group.first }?.state
    }

    public var openedAgents: [[UInt8]: OpenedAgent] {
        let agents = feed.agents.agents
        if agents == cachedOpenedSource { return cachedOpenedMap }
        cachedOpenedSource = agents
        cachedOpenedMap = agents.isEmpty
            ? [:]
            : Dictionary(agents.map { ($0.agent.agent, $0) }, uniquingKeysWith: { _, last in last })
        return cachedOpenedMap
    }

    public var groupStates: [String: GroupState] {
        let groups = feed.agents.groups
        if groups == cachedGroupsSource { return cachedGroupsMap }
        cachedGroupsSource = groups
        cachedGroupsMap = groups.isEmpty
            ? [:]
            : Dictionary(groups.map { ($0.first, $0.state) }, uniquingKeysWith: { _, last in last })
        return cachedGroupsMap
    }

    public var liveSubagents: GroupState { feed.agents.live }
    public var live: LiveRow? { feed.live }

    public func toggleTurn(_ turn: UInt64, at id: String) {
        heldRow = id
        send(.turn(turn))
    }

    public func readerMoved() { heldRow = nil }

    public func open(attachment: BlobRef) { send(.open(attachment)) }

    // MARK: Around the rows

    public var activity: Activity? { feed.activity.map(Activity.init) }
    public var ask: AskCard? { chat.parts.asks?.card }
    public var backgroundJobs: Int { Int(chat.parts.agent.card?.backgroundJobs ?? 0) }
    public var empty: Bool { chat.rows.isEmpty }
    public var loadingHint: Bool { feed.loading }

    public var olderNotice: String? {
        let host = chat.parts.agent.card.map { PlaceNames.host($0.host) } ?? "its device"
        switch feed.older {
        case .idle: return nil
        case .loading: return "Loading older messages…"
        case .unreachable: return "Can’t reach \(host) for older messages"
        case .failed: return "Older messages could not be read."
        }
    }

    public var following: Bool { feed.following }
    public var newActivity: Bool { feed.newActivity }
    public var toNewest: Int { Int(feed.toNewest) }
    public func reading(atNewest: Bool, at: (row: String, below: CGFloat)?) {
        let spot = at.map { Spot(row: $0.row, below: Int32($0.below.rounded())) }
        send(.reading(newest: atNewest, at: spot))
    }

    public func jumpToNewest() { send(.toNewest) }
    public var hasOlder: Bool { feed.hasOlder }
    public func reachedTop() { send(.older) }
    public var landing: [SentPrompt] {
        let underway = chat.parts.composer.underway
        guard !underway.isEmpty else { return [] }
        return underway
            .filter { $0.prompt.lands == .feed && !$0.discard.shown }
            .map(\.prompt)
    }

    // MARK: The person's messages

    public var marks: [AmuxValues.MessageMark] {
        let raw = chat.parts.ruler.marks
        if raw == cachedMarksSource { return cachedMarks }
        cachedMarksSource = raw
        cachedMarks = raw.map { AmuxValues.MessageMark(order: $0.order, row: $0.row) }
        return cachedMarks
    }

    public var messageRead: UInt64? { chat.parts.ruler.at }

    public var jump: MessageJump? {
        guard let jump = feed.jump, let row = row(jump.row) else { return nil }
        return MessageJump(order: row.order, row: jump.row, number: Int(jump.number))
    }

    public var nothingYet: Bool { feed.nothingYet }

    public var leftAt: (row: String, below: CGFloat)? {
        feed.leftAt.map { ($0.row, CGFloat($0.below)) }
    }

    public func go(to order: UInt64) { send(.message(order)) }

    public func messageCard(_ order: UInt64) -> AmuxValues.MessageCard? {
        chat.parts.ruler.cards.first { $0.order == order }.map {
            AmuxValues.MessageCard(order: $0.order, atMs: $0.atMs, text: $0.text, answer: $0.answer)
        }
    }

    public func readCards(around index: Int, again: Bool) {
        let marks = chat.parts.ruler.marks
        guard marks.indices.contains(index) else { return }
        send(.lookAt(marks[index].order))
    }

    public var takesReplies: Bool { chat.parts.composer.field != nil }

    public func reply(quoting words: String) {
        desk.act(.composer(chat.id, .write(.quote(words: words, at: nil))))
    }
}

extension Activity {
    /// The core's activity line, as the feed's cells draw it.
    init(_ notice: ActivityNotice) {
        switch notice {
        case .working(let since):
            self.init(kind: .working, sinceMs: since, turnSinceMs: since)
        case .thinking(let since):
            self.init(kind: .thinking, sinceMs: since, turnSinceMs: since)
        case .running(let key, let since, let turn):
            self.init(kind: .running(key: key), sinceMs: since, turnSinceMs: turn)
        case .subagentsWorking(let count, let since):
            self.init(kind: .subagents(count: count), sinceMs: since, turnSinceMs: since)
        case .subagentsWaiting(let summary, let since):
            self.init(kind: .subagents(count: summary.total), sinceMs: since, turnSinceMs: since)
        case .backgroundJobs(let count, let since):
            self.init(kind: .background(jobs: count), sinceMs: since, turnSinceMs: since)
        case .compacting(let since):
            self.init(kind: .compacting, sinceMs: since, turnSinceMs: since)
        case .safetyCheck(let since):
            self.init(kind: .safetyCheck, sinceMs: since, turnSinceMs: since)
        case .retrying(let attempt, let most, let at, let since):
            self.init(
                kind: .retrying(attempt: attempt, maxAttempts: most ?? 0, retryAtMs: at), sinceMs: since,
                turnSinceMs: since)
        }
    }
}

extension ChatWords {
    /// Why the reader was not taken to the message they asked for.
    static func notRead(_ notRead: NotRead) -> String {
        switch notRead {
        case .unreachable(let host): "Only \(PlaceNames.host(host)) has that message, and it can’t be reached."
        case .failed: "That message couldn’t be read."
        }
    }

    /// Why a chat is not current, said under its rows; nil when there is
    /// nothing the person does not know.
    static func problem(_ problem: ChatProblem) -> String? {
        switch problem {
        case .exitedAway(let exit, let host, let away):
            return [exited(exit), Self.away(host, away)].compactMap(\.self).joined(separator: " ")
        case .exited(let exit):
            return exited(exit)
        case .hostAway(let host, let reason):
            return away(host, reason)
        case .detached(let host):
            return away(host, .offline)
        case .reconnecting:
            return "Reconnecting…"
        case .catchingUp:
            return "Catching up…"
        case .refreshing:
            return "Refreshing…"
        }
    }

    private static func exited(_ exit: AgentExit) -> String? {
        switch exit {
        case .failed(let detail): detail.isEmpty ? "The agent ended." : "The agent ended: \(detail)"
        case .settled: nil
        case .finished: "The agent finished."
        case .stopped: "The agent stopped."
        }
    }

    private static func away(_ host: String?, _ reason: AwayReason) -> String {
        let device = host.map { PlaceNames.host($0) } ?? "Its device"
        switch reason {
        case .offline: return "\(device) can’t be reached."
        case .relayNeedsPro: return "\(device) is reached only through the relay, which needs Pro."
        case .deviceSignedOut: return "This Mac is signed out of its account."
        case .deviceRevoked: return "\(device) no longer trusts this Mac."
        }
    }
}
