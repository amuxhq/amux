import AmuxAppCore
import AmuxValues
import Observation

/// One open chat, as the core last handed it over.
@MainActor
@Observable
public final class ChatMirror: Identifiable {
    public let id: ChatId
    public let parts: Parts<ChatParts>
    /// Oldest first. Not observed directly: lists watch `revision` or
    /// `orderRevision`, and empty-state notices watch `isEmpty`.
    @ObservationIgnored public private(set) var rows: [Row] = []
    /// Whether `rows` is empty, tracked separately so streaming updates
    /// never invalidate views that only care whether the chat is blank.
    public private(set) var isEmpty = true
    /// Row ids inserted or changed in the most recent `move(_:)`, for O(1)
    /// single-step updates without scanning the entire list.
    @ObservationIgnored public private(set) var lastChangedIds: [String] = []
    /// Moves each time a row comes or changes, by row id, so a list that
    /// measured a row knows to measure it again. A row never handed over
    /// has none.
    @ObservationIgnored public private(set) var revisions: [String: Int] = [:]
    /// Moves each time any row comes, goes or changes.
    public private(set) var revision = 0
    /// Moves only when rows are added or removed, not when an existing row's
    /// body changes in place (streaming prose).
    @ObservationIgnored public private(set) var orderRevision = 0
    /// Whether the chat's card is worth showing: tracked separately so
    /// streaming card updates do not re-evaluate `ChatPart.body`.
    public private(set) var cardWorthShowing: Bool
    /// The chat's host name: tracked separately so streaming agent-card
    /// updates do not re-evaluate `ChatPart.body`.
    public private(set) var hostName: String?
    /// The composer without its fast-moving `activity` field, so headers,
    /// standing bars, and composer fields do not invalidate on every streaming step.
    public private(set) var composerStatic: AmuxAppCore.ComposerView
    /// Stable subset of `FeedView` excluding fast-moving streaming fields
    /// (`activity`, `live`, `agents`, `goTo`), so scroll buttons and notices
    /// do not invalidate on every streaming step.
    public struct FeedStanding: Equatable, Sendable {
        public var older: Older
        public var loading: Bool
        public var nothingYet: Bool
        public var following: Bool
        public var newActivity: Bool
        public var notRead: NotRead?
        public var opening: Opening?
        public var hasActivity: Bool

        init(_ feed: FeedView) {
            self.older = feed.older
            self.loading = feed.loading
            self.nothingYet = feed.nothingYet
            self.following = feed.following
            self.newActivity = feed.newActivity
            self.notRead = feed.notRead
            self.opening = feed.opening
            self.hasActivity = feed.activity != nil
        }
    }
    public private(set) var feedStanding: FeedStanding
    /// The lines of the terminal on screen.
    public private(set) var terminal: [AmuxAppCore.TerminalLine] = []
    /// The rows of its review, while that is on screen.
    public private(set) var review: [ReviewRow] = []

    private static func stripActivity(_ composer: AmuxAppCore.ComposerView) -> AmuxAppCore.ComposerView {
        var copy = composer
        copy.activity = nil
        return copy
    }

    init(_ id: ChatId, _ parts: ChatParts) {
        self.id = id
        self.parts = Parts(parts)
        self.cardWorthShowing = parts.card?.worthShowing == true
        self.hostName = parts.agent.card?.host
        self.composerStatic = Self.stripActivity(parts.composer)
        self.feedStanding = FeedStanding(parts.feed)
    }

    func set(_ part: ChatPart) {
        switch part {
        case .feed(let now):
            parts.set(\.feed, now)
            let standing = FeedStanding(now)
            if feedStanding != standing { feedStanding = standing }
        case .ruler(let now): parts.set(\.ruler, now)
        case .agent(let now):
            parts.set(\.agent, now)
            let host = now.card?.host
            if hostName != host { hostName = host }
        case .gone(let now): parts.set(\.gone, now)
        case .start(let now): parts.set(\.start, now)
        case .composer(let now):
            parts.set(\.composer, now)
            let stripped = Self.stripActivity(now)
            if composerStatic != stripped { composerStatic = stripped }
        case .asks(let now): parts.set(\.asks, now)
        case .card(let now):
            parts.set(\.card, now)
            let worth = now?.worthShowing == true
            if cardWorthShowing != worth { cardWorthShowing = worth }
        case .review(let now): parts.set(\.review, now)
        case .reviewMap(let now): parts.set(\.reviewMap, now)
        case .terminals(let now): parts.set(\.terminals, now)
        case .previews(let now): parts.set(\.previews, now)
        case .bytes(let now): parts.set(\.bytes, now)
        }
    }

    /// Has a row measured again though the core did not change it: what
    /// the reader opened under it moved.
    public func restamp(_ id: String) {
        revision += 1
        revisions[id] = revision
        lastChangedIds = [id]
    }

    func move(_ moved: FeedMoved) {
        revision += 1
        if !moved.removed.isEmpty || !moved.inserted.isEmpty { orderRevision += 1 }
        lastChangedIds.removeAll(keepingCapacity: true)
        for one in moved.inserted {
            revisions[one.row.id] = revision
            lastChangedIds.append(one.row.id)
        }
        for one in moved.changed {
            revisions[one.row.id] = revision
            lastChangedIds.append(one.row.id)
        }
        rows.move(
            removed: moved.removed, inserted: moved.inserted.lazy.map { ($0.at, $0.row) },
            changed: moved.changed.lazy.map { ($0.at, $0.row) })
        let empty = rows.isEmpty
        if isEmpty != empty { isEmpty = empty }
    }

    func move(_ moved: TerminalLinesMoved) {
        terminal.move(
            removed: moved.removed, inserted: moved.inserted.lazy.map { ($0.at, $0.line) },
            changed: moved.changed.lazy.map { ($0.at, $0.line) })
    }

