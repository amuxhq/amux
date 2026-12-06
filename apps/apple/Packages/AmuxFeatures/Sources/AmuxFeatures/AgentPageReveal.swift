import AmuxDesign
import SwiftUI

/// How far the agent's page has come in over the chat, from the right: none
/// while the chat is all there is, the screen's width once the page is open,
/// and the finger's place between while a swipe or the grip drags it. It
/// settles open past halfway, or on a quick flick inward, and shut otherwise.
struct PageReveal: Equatable {
    /// The page's width covered, while a finger holds it; nil at rest.
    var dragged: CGFloat?
    var open = false

    func shown(of width: CGFloat) -> CGFloat {
        dragged.map { min(max($0, 0), width) } ?? (open ? width : 0)
    }

    /// Where a drag ends, given how much of the page shows and the
    /// finger's speed inward (toward the left): open past halfway, or
    /// flung far enough either way.
    static func settles(open shown: CGFloat, width: CGFloat, velocity: CGFloat) -> Bool {
        if velocity > 600 { return true }
        if velocity < -600 { return false }
        return shown > width / 2
    }
}

/// A tab on the chat's right edge that says the agent's page holds
/// something live (work running, or changes), and is its handle: a tap opens
/// the page, a drag brings it in under the finger. It sits against the edge
/// the page comes from, its chevron pointing the way the page moves. One
/// look whatever the page holds: what is at work is no reason on its own to
/// open the page. Still, never pulsing: it is there to be found, not to
/// call.
struct PageGrip: View {
    @Environment(\.design) private var design
    let open: () -> Void
    let dragged: (CGFloat) -> Void
    let released: (CGFloat, CGFloat) -> Void
    @State private var pressed = false

    static let width: CGFloat = 14
    static let height: CGFloat = 44
    /// The target around the tab: narrow, so it never sits over text.
    static let target = CGSize(width: 24, height: 76)

    var body: some View {
        let shape = UnevenRoundedRectangle(
            topLeadingRadius: 8, bottomLeadingRadius: 8, bottomTrailingRadius: 0, topTrailingRadius: 0,
            style: .continuous)
        let accent = design.accent.color
        shape
            // Lit from above: the accent a step lighter at the top.
            .fill(LinearGradient(colors: [accent.mix(with: .white, by: 0.22), accent], startPoint: .top, endPoint: .bottom))
            // A light along the top edge and a shade under it, so the tab
            // stands a little off the chat rather than printed on it.
            .overlay(
                shape.strokeBorder(
                    LinearGradient(colors: [.white.opacity(0.35), .clear], startPoint: .top, endPoint: .bottom),
                    lineWidth: 0.75)
            )
            .overlay {
                Image(systemName: "chevron.compact.left")
                    .font(.system(size: 11, weight: .bold))
                    .foregroundStyle(.white)
                    .offset(x: 0.5)
            }
            .shadow(color: accent.opacity(0.35), radius: 4, x: -1, y: 1)
            .frame(width: pressed ? Self.width + 4 : Self.width, height: Self.height)
            .frame(width: Self.target.width, height: Self.target.height, alignment: .trailing)
            .contentShape(Rectangle())
            .animation(.snappy(duration: 0.18), value: pressed)
            .onTapGesture(perform: open)
            .gesture(
                DragGesture(minimumDistance: 4)
                    .onChanged {
                        pressed = true
                        dragged(-$0.translation.width)
                    }
                    .onEnded {
                        pressed = false
                        released(-$0.translation.width, -$0.velocity.width)
                    }
            )
            .accessibilityElement()
            .accessibilityLabel(String(localized: "Agent Info"))
            .accessibilityAddTraits(.isButton)
            .accessibilityAction { open() }
            .identified("chat.grip", label: String(localized: "Agent Info"), value: "shown")
    }
}
