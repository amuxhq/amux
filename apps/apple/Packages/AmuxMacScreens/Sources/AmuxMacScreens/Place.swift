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

/// A tab in the tool window.
public enum Tool: Hashable, Sendable {
    case review
    /// The agent's files, by the tab's id; the chat holds what it shows.
    case files(UUID)
    /// A terminal, by its tab's id; the chat holds which one it shows.
    case terminal(UUID)
    /// A browser tab, by its id; the app holds its page.
    case browser(UUID)
    /// The tools to open one from, as the tool window shows with no tabs.
    case newTab

    public var isTerminal: Bool {
        if case .terminal = self { true } else { false }
    }

    public var isFiles: Bool {
        if case .files = self { true } else { false }
    }
}

/// Where the window is: the surface, what is open on it, and which panes
/// show. One value, so the storybook can put the window anywhere and the
/// app can remember it.
public struct Place: Equatable, Sendable {
    public var surface: Surface
    /// The agent open in the centre; none opens the New Agent page. Each
    /// change is remembered, so the window can go back and forward through
    /// the agents opened and the page, as a browser does through its own.
    public var agent: AgentKey? {
        didSet {
            if agent != oldValue { findingFile = false }
            guard agent != oldValue, !travelling else { return }
            back = Array((back + [oldValue]).suffix(50))
            forward = []
        }
    }
    /// The sidebar lists the settled agents rather than the rest.
    public var settled: Bool
    /// The person folded the agents at work, at the sidebar's foot, or
    /// unfolded them while a card there wanted their room.
    public var workingFlipped = false
    /// The host open on the hosts surface, by its id's bytes.
    public var host: [UInt8]? { didSet { if host != oldValue { browsingFiles = false } } }
    /// That device's files show in place of its page.
    public var browsingFiles = false
    /// The devices put out of sight are listed, at the sidebar's foot.
    public var showsIgnored = false
    /// The provider account open on the usage surface, by its key; none is
    /// the overview.
    public var account: [UInt8]?
    /// The usage button's popover shows, beside it.
    public var glancing: Bool
    public var sidebar: Bool
    /// The right-hand tool window is open. Each chat has its own, shut
    /// until it is opened there, and as it was left when the chat is opened
    /// again.
    public var toolsOpen: Bool {
        get { tools.open }
        set { tools.open = newValue }
    }
    /// The tool window has the chat's room as well as its own, the chat
    /// hidden until it ends: each chat's, and over once the tool window
    /// shuts.
    public var toolsWide: Bool {
        get { tools.wide }
        set { tools.wide = newValue && tools.open }
    }
    /// The tabs there, in the order they opened. None shows the tools to
    /// open one from.
    public var tabs: [Tool] { tools.tabs }
    /// The tab showing; nil with none open.
    public var tab: Tool? { tools.tab }

    private var tools: Tools {
        get { agent.flatMap { toolsOf[$0] } ?? Tools() }
        set { if let agent { toolsOf[agent] = newValue } }
    }
    private var toolsOf: [AgentKey: Tools] = [:]

    private struct Tools: Equatable {
        var open = false { didSet { if !open { wide = false } } }
        var wide = false
        var tabs: [Tool] = []
        /// One of `tabs`, while there are any.
        var tab: Tool?
    }

    /// The person asked for the terminal, so it takes the keyboard once it
    /// shows, and lowers this.
    public var focusingTerminal = false

    /// Go to File shows over the window, finding one of the open agent's.
    public var findingFile = false

    /// Edit ▸ Find asked for the agents' search: the agents sidebar
    /// focuses its field once it shows, and lowers this.
    public var finding = false
    /// The person is moving through the agents list with the arrow keys, so
    /// a chat that opens leaves them there rather than giving them to its
    /// composer. Kept beside `agent` so the chat opened finds both at once:
    /// which view has focus settles some time after it is asked for.
    var browsing = false

    /// The places opened before and after this one; nil is the New Agent
    /// page.
    private var back: [AgentKey?] = []
    private var forward: [AgentKey?] = []
    private var travelling = false

    public init(
        surface: Surface = .agents, agent: AgentKey? = nil, settled: Bool = false,
        host: [UInt8]? = nil, account: [UInt8]? = nil, glancing: Bool = false, sidebar: Bool = true,
        tool: Tool? = nil
    ) {
        self.surface = surface
        self.agent = agent
        self.settled = settled
        self.host = host
        self.account = account
        self.glancing = glancing
        self.sidebar = sidebar
        if let tool { show(tool) }
    }

