import AmuxValues
import Foundation

/// What the card around a chat says: where the agent works and what it
/// changed, what it has under way, and what the person opened beside it.
/// Made from what the app already holds about the agent. The Mac keeps it
/// beside the chat; the phone calls it the overview and pulls it in from the
/// edge.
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
        public let words: String
        public let isCommand: Bool
        /// How its command went, once it has; nil while one runs or none has.
        public let end: End?

        public init(_ item: TerminalItem) {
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
        public let title: String
    }

    public let head: Head
    /// The agent's folder, whole; empty until the fleet has the agent.
    public let folder: String
    /// Whether that folder is on this device, to open in an app here.
    public let here: Bool
    /// The row that opens the review. A subagent its parent's provider runs
    /// has none: it works in its parent's folder, so the changes there are
    /// its parent's to review.
    public let reviews: Bool
    public let changes: ChangeTotals?
    public let parent: FleetCard?
    public let tasks: TasksView?
    /// Tool servers the agent is without, over the jobs running: those that
    /// failed, then those only waiting to be signed in to.
    public let servers: [ServerView]
    public let jobs: [JobRow]
    /// The agents it started that are worth a row, those waiting on the
    /// person first.
    public let subagents: [FamilyChild]
    /// Those that are over, which are one line between them.
    public let over: [FleetCard]
    public let terminals: [Terminal]
    public let previews: [Preview]

    /// `git` is nil outside a repository.
    public init(
        git: BranchView?, folder: String, here: Bool = false, native: Bool, changes: ChangeTotals?, overview: Overview?,
        family: FamilyHeader?, terminals: [TerminalItem], previews: [(id: UUID, title: String)] = []
    ) {
        head = git.map { .branch(name: $0.name, base: $0.base) }
            ?? .folder((folder as NSString).lastPathComponent)
        self.folder = folder
        self.here = here
        reviews = git != nil && !native
        self.changes = changes
        parent = family?.parent
        tasks = (overview?.tasks).flatMap { $0.entries.isEmpty ? nil : $0 }
        let without = overview?.failedServers ?? []
        servers = without.filter { !$0.needsAuth } + without.filter(\.needsAuth)
        // The provider's own subagents are agents, listed among them.
        jobs = (overview?.jobs ?? []).filter { $0.kind != .subagent }
        let children = family?.children ?? []
        subagents = children.filter { $0.standing != .over }
        over = children.filter { $0.standing == .over }.map(\.card)
        self.terminals = terminals.map(Terminal.init)
        self.previews = previews.map { Preview(id: $0.id, title: $0.title) }
    }

    /// A part of the card under a heading of its own.
    public enum Section: String, CaseIterable {
        case tasks, background, subagents, tools
    }

    /// The sections with something in them, in the card's order.
    public var sections: [Section] {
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
    public func count(_ section: Section) -> String {
        switch section {
        case .tasks: tasks.map { String(localized: "\(Int($0.done)) of \(Int($0.total))") } ?? ""
        // The servers are no part of the count, and a 0 over one would read
        // as an empty list.
        case .background: jobs.isEmpty ? "" : "\(jobs.count)"
        case .subagents: subagents.isEmpty ? "" : "\(subagents.count)"
        case .tools: "\(terminals.count + previews.count)"
        }
    }

    /// What a folded section still shows in its heading, so a fold never
    /// hides something that needs the person.
    public enum Urgent: Equatable { case waiting, failed, server }

    public func urgent(_ section: Section) -> Urgent? {
        switch section {
        case .tasks, .tools: nil
        case .background: servers.contains { !$0.needsAuth } ? .server : nil
        case .subagents:
            subagents.contains { $0.standing == .waiting } ? .waiting
                : subagents.contains { $0.standing == .failed } ? .failed : nil
        }
    }
}

/// What is going on around a chat right now, in the few words the phone's
/// overview tab has: the one thing most worth knowing. Nil when nothing is,
/// and then there is no tab. Changed files, a tool server that failed and an
/// open terminal are in the overview too, but none of them is under way.
public enum LiveWork: Equatable, Sendable {
    /// Subagents waiting on the person: the one, or how many.
    case waiting(name: String?, count: Int)
    case tasks(done: Int, total: Int)
    case subagents(Int)
    case background(Int)

    /// `phase` is the agent's own: its task list is under way only while it
    /// is, however much of the list it left undone.
    public init?(card: ChatCard, phase: PhaseView?) {
        let waiting = card.subagents.filter { $0.standing == .waiting }
        let running = card.subagents.filter { $0.standing == .running }
        if !waiting.isEmpty {
            self = .waiting(name: waiting.count == 1 ? waiting[0].card.name : nil, count: waiting.count)
        } else if let tasks = card.tasks, tasks.done < tasks.total, phase == .working || phase == .needsYou {
            self = .tasks(done: Int(tasks.done), total: Int(tasks.total))
        } else if !running.isEmpty {
            self = .subagents(running.count)
        } else if !card.jobs.isEmpty {
            self = .background(card.jobs.count)
        } else {
            return nil
        }
    }

    /// It is the person's turn somewhere.
    public var needsYou: Bool {
        if case .waiting = self { return true }
        return false
    }

    public var words: String {
        switch self {
        case .waiting(let name?, _) where !name.isEmpty: String(localized: "\(name) needs you")
        case .waiting(_, 1): String(localized: "A subagent needs you")
        case .waiting(_, let count): String(localized: "\(count) subagents need you")
        case .tasks(let done, let total): String(localized: "\(done) of \(total) tasks")
        case .subagents(let count): ChatWords.subagentGroup(UInt32(count))
        case .background(let count): String(localized: "\(count) in background")
        }
    }

    public var icon: AmuxIcon {
        switch self {
        case .waiting: .needsYou
        case .tasks: .listChecks
        case .subagents: .agent
        case .background: .terminal
        }
    }
}
