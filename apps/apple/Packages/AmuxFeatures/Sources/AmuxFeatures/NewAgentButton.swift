import AmuxDesign
import AmuxWords
import SwiftUI

/// New Agent, on glass of its own at the tab bar's trailing end: level with
/// the bar, as tall as it, and as far from the screen's edge.
public struct NewAgentButton: View {
    @Environment(\.design) private var design
    private let action: @MainActor () -> Void

    /// The system's tab bar as iOS lays it out, which it offers no way to ask.
    private static let height: CGFloat = 62
    private static let margin: CGFloat = 21

    public init(action: @escaping @MainActor () -> Void) {
        self.action = action
    }

    public var body: some View {
        ZStack(alignment: .bottomTrailing) {
            Color.clear.allowsHitTesting(false)
            Button(action: action) {
                Icon(.plus, size: 26, fixed: true)
                    .foregroundStyle(design.ink.color)
                    .frame(width: Self.height, height: Self.height)
                    .contentShape(.circle)
            }
            .buttonStyle(.plain)
            .glassEffect(.regular.interactive(), in: .circle)
            .accessibilityLabel("New Agent")
            .accessibilityShowsLargeContentViewer { Label("New Agent", icon: .plus) }
            .identified("home.newAgent", label: "New Agent")
            .padding(Self.margin)
        }
        // The keyboard's edge too: it covers the button, as it covers the bar.
        .ignoresSafeArea()
    }
}
