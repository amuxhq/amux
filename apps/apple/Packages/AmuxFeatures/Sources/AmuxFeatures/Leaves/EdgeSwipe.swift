import SwiftUI
import UIKit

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
