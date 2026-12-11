import AmuxValues
import AmuxWords
import SwiftUI

/// What can be done about the open agent from around its chat: the
/// changes pane and its relatives' chats. Its folder and its own
/// interface are opened from the agent's menu (`AgentMenu`).
public struct AgentActions {
    public var openChanges: @MainActor () -> Void
    public var openAgent: @MainActor (AgentKey) -> Void
    /// Opens a file the agent named in the File tab.
    public var openFile: @MainActor (FileLink) -> Void
    public var closeFile: @MainActor () -> Void
    /// Opens the workspace's terminal in the tool window.
    public var openTerminal: @MainActor () -> Void
    /// Closes its tab, ending a terminal left idle at its prompt.
    public var closeTerminal: @MainActor () -> Void

    public init(
        openChanges: @escaping @MainActor () -> Void = {}, openAgent: @escaping @MainActor (AgentKey) -> Void = { _ in },
        openFile: @escaping @MainActor (FileLink) -> Void = { _ in }, closeFile: @escaping @MainActor () -> Void = {},
        openTerminal: @escaping @MainActor () -> Void = {}, closeTerminal: @escaping @MainActor () -> Void = {}
    ) {
        self.openChanges = openChanges
        self.openAgent = openAgent
        self.openFile = openFile
        self.closeFile = closeFile
        self.openTerminal = openTerminal
        self.closeTerminal = closeTerminal
    }
}

/// What the window's bars show of the open agent beyond its row: the
/// branch its folder is on now, its changes, its relatives, and what can
/// be done about it from around its chat.
public struct OpenAgentBar {
    public var branch: String?
    public var changes: ChangeTotals?
    public var family: FamilyHeader?
    /// The name of the file open in the File tab; nil when none is.
    public var file: String?
    /// The workspace's terminals, when its device offers them.
    public var terminals: TerminalListView?
    /// The terminal on screen, for its tab.
    public var terminal: TerminalItem?
    public var actions: AgentActions

    public init(
        branch: String? = nil, changes: ChangeTotals? = nil, family: FamilyHeader? = nil, file: String? = nil,
        terminals: TerminalListView? = nil, terminal: TerminalItem? = nil, actions: AgentActions = AgentActions()
    ) {
        self.branch = branch
        self.changes = changes
        self.family = family
        self.file = file
        self.terminals = terminals
        self.terminal = terminal
        self.actions = actions
    }
}

/// The open agent's parent and children, for the menu on its name: each
/// opens its chat.
struct LineageItems: View {
    let family: FamilyHeader?
    let open: @MainActor (AgentKey) -> Void

    var body: some View {
        if let family, family.parent != nil || !family.children.isEmpty {
            Divider()
            if let parent = family.parent {
                Section("Started by") {
                    Button(name(parent)) { open(parent.agent) }
                }
            }
            if !family.children.isEmpty {
                Section("Agents it started") {
                    ForEach(family.children, id: \.agent) { child in
                        Button("\(name(child)) · \(ChatWords.childState(child))") { open(child.agent) }
                    }
                }
            }
        }
    }

    private func name(_ card: FleetCard) -> String { card.name.isEmpty ? "agent" : card.name }
}

/// "+6 −3", or "No changes".
struct ChangeCounts: View {
    let changes: ChangeTotals?

    var body: some View {
        if let changes, changes.files > 0 {
            HStack(spacing: 4) {
                Text("+\(changes.added)").foregroundStyle(Palette.added)
                Text("−\(changes.removed)").foregroundStyle(Palette.removed)
            }
            .monospacedDigit()
        } else {
            Text("No changes").foregroundStyle(Palette.textTertiary)
        }
    }
}
