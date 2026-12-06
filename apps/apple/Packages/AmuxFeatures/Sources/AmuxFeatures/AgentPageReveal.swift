import AmuxDesign
import SwiftUI
import UIKit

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

/// A screen edge a finger swipes in from: the right one brings the agent's
/// page over the chat, the left one takes it away again, as every pushed
/// page's way back does. The system's own edge recognizer: it wins over the
/// feed's scroll at the edge only, so a swipe anywhere else still scrolls
/// or selects.
struct EdgeSwipe: UIGestureRecognizerRepresentable {
    let edge: UIRectEdge
    /// The finger's travel inward, in points, as it moves.
    let moved: (CGFloat) -> Void
    /// The finger lifted, with its travel and its speed inward, in points
    /// a second.
    let ended: (CGFloat, CGFloat) -> Void

    func makeUIGestureRecognizer(context: Context) -> UIScreenEdgePanGestureRecognizer {
        let recognizer = UIScreenEdgePanGestureRecognizer()
        recognizer.edges = edge
        return recognizer
    }

    /// The edge follows the page: the right one while it is shut, the left
    /// one once it is open.
    func updateUIGestureRecognizer(_ recognizer: UIScreenEdgePanGestureRecognizer, context: Context) {
        recognizer.edges = edge
    }

    func handleUIGestureRecognizerAction(_ recognizer: UIScreenEdgePanGestureRecognizer, context: Context) {
        let inward: CGFloat = edge == .right ? -1 : 1
        let travel = inward * recognizer.translation(in: recognizer.view).x
        switch recognizer.state {
        case .began, .changed:
            moved(travel)
        case .ended:
            ended(travel, inward * recognizer.velocity(in: recognizer.view).x)
        case .cancelled, .failed:
            ended(0, 0)
        default:
            break
        }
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
            .accessibilityLabel(String(localized: "Agent info"))
            .accessibilityAddTraits(.isButton)
            .accessibilityAction { open() }
            .identified("chat.grip", label: String(localized: "Agent info"), value: running ? "running" : "changed")
    }
}
