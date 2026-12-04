import AmuxValues

/// Localized wording and helpers for the Rust-defined `AgentStanding`.
extension AgentStanding {
    /// The agent `opened` when the fleet holds it, else the call's `state`.
    public static func of(_ opened: OpenedAgent?, call state: CallPhase) -> AgentStanding {
        if let opened { return opened.standing }
        return switch state {
        case .pending, .running: .running
        case .asking: .needsYou
        case .succeeded: .done
        case .failed: .failed
        case .cancelled, .denied: .stopped
        }
    }

    /// "running", "waiting on you", "done", as the row's meta.
    public var words: String {
        switch self {
        case .running: String(localized: "running")
        case .needsYou: String(localized: "waiting on you")
        case .idle: String(localized: "idle")
        case .done: String(localized: "done")
        case .stopped: String(localized: "stopped")
        case .failed: String(localized: "failed")
        }
    }

    /// Whole localized phrase for one standing bucket in a group summary.
    public func countWords(_ count: UInt32) -> String {
        switch self {
        case .running: String(localized: "\(count) running")
        case .needsYou: String(localized: "\(count) waiting on you")
        case .idle: String(localized: "\(count) idle")
        case .done: String(localized: "\(count) done")
        case .stopped: String(localized: "\(count) stopped")
        case .failed: String(localized: "\(count) failed")
        }
    }

    /// Still at work, so a row draws it bright.
    public var live: Bool { self == .running }
}

extension GroupState {
    /// No agents at all: what a chat whose rows open none comes to.
    public static let empty = GroupState(
        agents: 0, running: 0, needsYou: 0, idle: 0, finished: 0, ended: 0, failed: 0, unknown: 0,
        summary: SubagentGroupSummary(total: 0, parts: [], standing: .done))
}

extension ChatWords {
    /// "4 subagents": the one row the calls of a turn fold into.
    public static func subagentGroup(_ count: UInt32) -> String {
        count == 1 ? String(localized: "1 subagent") : String(localized: "\(count) subagents")
    }

    /// "2 running · 1 waiting on you · 1 done": what a group's agents come
    /// to, by where each stands, in Rust's canonical action order.
    public static func subagentGroupState(_ state: GroupState) -> String {
        state.summary.parts.map { $0.standing.countWords($0.count) }.joined(separator: " · ")
    }

    /// "3 subagents · 2 running · 1 waiting on you": the activity line while
    /// the agent waits on its subagents and one of them waits on the person.
    public static func subagentActivity(_ live: GroupState) -> String {
        "\(subagentGroup(live.agents)) · \(subagentGroupState(live))"
    }

    /// The counts `subagentGroupState` says, apart, so a client can ink each.
    public static func subagentGroupParts(_ state: GroupState) -> [(count: UInt32, standing: AgentStanding)] {
        state.summary.parts.map { (count: $0.count, standing: $0.standing) }
    }

    /// The one standing a group's mark takes, computed once in Rust.
    public static func subagentGroupStanding(_ state: GroupState) -> AgentStanding {
        state.summary.standing
    }

    /// "Claude runs this subagent": the head of a provider subagent's
    /// composer, which has no text box because the provider lets only the
    /// parent's model talk to it. The program is named as its host names it.
    public static func nativeRunner(_ provider: String?) -> String {
        guard let provider, !provider.isEmpty else {
            return String(localized: "Its provider runs this subagent")
        }
        return String(localized: "\(provider) runs this subagent")
    }

    /// Under the head: why there is nowhere to type.
    public static let nativeTakesNoMessages = String(localized: "It takes no messages.")
}

extension Composer {
    /// A provider subagent's own Stop, when the chat is one; nil for every
    /// other chat, which has a text box.
    public var nativeStop: JobStop? {
        if case .native(let stop) = self { return stop }
        return nil
    }
}
