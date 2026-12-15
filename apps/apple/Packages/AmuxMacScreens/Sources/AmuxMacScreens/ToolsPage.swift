import AmuxAppCore
import AmuxValues
import AmuxWords
import SwiftUI

/// The tools the open agent has, each opening in a tab: what a tab for
/// choosing shows. Each says what it is for, not what goes on in it, which
/// its tab and the chat's card say; one that can't be opened stays listed
/// and says why. Terminal opens the one used last or a new one, and holds a
/// row for each of the workspace's terminals no tab shows.
public struct ToolsPage: View {
    let tools: ToolsView
    /// The workspace's terminals, once its device has said.
    let terminals: TerminalsView?
    /// The device the agent runs on, as it is called.
    let device: String
    @Environment(\.desk) private var desk

    public init(tools: ToolsView, terminals: TerminalsView?, device: String) {
        self.tools = tools
        self.terminals = terminals
        self.device = device
    }

    public var body: some View {
        ScrollView {
            rows
                .frame(maxWidth: 360)
                .padding(24)
                .frame(maxWidth: .infinity)
        }
        .defaultScrollAnchor(.center, for: .alignment)
        .scrollBounceBehavior(.basedOnSize)
        .background(Palette.content)
    }

    private var rows: some View {
        VStack(spacing: 8) {
            if tools.review.shown {
                ToolRow(symbol: .review, title: "Review", detail: "The agent’s changes", open: open(tools.review))
            }
            if tools.files.shown {
                ToolRow(symbol: .folder, title: FilesWords.files, detail: "The agent’s folder", open: open(tools.files))
            }
            let terminal = terminals?.open ?? .hidden
            ToolRow(
                symbol: .terminal, title: "Terminal", detail: Self.terminalDetail(terminal),
                open: open(terminal),
                terminals: untabbed)
            ToolRow(
                symbol: .globe, title: "Browser",
                detail: tools.previews.ready == nil
                    ? "Needs Workspaces and Tunnels, under Experiments in the settings of the agent’s device"
                    : "Pages running on \(device)",
                open: open(tools.previews))
        }
    }

    private func open(_ offer: DeskOffer) -> (@MainActor () -> Void)? {
        guard offer.ready != nil else { return nil }
        return { desk.press(offer) }
    }

    private func open(_ offer: Offer) -> (@MainActor () -> Void)? {
        guard offer.ready != nil else { return nil }
        return { desk.press(offer) }
    }

    /// The shells of the workspace that no tab of this window shows: left
    /// running by a tab closed, or opened from another device or agent.
    private var untabbed: [AmuxAppCore.TerminalItem] {
        guard let terminals else { return [] }
        let tabbed = Set(terminals.tabs.compactMap { $0.shell?.id })
        return terminals.shells.filter { !tabbed.contains($0.id) }
    }

    static func terminalDetail(_ offer: Offer) -> String {
        switch offer {
        case .disabled(.noTerminals): "Needs Terminals, under Experiments in the settings of the agent’s device"
        case .disabled(.outOfReach): "The agent’s device can’t be reached"
        default: "A shell in the agent’s folder"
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
    var terminals: [AmuxAppCore.TerminalItem] = []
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
                    OpenTerminalRow(terminal: terminal, inset: Self.inset)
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
    let terminal: AmuxAppCore.TerminalItem
    let inset: CGFloat
    @Environment(\.desk) private var desk
    @State private var hovering = false

    var body: some View {
        Button { desk.press(terminal.show) } label: {
            HStack(spacing: 8) {
                Text(terminal.name)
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