    func move(_ moved: ReviewMoved) {
        review.move(
            removed: moved.removed, inserted: moved.inserted.lazy.map { ($0.at, $0.row) },
            changed: moved.changed.lazy.map { ($0.at, $0.row) })
    }
}

extension Array {
    /// Rows that went, rows that came, then rows that changed where they
    /// are, each place counted as the list stands at that moment.
    mutating func move(
        removed: [UInt32], inserted: some Sequence<(UInt32, Element)>, changed: some Sequence<(UInt32, Element)>
    ) {
        for at in removed { remove(at: Int(at)) }
        for (at, row) in inserted { insert(row, at: Int(at)) }
        for (at, row) in changed { self[Int(at)] = row }
    }
}

/// Files being looked through, as the core last handed them over.
@MainActor
@Observable
public final class FilesMirror {
    public let parts: Parts<FilesParts>
    /// The rows of each folder on screen that has any.
    public private(set) var rows: [Listing: [FolderRow]] = [:]

    init(_ parts: FilesParts) {
        self.parts = Parts(parts)
    }

    func set(_ part: FilesPart) {
        switch part {
        case .folders(let now): parts.set(\.folders, now)
        case .refresh(let now): parts.set(\.refresh, now)
        case .finds(let now): parts.set(\.finds, now)
        case .open(let now): parts.set(\.open, now)
        case .failed(let now): parts.set(\.failed, now)
        }
    }

    /// A folder left with no rows is no longer on screen.
    func move(_ at: Listing, _ moved: FoldersMoved) {
        var folder = rows[at] ?? []
        folder.move(
            removed: moved.removed, inserted: moved.inserted.lazy.map { ($0.at, $0.row) },
            changed: moved.changed.lazy.map { ($0.at, $0.row) })
        rows[at] = folder.isEmpty ? nil : folder
    }
}

/// What every app shows beside its own frame: the pages of the profile in
/// front, the rows of its list of agents, the chats that are open and the
/// files being looked through.
@MainActor
@Observable
public final class SharedMirror {
    public let pages: Parts<Pages>
    public private(set) var agents: [AgentRow] = []
    public private(set) var chats: [ChatId: ChatMirror] = [:]
    public private(set) var files: [FilesOf: FilesMirror] = [:]

    init(_ pages: Pages) {
        self.pages = Parts(pages)
    }

    func adopt(_ next: Pages) {
        pages.setIfChanged(\.fleet, next.fleet)
        pages.setIfChanged(\.newAgent, next.newAgent)
        pages.setIfChanged(\.devices, next.devices)
        pages.setIfChanged(\.setup, next.setup)
        pages.setIfChanged(\.usage, next.usage)
        pages.setIfChanged(\.accounts, next.accounts)
        pages.setIfChanged(\.settings, next.settings)
        pages.setIfChanged(\.pro, next.pro)
        pages.setIfChanged(\.appearance, next.appearance)
        pages.setIfChanged(\.account, next.account)
        pages.setIfChanged(\.devicesAround, next.devicesAround)
        pages.setIfChanged(\.agents, next.agents)
        pages.setIfChanged(\.crashes, next.crashes)
        pages.setIfChanged(\.report, next.report)
        pages.setIfChanged(\.export, next.export)
        pages.setIfChanged(\.update, next.update)
        pages.setIfChanged(\.network, next.network)
        pages.setIfChanged(\.notifications, next.notifications)
        pages.setIfChanged(\.keys, next.keys)
    }

    func apply(_ moved: [SharedMoved]) {
        for one in moved {
            switch one {
            case .page(let part): set(part)
            case .agents(let moved):
                agents.move(
                    removed: moved.removed, inserted: moved.inserted.lazy.map { ($0.at, $0.row) },
                    changed: moved.changed.lazy.map { ($0.at, $0.row) })
            case .opened(let id, let parts): chats[id] = ChatMirror(id, parts)
            case .closed(let id): chats[id] = nil
            case .chat(let id, let part): chats[id]?.set(part)
            case .rows(let id, let moved): chats[id]?.move(moved)
            case .terminalLines(let id, let moved): chats[id]?.move(moved)
            case .reviewRows(let id, let moved): chats[id]?.move(moved)
            case .filesOpened(let of, let parts): files[of] = FilesMirror(parts)
            case .filesClosed(let of): files[of] = nil
            case .files(let of, let part): files[of]?.set(part)
            case .folder(let of, let at, let moved): files[of]?.move(at, moved)
            }
        }
    }

    private func set(_ part: PagePart) {
        switch part {
        case .fleet(let now): pages.set(\.fleet, now)
        case .newAgent(let now): pages.set(\.newAgent, now)
        case .devices(let now): pages.set(\.devices, now)
        case .setup(let now): pages.set(\.setup, now)
        case .usage(let now): pages.set(\.usage, now)
        case .accounts(let now): pages.set(\.accounts, now)
        case .settings(let now): pages.set(\.settings, now)
        case .pro(let now): pages.set(\.pro, now)
        case .appearance(let now): pages.set(\.appearance, now)
        case .account(let now): pages.set(\.account, now)
        case .devicesAround(let now): pages.set(\.devicesAround, now)
        case .agents(let now): pages.set(\.agents, now)
        case .crashes(let now): pages.set(\.crashes, now)
        case .report(let now): pages.set(\.report, now)
        case .export(let now): pages.set(\.export, now)
        case .update(let now): pages.set(\.update, now)
        case .network(let now): pages.set(\.network, now)
        case .notifications(let now): pages.set(\.notifications, now)
        case .keys(let now): pages.set(\.keys, now)
        }
    }
}
