#if os(iOS)
import SwiftUI
import UIKit
import XCTest

@testable import AmuxMirror

/// What a person sees of the stack: the pages asked for are the ones on it,
/// and going back says so.
@MainActor
final class CoreStackTests: XCTestCase {
    @Observable
    final class Place {
        var tab = "agents"
        var path: [String] = []
        /// The pages drawn in the environment around the stack.
        var surrounded: Set<String> = []
        /// How often the path was written.
        var writes = 0
    }

    private struct Page: View {
        @Environment(\.lineLimit) private var lines
        let name: String
        let place: Place

        var body: some View {
            Text(name).onAppear { if lines == 7 { place.surrounded.insert(name) } }
        }
    }

    private struct Host: View {
        let place: Place

        private var path: Binding<[String]> {
            Binding {
                place.path
            } set: {
                place.path = $0
                place.writes += 1
            }
        }

        var body: some View {
            CoreStack(
                place: place.tab, title: place.tab, path: path, root: Text("tabs"),
                content: { Page(name: $0, place: place) }
            )
            .lineLimit(7)
        }
    }

    private let place = Place()
    private var window: UIWindow!

    override func setUp() async throws {
        window = UIWindow(frame: CGRect(x: 0, y: 0, width: 402, height: 874))
        window.rootViewController = UIHostingController(rootView: Host(place: place))
        window.isHidden = false
        try await until { self.stack?.viewControllers.count == 1 }
    }

    override func tearDown() async throws {
        window.isHidden = true
        window = nil
    }

    private var stack: UINavigationController? {
        func find(_ controller: UIViewController?) -> UINavigationController? {
            guard let controller else { return nil }
            if let stack = controller as? UINavigationController { return stack }
            return controller.children.lazy.compactMap(find).first
        }
        return find(window.rootViewController)
    }

    private func until(_ holds: @escaping @MainActor () -> Bool, line: UInt = #line) async throws {
        for _ in 0..<500 {
            if holds() { return }
            try await Task.sleep(for: .milliseconds(10))
        }
        XCTFail("never came to hold", line: line)
    }

    /// The stack has come to rest on `count` pages over the tabs.
    private func rests(on count: Int, line: UInt = #line) async throws {
        try await until({
            self.stack?.viewControllers.count == count + 1 && self.stack?.transitionCoordinator == nil
        }, line: line)
    }

    /// The title bar of the page on top.
    private var bar: UINavigationController? {
        stack?.topViewController?.children.first as? UINavigationController
    }

    func testAPageBringsItsOwnTitleBar() async throws {
        place.path = ["chat"]
        try await rests(on: 1)
        XCTAssertEqual(stack?.navigationBar.isHidden, true)
        XCTAssertEqual(bar?.navigationBar.isHidden, false)
    }

    func testTheBackButtonIsNamedAfterTheTabOnScreen() async throws {
        place.tab = "hosts"
        place.path = ["laptop"]
        try await rests(on: 1)
        XCTAssertEqual(bar?.navigationBar.backItem?.title, "hosts")
    }

    func testAPagesBackButtonLeavesThePage() async throws {
        place.path = ["chat", "changes"]
        try await rests(on: 2)
        bar?.popViewController(animated: true)
        try await rests(on: 1)
        XCTAssertEqual(place.path, ["chat"])
    }

    func testGoingBackIsWrittenToThePath() async throws {
        place.path = ["chat", "changes"]
        try await rests(on: 2)
        stack?.popViewController(animated: true)
        try await until { self.place.path == ["chat"] }
        stack?.popToRootViewController(animated: false)
        try await until { self.place.path == [] }
    }

    func testAPageAskedForWhileAnotherArrivesFollowsIt() async throws {
        place.path = ["chat"]
        try await until { self.stack?.transitionCoordinator != nil }
        place.path = ["chat", "changes"]
        try await rests(on: 2)
        XCTAssertEqual(place.path, ["chat", "changes"])
    }

