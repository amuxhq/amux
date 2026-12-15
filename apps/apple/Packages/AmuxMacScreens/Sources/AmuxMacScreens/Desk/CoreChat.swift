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
    /// The rows opened to their detail, as asked of the core, which keeps
    /// them too but does not hand them back.
    private var expanded: Set<String> = []
    /// The turn line last opened or closed, held where it is on screen until
    /// the reader moves the list.
    @ObservationIgnored public private(set) var heldRow: String?
    @ObservationIgnored private var placed: (revision: Int, ids: [String], at: [String: Int])?

    public init(_ chat: ChatMirror, desk: DeskDoing) {
        self.chat = chat
        self.desk = desk
    }

    private var feed: FeedView { chat.parts.feed }
    private func send(_ act: FeedAct) { desk.act(.feed(chat.id, act)) }

    // MARK: The rows

    private var places: (ids: [String], at: [String: Int]) {
        let now = chat.revision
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

    public var revision: Int { chat.revision }
    public func revision(of id: String) -> Int { chat.revisions[id] ?? 0 }

    /// Moves when any picture's or file's bytes arrive, so the rows that
    /// show one draw it.
    public func attachmentRevision(of id: String) -> Int {
        chat.parts.bytes.count { $0.status == .ready }
    }

    public func isExpanded(_ id: String) -> Bool { expanded.contains(id) }

    public func toggle(_ id: String) {
        if expanded.remove(id) == nil { expanded.insert(id) }
        chat.restamp(id)
        send(.detail(id))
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

    public var liveSubagents: GroupState { feed.agents.live }
    public var live: LiveRow? { nil }

    public func toggleTurn(_ turn: UInt64, at id: String) {
        heldRow = id
        send(.turn(turn))
    }

    public func readerMoved() { heldRow = nil }

    public func open(attachment: BlobRef) { send(.open(attachment)) }
    public var previewed: URL? {
        get { nil }
        set {}
    }

    // MARK: Around the rows

    public var frame: ChatFrame? { nil }

    public var activity: Activity? { feed.activity.map(Activity.init) }
    public var ask: AskCard? { nil }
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

    public var notice: String? { nil }
    public var following: Bool { feed.following }
    public var newActivity: Bool { feed.newActivity }
    public var toNewest: Int { Int(feed.toNewest) }
    public func reading(atNewest: Bool) { send(.reading(newest: atNewest, at: nil)) }
    public func jumpToNewest() { send(.toNewest) }
    public func reachedTop() { send(.older) }
    public var landing: [SentPrompt] { [] }

    // MARK: The person's messages

    public var marks: [AmuxValues.MessageMark] {
        chat.parts.ruler.marks.map { AmuxValues.MessageMark(order: $0.order, row: $0.row) }
    }

    public var seeking: UInt64? { chat.parts.ruler.at }

    public var jump: MessageJump? {
        guard let jump = feed.jump, let row = row(jump.row) else { return nil }
        return MessageJump(order: row.order, row: jump.row, number: Int(jump.number))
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

    // MARK: The composer, which the core's own composer view draws

    public var message: Draft {
        get { Draft(parts: []) }
        set {}
    }

    public func take(_ data: Data, name: String, mime: String, image: Bool) -> DraftAttachment? { nil }
    public func bytes(of blob: BlobRef) -> Data? { desk.blob(blob.hash) }
    public var settings: SettingsView? { nil }
    public func change(_ setting: SettingChange) {}
    public var canSend: Bool { false }
    public var hasMessage: Bool { false }
    public var canResume: Bool { false }
    public var sending: Bool { false }
    public var slashMatches: [CommandMatch] { [] }
    public func pick(_ match: CommandMatch) {}
    public func send() {}
    public func resume() {}
    public func interrupt() {}
    public func stopJob(_ key: String) {}
    public func withdraw(_ queued: QueuedRow) {}
    public func sendNow(_ queued: QueuedRow) {}

    // MARK: Asks, drawn from the core's own ask view

    public func answer(choice: Int, note: String?) {}
    public func answer(responses: [QuestionResponse]) {}
    public func replyInstead(_ text: String, soFar: [QuestionResponse]) {}
    public func submit(form values: [FormValue]) {}
    // Never asked: `ask` is always nil here.
    public func askTransition(for card: AskCard) -> AskTransition { preconditionFailure("the core draws asks") }
    public func reduceAsk(for card: AskCard, event: AskEvent) -> AskTransition {
        preconditionFailure("the core draws asks")
    }

    // MARK: Changes and the review

    public var changes: ChangeTotals? { nil }
    public var reviewPage: (any ReviewPageSurface)? { nil }
    public func openReviewPage() {}
    public func closeReviewPage() {}
    public var reviewChip: ReviewChip? { nil }
    public func discardReviewDrafts() {}
    public func reviewRound(_ sent: SentReviewRef) async -> ReviewPage? { nil }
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
    /// Why a chat is not current, said under its rows.
    static func problem(_ problem: ChatProblem) -> String {
        switch problem {
        case .exitedAway(let exit, let host, let away):
            return "\(exited(exit)) \(Self.away(host, away))"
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

    private static func exited(_ exit: AgentExit) -> String {
        switch exit {
        case .failed(let detail): detail.isEmpty ? "The agent ended." : "The agent ended: \(detail)"
        case .settled: "The agent is settled."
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
