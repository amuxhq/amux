import AmuxValues
import AmuxWords
import SwiftUI

/// The tools the open agent has, each opening in a tab: what the tool
/// window shows with no tabs, and in a new one. Each says what it is for,
/// not what goes on in it, which its tab and the chat's card say; one that
/// can't be opened stays listed and says why. Terminal starts a new one, and
/// holds a row for each of the workspace's terminals no tab shows.
public struct ToolsPage: View {
    /// Whether the agent has a folder of its own, to review and to look
    /// through.
    let folder: Bool
    /// The workspace's terminals; nil until its device has said whether it
    /// offers them.
    let terminals: TerminalListView?
    /// Those of them no tab shows: left running by a tab closed, or opened
    /// from another device or another agent in the folder.
    let untabbed: [TerminalItem]
    /// The device pages open on; nil when the agent cannot be previewed.
    let device: String?
    let openReview: @MainActor () -> Void
    let openFiles: @MainActor () -> Void
    /// Opens one of those, or with none named a new terminal.
    let openTerminal: @MainActor (String?) -> Void
    let openBrowser: @MainActor () -> Void

    public init(
        folder: Bool, terminals: TerminalListView?, untabbed: [TerminalItem] = [], device: String?,
        openReview: @escaping @MainActor () -> Void, openFiles: @escaping @MainActor () -> Void,
        openTerminal: @escaping @MainActor (String?) -> Void,
        openBrowser: @escaping @MainActor () -> Void
    ) {
        self.folder = folder
        self.terminals = terminals
        self.untabbed = untabbed
        self.device = device
        self.openReview = openReview
        self.openFiles = openFiles
        self.openTerminal = openTerminal
        self.openBrowser = openBrowser
    }

    public var body: some View {
        ScrollView {
            tools
                .frame(maxWidth: 360)
                .padding(24)
                .frame(maxWidth: .infinity)
        }
        .defaultScrollAnchor(.center, for: .alignment)
        .scrollBounceBehavior(.basedOnSize)
        .background(Palette.content)
    }

    private var tools: some View {
        VStack(spacing: 8) {
            if folder {
                ToolRow(symbol: .review, title: "Review", detail: "The agent’s changes", open: openReview)
                ToolRow(symbol: .folder, title: FilesWords.files, detail: "The agent’s folder", open: openFiles)
            }
            ToolRow(
                symbol: .terminal, title: "Terminal",
                detail: terminals?.offered == false
                    ? "Needs Terminals, under Experiments in the settings of the agent’s device"
                    : "A shell in the agent’s folder",
                open: terminals?.offered == true ? { openTerminal(nil) } : nil,
                terminals: untabbed, openTerminal: openTerminal)
            ToolRow(
                symbol: .globe, title: "Browser",
                detail: device.map { "Pages running on \($0)" }
                    ?? "Needs Workspaces and Tunnels, under Experiments in the settings of the agent’s device",
                open: device == nil ? nil : openBrowser)
        }
    }
}

/// One tool: its mark, and its name over what it is for. Terminal has the
/// ones to go back to in rows of their own below that.
private struct ToolRow: View {
    let symbol: AmuxIcon
    let title: String
    let detail: String
    /// Nil for a tool that can't be opened now.
    let open: (@MainActor () -> Void)?
    var terminals: [TerminalItem] = []
    var openTerminal: @MainActor (String) -> Void = { _ in }
    @State private var hovering = false

    /// Where the words start, after the mark.
    private static let inset: CGFloat = 14 + 20 + 12

    var body: some View {
        VStack(spacing: 0) {
            Button { open?() } label: {
                HStack(spacing: 12) {
                    Icon(symbol, size: 18)
                        .foregroundStyle(open == nil ? Palette.textTertiary : Palette.textSecondary)
                        .frame(width: 20)
                    VStack(alignment: .leading, spacing: 2) {
                        Text(title)
                            .font(.ui(.body, weight: .medium))
                            .foregroundStyle(open == nil ? Palette.textSecondary : Palette.text)
                        Text(detail)
                            .font(.ui(.meta))
                            .foregroundStyle(Palette.textSecondary)
                            .multilineTextAlignment(.leading)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                    Spacer(minLength: 8)
                }
                .padding(.horizontal, 14)
                .padding(.vertical, 11)
                .background(hovering && open != nil ? Palette.hover : .clear)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .disabled(open == nil)
            .onHover { hovering = $0 }
            if !terminals.isEmpty {
                Rectangle().fill(Palette.edge).frame(height: 0.5).padding(.leading, Self.inset)
                ForEach(terminals, id: \.id) { terminal in
                    OpenTerminalRow(terminal: terminal, inset: Self.inset) { openTerminal(terminal.id) }
                }
            }
        }
        .background(Palette.card)
        .clipShape(shape)
        .overlay(shape.strokeBorder(Palette.edge, lineWidth: 0.5))
    }

    private var shape: RoundedRectangle { RoundedRectangle(cornerRadius: Radius.card, style: .continuous) }
}

/// A terminal to go back to, on one line: what runs in it, turning as its
/// tab would, or how its last command failed.
private struct OpenTerminalRow: View {
    let terminal: TerminalItem
    let inset: CGFloat
    let open: @MainActor () -> Void
    @State private var hovering = false

    var body: some View {
        Button(action: open) {
            HStack(spacing: 8) {
                Text(TerminalWords.name(terminal))
                    .font(terminal.name == terminal.command ? .mono(.small) : .ui(.meta))
                    .foregroundStyle(Palette.text)
                    .lineLimit(1)
                Spacer(minLength: 8)
                switch ToolTabItem.Standing(terminal) {
                case .working: ProgressView().controlSize(.mini)
                case .failed(let code): Text("exit \(code)").font(.ui(.meta)).foregroundStyle(Palette.failure).fixedSize()
                case .quiet: EmptyView()
                }
            }
            .padding(.leading, inset)
            .padding(.trailing, 14)
            .frame(height: 32)
            .background(hovering ? Palette.hover : .clear)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .onHover { hovering = $0 }
        .help("Show the terminal")
    }
}
