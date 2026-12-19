import CoreGraphics

/// How the windows share a frame too narrow for all three columns at their
/// widths: the tool window gives way to its narrowest first, then the
/// sidebar to its own, then the sidebar steps aside, so the chat never
/// drops below a readable width.
struct ColumnLayout: Equatable {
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
    public static func least(tools: Bool) -> CGSize {
        CGSize(
            width: Metrics.rail + ColumnLayout.centre + (tools ? ColumnLayout.narrowestInspector : 0) + Metrics.gap,
            height: 560)
    }

    /// The window's size the first time it opens.
    public static let first = CGSize(width: 1280, height: 820)
}
