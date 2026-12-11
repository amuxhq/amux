import AmuxValues
import AppKit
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
    /// Closes the terminal's tab, ending one left idle at its prompt.
    public var closeTerminal: @MainActor () -> Void
    /// Opens a web link from the chat: in a browser tab when it means the
    /// agent's machine and the agent can be previewed, else in the
    /// system's browser.
    public var openWeb: @MainActor (URL) -> Void
    /// Opens any link in a browser tab as it is written, its host sent to
    /// the agent's device: for developers' own names for their machine.
    public var openAsPreview: @MainActor (URL) -> Void
    public var closeBrowser: @MainActor (UUID) -> Void
    /// The device the agent's links preview on, when they can.
    public var previewDevice: @MainActor () -> String?

    public init(
        openChanges: @escaping @MainActor () -> Void = {}, openAgent: @escaping @MainActor (AgentKey) -> Void = { _ in },
        openFile: @escaping @MainActor (FileLink) -> Void = { _ in }, closeFile: @escaping @MainActor () -> Void = {},
        closeTerminal: @escaping @MainActor () -> Void = {},
        openWeb: @escaping @MainActor (URL) -> Void = { NSWorkspace.shared.open($0) },
        openAsPreview: @escaping @MainActor (URL) -> Void = { _ in },
        closeBrowser: @escaping @MainActor (UUID) -> Void = { _ in },
        previewDevice: @escaping @MainActor () -> String? = { nil }
    ) {
        self.openChanges = openChanges
        self.openAgent = openAgent
        self.openFile = openFile
        self.closeFile = closeFile
        self.closeTerminal = closeTerminal
        self.openWeb = openWeb
        self.openAsPreview = openAsPreview
        self.closeBrowser = closeBrowser
        self.previewDevice = previewDevice
    }
}

/// What the window's bars show of the open agent beyond its row: its
/// changes, its relatives, and what can be done about it from around its
/// chat.
public struct OpenAgentBar {
    public var changes: ChangeTotals?
    public var family: FamilyHeader?
    /// The name of the file open in the File tab; nil when none is.
    public var file: String?
    /// The workspace's terminals, once its device has said whether it
    /// offers them.
    public var terminals: TerminalListView?
    /// The terminal on screen, for its tab.
    public var terminal: TerminalItem?
    /// The device the agent's pages are previewed on, when they can be.
    public var previewDevice: String?
    /// What each browser tab is called: its page's title, else its address.
    public var browserTitles: [UUID: String]
    public var actions: AgentActions

    public init(
        changes: ChangeTotals? = nil, family: FamilyHeader? = nil, file: String? = nil,
        terminals: TerminalListView? = nil, terminal: TerminalItem? = nil,
        previewDevice: String? = nil, browserTitles: [UUID: String] = [:], actions: AgentActions = AgentActions()
    ) {
        self.changes = changes
        self.family = family
        self.file = file
        self.terminals = terminals
        self.terminal = terminal
        self.previewDevice = previewDevice
        self.browserTitles = browserTitles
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

    private func name(_ card: FleetCard) -> String { card.name.isEmpty ? String(localized: "New agent") : card.name }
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