    /// Whether the tool window shows.
    public var showsTools: Bool { toolsOpen && surface == .agents && agent != nil }

    /// Whether the open agent has tools to show. A provider subagent
    /// (`native`) has no folder of its own to review, so it has them once
    /// it can be previewed, its workspace has terminals to open, or a file
    /// was opened from its chat.
    public func offersTools(native: Bool, previews: Bool, terminals: Bool) -> Bool {
        surface == .agents && agent != nil && (!native || previews || terminals || !tabs.isEmpty)
    }

    /// Whether the tool window hides the chat.
    public var showsToolsWide: Bool { showsTools && toolsWide }

    /// Whether the tool window shows a terminal.
    public var showsTerminal: Bool { showsTools && tab?.isTerminal == true }

    /// The agents with something open in their tool windows, whichever is
    /// on screen: their tabs stay as they are until they are closed.
    public var withTools: [AgentKey] { toolsOf.filter { $0.value.tabs.contains { $0 != .newTab } }.map(\.key) }

    /// The tabs open for an agent, on screen or not.
    public func tabs(of agent: AgentKey) -> [Tool] { toolsOf[agent]?.tabs ?? [] }

    /// Closes an agent's tool window and every tab in it.
    public mutating func forgetTools(of agent: AgentKey) { toolsOf[agent] = nil }

    /// Opens `tool` in a tab, or shows the tab it has, opening the tool
    /// window if it is shut. A new tab that was showing gives way to it.
    public mutating func show(_ tool: Tool) {
        if !tools.tabs.contains(tool) {
            if tools.tab == .newTab, let at = tools.tabs.firstIndex(of: .newTab) {
                tools.tabs[at] = tool
            } else {
                tools.tabs.append(tool)
            }
        } else if tools.tab == .newTab, tool != .newTab {
            tools.tabs.removeAll { $0 == .newTab }
        }
        tools.tab = tool
        tools.open = true
        focusingTerminal = tool.isTerminal
    }

    /// Shows one of the tabs open, leaving the others as they are.
    public mutating func select(_ tab: Tool) {
        guard tools.tabs.contains(tab) else { return }
        tools.tab = tab
        focusingTerminal = tab.isTerminal
    }

    /// Closes a tab; the one after it shows in its place, else the one
    /// before. The last to close shuts the tool window.
    public mutating func close(_ tab: Tool) {
        guard let at = tools.tabs.firstIndex(of: tab) else { return }
        tools.tabs.remove(at: at)
        if tools.tab == tab {
            tools.tab = tools.tabs.isEmpty ? nil : tools.tabs[min(at, tools.tabs.count - 1)]
        }
        if tools.tabs.isEmpty { tools.open = false }
    }

    /// Hides the sidebar when it `shown`, else shows it: a sidebar the
    /// window's width set aside for the tools comes back in their place.
    public mutating func toggleSidebar(shown: Bool) {
        if shown {
            sidebar = false
        } else {
            if sidebar { toolsOpen = false }
            sidebar = true
        }
    }

    /// Whether Back would open anything: the New Agent page, or an agent
    /// opened before this one that `exists` still finds, not one deleted
    /// since or another profile's.
    public func canGoBack(where exists: (AgentKey) -> Bool) -> Bool { back.contains { opens($0, exists) } }
    public func canGoForward(where exists: (AgentKey) -> Bool) -> Bool { forward.contains { opens($0, exists) } }

    /// Whether going to `to` would show anything else than is on screen:
    /// with the agents between them deleted, one place can stand twice in a
    /// row.
    private func opens(_ to: AgentKey?, _ exists: (AgentKey) -> Bool) -> Bool {
        to != agent && to.map(exists) ?? true
    }

    /// Forgets the agents opened and how each was left, as another
    /// profile's window starts with none to go back to.
    public mutating func forgetHistory() {
        toolsOf = [:]
        back = []
        forward = []
    }

    /// Opens what was open before this, passing over any agent that
    /// `exists` no longer finds.
    public mutating func goBack(where exists: (AgentKey) -> Bool) {
        while let to = back.popLast() {
            guard opens(to, exists) else { continue }
            forward.append(agent)
            travel(to)
            return
        }
    }

    public mutating func goForward(where exists: (AgentKey) -> Bool) {
        while let to = forward.popLast() {
            guard opens(to, exists) else { continue }
            back.append(agent)
            travel(to)
            return
        }
    }

    private mutating func travel(_ to: AgentKey?) {
        travelling = true
        surface = .agents
        agent = to
        travelling = false
    }
}
