import AmuxValues
import AmuxWords
import SwiftUI

/// The tools the open agent has, each opening in a tab: what the tool
/// window shows with no tabs, and in a new one. Each says what it is for,
/// not what goes on in it, which its tab and the chat's card say; one that
/// can't be opened stays listed and says why.
public struct ToolsPage: View {
    /// Whether the agent has a folder of its own to review.
    let reviews: Bool
    /// The workspace's terminals; nil until its device has said whether it
    /// offers them.
    let terminals: TerminalListView?
    /// The device pages open on; nil when the agent cannot be previewed.
    let device: String?
    let openReview: @MainActor () -> Void
    let openTerminal: @MainActor () -> Void
    let openBrowser: @MainActor () -> Void

    public init(
        reviews: Bool, terminals: TerminalListView?, device: String?,
        openReview: @escaping @MainActor () -> Void, openTerminal: @escaping @MainActor () -> Void,
        openBrowser: @escaping @MainActor () -> Void
    ) {
        self.reviews = reviews
        self.terminals = terminals
        self.device = device
        self.openReview = openReview
        self.openTerminal = openTerminal
        self.openBrowser = openBrowser
    }

    public var body: some View {
        VStack(spacing: 8) {
            if reviews {
                ToolRow(symbol: .review, title: "Review", detail: "The agent’s changes", open: openReview)
            }
            ToolRow(
                symbol: .terminal, title: "Terminal",
                detail: terminals?.offered == false
                    ? "Needs Terminals, under Experiments in the settings of the agent’s device"
                    : "A shell in the agent’s folder",
                open: terminals?.offered == true ? openTerminal : nil)
            ToolRow(
                symbol: .globe, title: "Browser",
                detail: device.map { "Pages running on \($0)" }
                    ?? "Needs Workspaces and Tunnels, under Experiments in the settings of the agent’s device",
                open: device == nil ? nil : openBrowser)
        }
        .frame(maxWidth: 360)
        .padding(24)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(Palette.content)
    }
}

/// One tool: its mark, and its name over what it is for.
private struct ToolRow: View {
    let symbol: AmuxIcon
    let title: String
    let detail: String
    /// Nil for a tool that can't be opened now.
    let open: (@MainActor () -> Void)?
    @State private var hovering = false

    var body: some View {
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
            .background(shape.fill(Palette.card))
            .overlay(shape.fill(hovering && open != nil ? Palette.hover : .clear))
            .overlay(shape.strokeBorder(Palette.edge, lineWidth: 0.5))
            .contentShape(shape)
        }
        .buttonStyle(.plain)
        .disabled(open == nil)
        .onHover { hovering = $0 }
    }

    private var shape: RoundedRectangle { RoundedRectangle(cornerRadius: Radius.card, style: .continuous) }
}
