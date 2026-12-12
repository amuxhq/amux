import AmuxValues
import AmuxWords
import Foundation

/// What the card beside a chat says: where the agent works, what it has
/// under way, and what the person opened beside it. Made from what the app
/// already holds about the agent, and nil when there is nothing worth a
/// card.
public struct ChatCard: Equatable {
    /// The card's first row.
    public enum Head: Equatable {
        /// A folder in a repository, on a branch unless it is detached, with
        /// the branch that one was made from when it has one of its own.
        case branch(name: String?, base: String?)
        /// A folder outside any repository, by its name.
        case folder(String)
    }

    /// A terminal the person opened in the agent's folder.
    public struct Terminal: Equatable, Identifiable {
        public enum End: Equatable { case exited, failed }

        public let id: String
        /// The command in it, else its name.
        let words: String
        let isCommand: Bool
        /// How its command went, once it has; nil while one runs or none has.
        let end: End?

        init(_ item: TerminalItem) {
            id = item.id
            isCommand = !item.command.isEmpty && (item.state == .running || item.exitCode != nil)
            words = isCommand ? ChatWords.firstLine(item.command) : TerminalWords.name(item)
            end = switch item.state {
            case .running: nil
            case .prompt: item.exitCode.map { $0 == 0 ? .exited : .failed }
            case .exited: (item.exitCode ?? 0) == 0 ? .exited : .failed
            }
        }
    }

    /// A page open in a browser tab.
    public struct Preview: Equatable, Identifiable {
        public let id: UUID
        let title: String
    }

    /// An agent this one started that is still going.
    struct Subagent: Equatable, Identifiable {
        /// What sets it apart from one simply running.
        enum Mark: Equatable { case waiting, failed, away }

        let card: FleetCard
        let mark: Mark?
        var id: AgentKey { card.agent }

        /// Nil for one that finished or was stopped: it has left the list.
        init?(_ card: FleetCard) {
            self.card = card
            switch card.state {
            case .exited(.failed): mark = .failed
            case .hostAway, .hostOffline:
                guard Self.going(card.familyAttention) else { return nil }
                mark = .away
            case .unsupported: return nil
            default:
                guard Self.going(card.familyAttention) else { return nil }
                mark = card.familyAttention == .needsYou ? .waiting : nil
            }
        }

        private static func going(_ attention: Attention) -> Bool {
            switch attention {
            case .working, .starting, .needsYou: true
            case .idle, .exited: false
            }
        }
    }

    /// Where the agent works, and whether that folder is on this Mac.
    let head: Head
    /// The agent's folder here, to open in an editor; nil for an agent on
    /// another device.
    let folder: String?
    /// The row that opens the review. A subagent its parent's provider runs
    /// has none: it works in its parent's folder, so the changes there are
    /// its parent's to review.
    let reviews: Bool
    let changes: ChangeTotals?
    let parent: FleetCard?
    let tasks: TasksView?
    /// Tool servers the agent is without, over the jobs running: those that
    /// failed, then those only waiting to be signed in to.
    let servers: [ServerView]
    let jobs: [JobRow]
    /// Those waiting on the person first.
    let subagents: [Subagent]
    let terminals: [Terminal]
    let previews: [Preview]

    /// `git` is nil outside a repository. `folder` is the agent's, and
    /// `here` whether it is on this Mac.
    public init?(
        git: BranchView?, folder: String, here: Bool, native: Bool, changes: ChangeTotals?, overview: Overview?,
        family: FamilyHeader?, terminals: [TerminalItem], previews: [(id: UUID, title: String)]
    ) {
        head = git.map { .branch(name: $0.name, base: $0.base) }
            ?? .folder((folder as NSString).lastPathComponent)
        self.folder = here && !folder.isEmpty ? folder : nil
        reviews = git != nil && !native
        self.changes = changes
        parent = family?.parent
        tasks = overview?.tasks
        let without = overview?.failedServers ?? []
        servers = without.filter { !$0.needsAuth } + without.filter(\.needsAuth)
        // The provider's own subagents are agents, listed among them.
        jobs = (overview?.jobs ?? []).filter { $0.kind != .subagent }
        let going = (family?.children ?? []).compactMap(Subagent.init)
        subagents = going.filter { $0.mark == .waiting } + going.filter { $0.mark != .waiting }
        self.terminals = terminals.map(Terminal.init)
        self.previews = previews.map { Preview(id: $0.id, title: $0.title) }
        // A folder's name with nothing to open says nothing the title row
        // doesn't.
        if git == nil, self.folder == nil, parent == nil, sections.isEmpty { return nil }
    }

