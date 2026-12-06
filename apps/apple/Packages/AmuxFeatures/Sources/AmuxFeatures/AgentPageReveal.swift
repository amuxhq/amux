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

/// A slim pill in the chat's right margin that says the agent's page has
/// something running or changed, and is its handle: a tap opens the page,
/// a drag brings it in under the finger. Still, never pulsing: it is there
/// to be found, not to call.
struct PageGrip: View {
    @Environment(\.design) private var design
    /// Something on the page is at work (a job, a subagent), which tints it.
    let running: Bool
    let open: () -> Void
    let dragged: (CGFloat) -> Void
    let released: (CGFloat, CGFloat) -> Void
    @State private var pressed = false

    static let width: CGFloat = 4
    static let height: CGFloat = 36
    /// The target around the pill: narrow, so it never sits over text.
    static let target = CGSize(width: 22, height: 72)

    var body: some View {
        Capsule()
            .fill((running ? design.accent : design.inkFaint).color.opacity(running ? 0.75 : 0.6))
            .frame(width: Self.width, height: pressed ? Self.height + 12 : Self.height)
            .frame(width: Self.target.width, height: Self.target.height)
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
            .identified("chat.grip", label: String(localized: "Agent Info"), value: running ? "running" : "changed")
    }
}
