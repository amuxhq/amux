import AmuxValues
import Foundation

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