    /// A part of the card under a heading of its own, which folds it.
    enum Section: String, CaseIterable {
        case tasks, background, subagents, tools
    }

    /// The sections with something in them, in the card's order.
    var sections: [Section] {
        Section.allCases.filter { section in
            switch section {
            case .tasks: tasks != nil
            case .background: !servers.isEmpty || !jobs.isEmpty
            case .subagents: !subagents.isEmpty
            case .tools: !terminals.isEmpty || !previews.isEmpty
            }
        }
    }

    /// What a section's heading counts.
    func count(_ section: Section) -> String {
        switch section {
        case .tasks: tasks.map { "\($0.done) of \($0.total)" } ?? ""
        // The servers are no part of the count, and a 0 over one would read
        // as an empty list.
        case .background: jobs.isEmpty ? "" : "\(jobs.count)"
        case .subagents: "\(subagents.count)"
        case .tools: "\(terminals.count + previews.count)"
        }
    }

    /// What a folded section still shows in its heading, so a fold never
    /// hides something that needs the person.
    enum Urgent: Equatable { case waiting, failed, server }

    func urgent(_ section: Section) -> Urgent? {
        switch section {
        case .tasks, .tools: nil
        case .background: servers.contains { !$0.needsAuth } ? .server : nil
        case .subagents:
            subagents.contains { $0.mark == .waiting } ? .waiting
                : subagents.contains { $0.mark == .failed } ? .failed : nil
        }
    }
}

/// The card's sections the person folded: theirs, the same in every chat,
/// and kept across launches. Nothing but the person folds or opens one.
struct CardFolds: RawRepresentable, Equatable {
    private(set) var folded: Set<ChatCard.Section> = []

    init() {}

    init(rawValue: String) {
        folded = Set(rawValue.split(separator: ",").compactMap { ChatCard.Section(rawValue: String($0)) })
    }

    var rawValue: String {
        ChatCard.Section.allCases.filter(folded.contains).map(\.rawValue).joined(separator: ",")
    }

    func contains(_ section: ChatCard.Section) -> Bool { folded.contains(section) }

    mutating func toggle(_ section: ChatCard.Section) {
        if folded.remove(section) == nil { folded.insert(section) }
    }
}

/// Where a chat's column stands in the room it has, and whether the card
/// fits beside it.
///
/// The column is centred while the card fits in the space that leaves.
/// Below that it moves left to make room, then narrows, and the card goes
/// only once the column would be too narrow to read. Keeping it centred
/// instead would need a window some 1,730 points wide before the card
/// showed beside the fleet, which no laptop has.
struct ChatColumn: Equatable {
    static let card: CGFloat = 296
    /// The card's distance from the chat's top and right edges.
    static let inset: CGFloat = 20
    /// The least between the column and the card.
    static let gap: CGFloat = 24
    /// The narrowest the column goes to keep the card beside it.
    static let narrowest: CGFloat = 560

    let x: CGFloat
    let width: CGFloat
    let showsCard: Bool

    /// `card` is whether there is one to show.
    init(room: CGFloat, card: Bool) {
        let taken = Self.card + Self.inset + Self.gap
        let alone = max(0, min(Metrics.reading, room - 2 * Metrics.gutter))
        let beside = min(Metrics.reading, room - Metrics.gutter - taken)
        showsCard = card && beside >= Self.narrowest
        width = showsCard ? beside : alone
        let centred = ((room - width) / 2).rounded(.down)
        x = showsCard ? min(centred, room - taken - width) : centred
    }

    /// How far the column's middle is from the room's.
    func shift(in room: CGFloat) -> CGFloat { x + width / 2 - room / 2 }
}
