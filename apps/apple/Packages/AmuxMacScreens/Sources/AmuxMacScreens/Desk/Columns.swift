import AmuxValues
import AmuxWords
import SwiftUI

/// One line across the top of the centre, about something that happened.
struct Notice: View {
    let text: String
    let symbol: AmuxIcon
    let tint: Color
    var dismiss: (@MainActor () -> Void)?

    var body: some View {
        HStack(spacing: 8) {
            Icon(symbol, size: 14).foregroundStyle(tint)
            Text(text).foregroundStyle(Palette.textSecondary).textSelection(.enabled)
            Spacer()
            if let dismiss {
                BarButton(symbol: .x, help: "Dismiss", size: 12) { dismiss() }
            }
        }
        .font(.ui(.body))
        .padding(.horizontal, 16)
        .padding(.vertical, 8)
        .background(Palette.hover)
    }
}

/// Its content at the width it asks for, up to `width`.
struct AtMost: Layout {
    let width: CGFloat

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let offered = ProposedViewSize(width: min(proposal.width ?? width, width), height: proposal.height)
        return subviews.first?.sizeThatFits(offered) ?? .zero
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        subviews.first?.place(
            at: CGPoint(x: bounds.minX, y: bounds.midY), anchor: .leading, proposal: ProposedViewSize(bounds.size))
    }
}

/// A column at the window's `edge` stands still while the chat's edge slides
/// off it, or back over it, so the two never show through each other.
struct Uncovered: Transition {
    let edge: HorizontalEdge

    /// Under Reduce Motion SwiftUI otherwise fades the column in place,
    /// over a chat that is still there.
    static let properties = TransitionProperties(hasMotion: false)

    func body(content: Content, phase: TransitionPhase) -> some View {
        content.clipShape(Strip(shown: phase.isIdentity ? 1 : 0, edge: edge))
    }

    /// The share of the column against its edge of the window.
    struct Strip: Shape {
        var shown: CGFloat
        let edge: HorizontalEdge

        var animatableData: CGFloat {
            get { shown }
            set { shown = newValue }
        }

        func path(in rect: CGRect) -> Path {
            // At rest the handle that resizes the column reaches past it.
            guard shown < 1 else { return Path(rect.insetBy(dx: -8, dy: 0)) }
            let width = rect.width * max(0, shown)
            return Path(CGRect(
                x: edge == .leading ? rect.minX : rect.maxX - width, y: rect.minY, width: width, height: rect.height))
        }
    }
}

/// The tool column's hairline and what is past it. The title row and the
/// window under it each draw theirs with this, so the short divider between
/// the toolbars stands on the long one between the chat and the tools at
/// any width.
struct ToolColumn<Edge: View, Content: View>: View {
    let layout: ColumnLayout
    @ViewBuilder let edge: Edge
    @ViewBuilder let content: Content

    var body: some View {
        HStack(spacing: 0) {
            edge.frame(width: 1)
            content.frame(width: layout.inspector - 1)
        }
    }
}

/// How the windows share a frame too narrow for all three columns at their
/// widths: the tool window gives way to its narrowest first, then the
/// sidebar to its own, then the sidebar steps aside, so the chat never
/// drops below a readable width. The window's least width fits the rail,
/// the chat, and the narrowest tool window while it is open
/// (`MainWindowSize.least`).
/// A `wide` tool window has the chat's room too, and the sidebar stays
/// beside it wherever both fit.
/// `width` is the frame's room past the rail and the right-hand gap; the
/// sidebar's and the tool column's widths include their hairlines.
struct ColumnLayout {
    static let centre: CGFloat = 380
    static let narrowestSidebar = Metrics.sidebarRange.lowerBound + 1
    static let narrowestInspector = Metrics.inspectorRange.lowerBound + 1

    let showsSidebar: Bool
    let sidebar: CGFloat
    let inspector: CGFloat
    /// The tool window hides the chat.
    let wide: Bool

    init(width: CGFloat, sidebar: CGFloat, inspector: CGFloat, wide: Bool = false) {
        self.wide = wide && inspector > 0
        let centre = self.wide ? 0 : Self.centre
        let least = inspector > 0 ? Self.narrowestInspector : 0
        showsSidebar = sidebar > 0 && Self.narrowestSidebar + centre + least <= width
        self.sidebar = showsSidebar ? max(Self.narrowestSidebar, min(sidebar, width - centre - least)) : 0
        let room = width - self.sidebar - centre
        self.inspector = inspector > 0 ? max(least, self.wide ? room : min(inspector, room)) : 0
    }
}

/// The smallest the main window goes.
public enum MainWindowSize {
    /// Wide enough for the rail and a readable chat, and the narrowest tool
    /// window beside it while it is open; tall enough for setting up's
    /// screens. Without the tools it fits half a 13-inch screen.
    public static func least(tools: Bool) -> CGSize {
        CGSize(
            width: Metrics.rail + ColumnLayout.centre + (tools ? ColumnLayout.narrowestInspector : 0) + Metrics.gap,
            height: 560)
    }

    /// The window's size the first time it opens.
    public static let first = CGSize(width: 1280, height: 820)
}