    func testAPageStaysTheSameOneUnderAnother() async throws {
        place.path = ["chat"]
        try await rests(on: 1)
        let chat = stack?.topViewController
        place.path = ["chat", "changes"]
        try await rests(on: 2)
        place.path = ["chat"]
        try await rests(on: 1)
        XCTAssertIdentical(stack?.topViewController, chat)
    }

    func testAnotherTabsPagesReplaceTheseAtOnce() async throws {
        place.path = ["chat"]
        try await rests(on: 1)
        place.tab = "hosts"
        place.path = ["laptop", "pairing"]
        try await until { self.stack?.viewControllers.count == 3 }
        XCTAssertNil(stack?.transitionCoordinator)
        XCTAssertEqual(place.path, ["laptop", "pairing"])
    }

    func testAPageHasTheEnvironmentAroundTheStack() async throws {
        place.path = ["chat"]
        try await until { self.place.surrounded == ["chat"] }
    }

    /// A finger on the stack: a pop UIKit runs as far as the test says,
    /// asked for in place of the gesture's own.
    private final class Finger: NSObject, UINavigationControllerDelegate, UIViewControllerAnimatedTransitioning {
        let swipe = UIPercentDrivenInteractiveTransition()
        private let own: any UINavigationControllerDelegate

        init(on stack: UINavigationController) {
            own = stack.delegate!
            super.init()
            stack.delegate = self
            stack.popViewController(animated: true)
        }

        func transitionDuration(using _: (any UIViewControllerContextTransitioning)?) -> TimeInterval { 0.2 }

        func animateTransition(using transition: any UIViewControllerContextTransitioning) {
            let leaving = transition.view(forKey: .from)!, beneath = transition.view(forKey: .to)!
            transition.containerView.insertSubview(beneath, belowSubview: leaving)
            UIView.animate(withDuration: 0.2) {
                leaving.frame.origin.x = leaving.bounds.width
            } completion: { _ in
                transition.completeTransition(!transition.transitionWasCancelled)
            }
        }

        func navigationController(
            _: UINavigationController, animationControllerFor _: UINavigationController.Operation,
            from _: UIViewController, to _: UIViewController
        ) -> (any UIViewControllerAnimatedTransitioning)? { self }

        func navigationController(
            _: UINavigationController, interactionControllerFor _: any UIViewControllerAnimatedTransitioning
        ) -> (any UIViewControllerInteractiveTransitioning)? { swipe }

        func navigationController(
            _ stack: UINavigationController, didShow controller: UIViewController, animated: Bool
        ) {
            own.navigationController?(stack, didShow: controller, animated: animated)
        }
    }

    func testASwipeGivenUpOnMovesNothing() async throws {
        place.path = ["chat", "changes"]
        try await rests(on: 2)
        let pages = stack?.viewControllers
        let finger = Finger(on: stack!)
        try await until { self.stack?.transitionCoordinator?.isInteractive == true }
        finger.swipe.update(0.5)
        // The core says something else meanwhile, which draws the stack.
        place.surrounded = []
        XCTAssertEqual(place.writes, 0)
        finger.swipe.cancel()
        try await rests(on: 2)
        XCTAssertEqual(stack?.viewControllers, pages)
        XCTAssertEqual(place.path, ["chat", "changes"])
        XCTAssertEqual(place.writes, 0)
    }

    func testASwipeSeenThroughIsHeardOnceItHasEnded() async throws {
        place.path = ["chat", "changes"]
        try await rests(on: 2)
        let finger = Finger(on: stack!)
        try await until { self.stack?.transitionCoordinator?.isInteractive == true }
        finger.swipe.update(0.5)
        XCTAssertEqual(place.path, ["chat", "changes"])
        finger.swipe.finish()
        try await rests(on: 1)
        XCTAssertEqual(place.path, ["chat"])
        XCTAssertEqual(place.writes, 1)
    }
}
#endif
