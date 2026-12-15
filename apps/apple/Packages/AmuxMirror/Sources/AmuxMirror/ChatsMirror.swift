import AmuxAppCore
import AmuxValues
import Observation

/// One open chat, as the core last handed it over.
@MainActor
@Observable
public final class ChatMirror: Identifiable {
    public let id: ChatId
    public let parts: Parts<ChatParts>
    /// Oldest first.
    public private(set) var rows: [Row] = []

    init(_ id: ChatId, _ parts: ChatParts) {
        self.id = id
        self.parts = Parts(parts)
    }

    func set(_ part: ChatPart) {
        switch part {
        case .feed(let now): parts.set(\.feed, now)
        case .ruler(let now): parts.set(\.ruler, now)
        case .agent(let now): parts.set(\.agent, now)
        case .gone(let now): parts.set(\.gone, now)
        case .start(let now): parts.set(\.start, now)
        case .composer(let now): parts.set(\.composer, now)
        case .asks(let now): parts.set(\.asks, now)
        case .card(let now): parts.set(\.card, now)
        case .review(let now): parts.set(\.review, now)
        case .files(let now): parts.set(\.files, now)
        case .terminals(let now): parts.set(\.terminals, now)
        case .previews(let now): parts.set(\.previews, now)
        }
    }

    func move(_ moved: FeedMoved) {
        rows.move(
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

/// What every app shows beside its own frame: the pages of the profile in
/// front, the rows of its list of agents, and the chats that are open.
@MainActor
@Observable
public final class SharedMirror {
    public let pages: Parts<Pages>
    public private(set) var agents: [AgentRow] = []
    public private(set) var chats: [ChatId: ChatMirror] = [:]

    init(_ pages: Pages) {
        self.pages = Parts(pages)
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
        case .account(let now): pages.set(\.account, now)
        case .agents(let now): pages.set(\.agents, now)
        case .crashes(let now): pages.set(\.crashes, now)
        case .report(let now): pages.set(\.report, now)
        case .export(let now): pages.set(\.export, now)
        case .update(let now): pages.set(\.update, now)
        }
    }
}
