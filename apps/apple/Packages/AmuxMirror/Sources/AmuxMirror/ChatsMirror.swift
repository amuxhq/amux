import AmuxAppCore
import AmuxValues
import Observation

/// One open chat, as the core last handed it over.
@MainActor
@Observable
public final class ChatMirror: Identifiable {
    public let id: ChatId
    public let parts: Parts<NativeChat>
    /// Oldest first.
    @ObservationIgnored public private(set) var rows: [Row] = []
    /// Moves each time any row comes, goes or changes.
    public private(set) var revision = 0
    /// The composer without its fast-moving `activity` field, so the
    /// message being written is not looked at again on every streaming step.
    public private(set) var composerStatic: AmuxAppCore.ComposerView
    private static func stripActivity(_ composer: AmuxAppCore.ComposerView) -> AmuxAppCore.ComposerView {
        var copy = composer
        copy.activity = nil
        return copy
    }

    init(_ id: ChatId, _ parts: NativeChat) {
        self.id = id
        self.parts = Parts(parts)
        self.composerStatic = Self.stripActivity(parts.composer)
    }

    func set(_ part: ChatPart) {
        switch part {
        case .feed(let now): parts.set(\.feed, now)
        case .agent(let now): parts.set(\.agent, now)
        case .composer(let now):
            parts.set(\.composer, now)
            let stripped = Self.stripActivity(now)
            if composerStatic != stripped { composerStatic = stripped }
        case .asks(let now): parts.set(\.asks, now)
        case .card(let now): parts.set(\.card, now)
        case .review(let now): parts.set(\.review, now)
        case .terminals(let now): parts.set(\.terminals, now)
        case .previews(let now): parts.set(\.previews, now)
        }
    }

    func move(_ moved: FeedMoved) {
        revision += 1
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

/// What the shell, the bars and the fields read beside the app's own frame:
/// of the pages of the profile in front, of its agents and of the chats that
/// are open.
@MainActor
@Observable
public final class SharedMirror {
    public let pages: Parts<NativePages>
    public private(set) var agents: [AgentRow] = []
    public private(set) var chats: [ChatId: ChatMirror] = [:]

    init(_ pages: NativePages) {
        self.pages = Parts(pages)
    }

    func adopt(_ next: NativePages) {
        pages.setIfChanged(\.fleet, next.fleet)
        pages.setIfChanged(\.devices, next.devices)
        pages.setIfChanged(\.accounts, next.accounts)
        pages.setIfChanged(\.appearance, next.appearance)
        pages.setIfChanged(\.account, next.account)
        pages.setIfChanged(\.devicesAround, next.devicesAround)
        pages.setIfChanged(\.agents, next.agents)
        pages.setIfChanged(\.crashes, next.crashes)
        pages.setIfChanged(\.report, next.report)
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
        case .devices(let now): pages.set(\.devices, now)
        case .accounts(let now): pages.set(\.accounts, now)
        case .appearance(let now): pages.set(\.appearance, now)
        case .account(let now): pages.set(\.account, now)
        case .devicesAround(let now): pages.set(\.devicesAround, now)
        case .agents(let now): pages.set(\.agents, now)
        case .crashes(let now): pages.set(\.crashes, now)
        case .report(let now): pages.set(\.report, now)
        }
    }
}
