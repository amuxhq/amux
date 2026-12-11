import AmuxValues
import AmuxWords
import Foundation

/// A part of the app the rail switches between. Each has its own sidebar
/// and its own centre; the window around them stays put.
public enum Surface: String, CaseIterable, Identifiable, Sendable {
    case agents
    case hosts
    case usage

    public var id: String { rawValue }

    var title: String {
        switch self {
        case .agents: "Agents"
        case .hosts: "Devices"
        case .usage: "Usage"
        }
    }

    var symbol: AmuxIcon {
        switch self {
        case .agents: .home
        case .hosts: .devices
        case .usage: .usage
        }
    }
}

/// What the tool window shows: the agent's review, or a file it named.
public enum Tool: Sendable {
    case review
    case file
}

/// Where the window is: the surface, what is open on it, and which panes
/// show. One value, so the storybook can put the window anywhere and the
/// app can remember it.
public struct Place: Equatable, Sendable {
    public var surface: Surface
    /// The agent open in the centre; none opens the new-agent page. Each
    /// change is remembered, so the window can go back and forward through
    /// the agents opened, as a browser does through pages.
    public var agent: AgentKey? {
        didSet {
            guard agent != oldValue, !travelling else { return }
            if let oldValue { back = Array((back + [oldValue]).suffix(50)) }
            forward = []
        }
    }
    /// The sidebar lists the settled agents rather than the rest.
    public var settled: Bool
    /// The sidebar shows the agents at work, at its foot.
    public var working: Bool
    /// The host open on the hosts surface, by its id's bytes.
    public var host: [UInt8]?
    /// The provider account open on the usage surface, by its key; none is
    /// the overview.
    public var account: [UInt8]?
    /// The usage glyph's popover shows, beside it.
    public var glancing: Bool
    public var sidebar: Bool
    /// The right-hand tool window, with the open agent's changes and any
    /// file opened from its chat. Each chat has its own, shut until it is
    /// opened there, and as it was left when the chat is opened again.
    public var changes: Bool {
        get { tools.open }
        set { tools.open = newValue }
    }
    /// The tab chosen there.
    public var tool: Tool {
        get { tools.tool }
        set { tools.tool = newValue }
    }
    private var tools: Tools {
        get { agent.flatMap { toolsOf[$0] } ?? Tools() }
        set { if let agent { toolsOf[agent] = newValue } }
    }
    private var toolsOf: [AgentKey: Tools] = [:]

    private struct Tools: Equatable {
        var open = false
        var tool = Tool.review
        /// The tool window was shut until a file opened it, so closing the
        /// file shuts it again.
        var openedByFile = false
    }

    /// Edit ▸ Find asked for the agents' search: the agents sidebar
    /// focuses its field once it shows, and lowers this.
    public var finding = false
    /// The person is moving through the agents list with the arrow keys, so
    /// a chat that opens leaves them there rather than giving them to its
    /// composer. Kept beside `agent` so the chat opened finds both at once:
    /// which view has focus settles some time after it is asked for.
    var browsing = false

    private var back: [AgentKey] = []
    private var forward: [AgentKey] = []
    private var travelling = false

    public init(
        surface: Surface = .agents, agent: AgentKey? = nil, settled: Bool = false, working: Bool = false,
        host: [UInt8]? = nil, account: [UInt8]? = nil, glancing: Bool = false, sidebar: Bool = true,
        changes: Bool = false
    ) {
        self.surface = surface
        self.agent = agent
        self.settled = settled
        self.working = working
        self.host = host
        self.account = account
        self.glancing = glancing
        self.sidebar = sidebar
        if changes { self.changes = true }
    }

    /// Whether the tool window shows, for an open agent that is a provider
    /// subagent (`native`) or not and has a `file` open or not. A provider
    /// subagent has no folder of its own and so no changes: with no file
    /// open the window stays shut on one.
    public func showsTools(native: Bool, file: Bool) -> Bool {
        changes && surface == .agents && agent != nil && (!native || file)
    }

    /// The tool shown of those the open agent has.
    public func shownTool(native: Bool, file: Bool) -> Tool {
        file && (native || tool == .file) ? .file : .review
    }

    public mutating func showReview() {
        tool = .review
        changes = true
        tools.openedByFile = false
    }

    public mutating func showFile() {
        if !changes { tools.openedByFile = true }
        tool = .file
        changes = true
    }

    public mutating func closedFile() {
        tool = .review
        if tools.openedByFile { changes = false }
        tools.openedByFile = false
    }

    /// Hides the sidebar when it `shown`, else shows it: a sidebar the
    /// window's width set aside for the tools comes back in their place.
    public mutating func toggleSidebar(shown: Bool) {
        if shown {
            sidebar = false
        } else {
            if sidebar { changes = false }
            sidebar = true
        }
    }

    /// Whether Back would open anything: an agent opened before this one
    /// that `exists` still finds, not one deleted since or another
    /// profile's.
    public func canGoBack(where exists: (AgentKey) -> Bool) -> Bool { back.contains(where: exists) }
    public func canGoForward(where exists: (AgentKey) -> Bool) -> Bool { forward.contains(where: exists) }

    /// Forgets the agents opened and how each was left, as another
    /// profile's window starts with none to go back to.
    public mutating func forgetHistory() {
        toolsOf = [:]
        back = []
        forward = []
    }

    /// Opens the agent opened before this one, passing over any that
    /// `exists` no longer finds.
    public mutating func goBack(where exists: (AgentKey) -> Bool) {
        while let to = back.popLast() {
            guard exists(to) else { continue }
            if let agent { forward.append(agent) }
            travel(to)
            return
        }
    }

    public mutating func goForward(where exists: (AgentKey) -> Bool) {
        while let to = forward.popLast() {
            guard exists(to) else { continue }
            if let agent { back.append(agent) }
            travel(to)
            return
        }
    }

    private mutating func travel(_ to: AgentKey) {
        travelling = true
        surface = .agents
        agent = to
        travelling = false
    }
}
