import SwiftUI
import UIKit

/// The screen's right edge, which a finger swipes in from to bring the
/// overview over the chat. The system's own edge recognizer: it wins over
/// the feed's scroll at the edge only, so a swipe anywhere else still
/// scrolls or selects.
struct EdgeSwipe: UIGestureRecognizerRepresentable {
    /// Off once the overview is open, with nothing left to bring in.
    let enabled: Bool
    /// The finger's travel inward, in points, as it moves.
    let moved: (CGFloat) -> Void
    /// The finger lifted, with its travel and its speed inward, in points
    /// a second.
    let ended: (CGFloat, CGFloat) -> Void

    func makeUIGestureRecognizer(context: Context) -> UIScreenEdgePanGestureRecognizer {
        let recognizer = UIScreenEdgePanGestureRecognizer()
        recognizer.edges = .right
        recognizer.isEnabled = enabled
        return recognizer
    }

    func updateUIGestureRecognizer(_ recognizer: UIScreenEdgePanGestureRecognizer, context: Context) {
        recognizer.isEnabled = enabled
    }

    func handleUIGestureRecognizerAction(_ recognizer: UIScreenEdgePanGestureRecognizer, context: Context) {
        let travel = -recognizer.translation(in: recognizer.view).x
        switch recognizer.state {
        case .began, .changed:
            moved(travel)
        case .ended:
            ended(travel, -recognizer.velocity(in: recognizer.view).x)
        case .cancelled, .failed:
            ended(0, 0)
        default:
            break
        }
    }
}

/// A finger moving the overview by the overview itself: pulling it in by its
/// tab, or swiping it away from anywhere over it. It is the first to answer
/// such a swipe: the screen's right edge, which the tab sits on, waits for
/// it, and a row the finger started on is let go of. A swipe up or down is
/// the card's own scroll.
struct CardSwipe: UIGestureRecognizerRepresentable {
    enum Direction { case inward, outward }

    let direction: Direction
    /// The finger's travel in that direction, in points, as it moves.
    let moved: (CGFloat) -> Void
    /// The finger lifted, with its travel and its speed in that direction,
    /// in points a second.
    let ended: (CGFloat, CGFloat) -> Void

    private var sign: CGFloat { direction == .inward ? -1 : 1 }

    func makeCoordinator(converter: CoordinateSpaceConverter) -> Coordinator { Coordinator(sign: sign) }

    func makeUIGestureRecognizer(context: Context) -> UIPanGestureRecognizer {
        let recognizer = UIPanGestureRecognizer()
        recognizer.maximumNumberOfTouches = 1
        recognizer.delegate = context.coordinator
        return recognizer
    }

    func handleUIGestureRecognizerAction(_ recognizer: UIPanGestureRecognizer, context: Context) {
        // Measured in the window: what the finger holds moves with it.
        let window = recognizer.view?.window
        let travel = sign * recognizer.translation(in: window).x
        switch recognizer.state {
        case .began, .changed:
            moved(travel)
        case .ended:
            ended(travel, sign * recognizer.velocity(in: window).x)
        case .cancelled, .failed:
            ended(0, 0)
        default:
            break
        }
    }

    final class Coordinator: NSObject, UIGestureRecognizerDelegate {
        private let sign: CGFloat

        init(sign: CGFloat) { self.sign = sign }

        func gestureRecognizerShouldBegin(_ recognizer: UIGestureRecognizer) -> Bool {
            guard let pan = recognizer as? UIPanGestureRecognizer else { return true }
            let velocity = pan.velocity(in: pan.view?.window)
            return sign * velocity.x > abs(velocity.y) * 1.2
        }

        func gestureRecognizer(
            _ recognizer: UIGestureRecognizer, shouldBeRequiredToFailBy other: UIGestureRecognizer
        ) -> Bool {
            other is UIPanGestureRecognizer && !(other.view is UIScrollView)
        }
    }
}

/// Keeps the swipe that leaves a page from answering while this is on it, so
/// a finger from the left edge puts the overview away and not the chat. The
/// system starts that swipe without waiting for a gesture over the page, so
/// it is switched off rather than outranked.
struct BackSwipeHeld: UIViewRepresentable {
    func makeUIView(context: Context) -> Holder { Holder() }

    func updateUIView(_ view: Holder, context: Context) {}

    final class Holder: UIView {
        private var held: [UIGestureRecognizer] = []

        override func didMoveToWindow() {
            super.didMoveToWindow()
            for recognizer in held { recognizer.isEnabled = true }
            held = []
            guard window != nil else { return }
            var responder: UIResponder? = self
            while let next = responder?.next {
                if let stack = next as? UINavigationController {
                    held += [stack.interactivePopGestureRecognizer, stack.interactiveContentPopGestureRecognizer]
                        .compactMap { $0 }.filter(\.isEnabled)
                }
                responder = next
            }
            for recognizer in held { recognizer.isEnabled = false }
        }
    }
}
