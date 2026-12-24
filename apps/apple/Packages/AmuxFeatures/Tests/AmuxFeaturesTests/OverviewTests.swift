import AmuxDesign
import AmuxValues
import AmuxWords
import UIKit
import XCTest

@testable import AmuxFeatures

/// What the overview's tab says is live.
final class LiveWorkTests: XCTestCase {
    func testTheTabSaysTheOneThingMostWorthKnowing() {
        XCTAssertEqual(LiveWork.tasks(done: 3, total: 7).words, "3 of 7 tasks")
        XCTAssertEqual(LiveWork.background(1).words, "1 in background")
        XCTAssertEqual(LiveWork.subagents(2).words, "2 subagents")
        XCTAssertEqual(LiveWork.waiting(name: "pairing-tests", count: 1).words, "pairing-tests needs you")
        XCTAssertEqual(LiveWork.waiting(name: "", count: 1).words, "A subagent needs you")
        XCTAssertEqual(LiveWork.waiting(name: nil, count: 2).words, "2 subagents need you")
    }
}

/// How much of the overview shows, and where it settles.
final class OverviewRevealTests: XCTestCase {
    func testAFingerHoldsItBetweenShutAndOpen() {
        XCTAssertEqual(OverviewReveal().shown(of: 358), 0)
        XCTAssertEqual(OverviewReveal(open: true).shown(of: 358), 358)
        XCTAssertEqual(OverviewReveal(leaning: 92).shown(of: 358), 92)
        XCTAssertEqual(OverviewReveal(dragged: 120, open: true).shown(of: 358), 120)
        XCTAssertEqual(OverviewReveal(dragged: 500).shown(of: 358), 358)
        XCTAssertEqual(OverviewReveal(dragged: -20).shown(of: 358), 0)
    }

    func testItSettlesTheWayItWasGoing() {
        func settles(_ shown: CGFloat, from open: Bool, at velocity: CGFloat = 0) -> Bool {
            OverviewReveal.settles(open: shown, of: 358, wasOpen: open, velocity: velocity)
        }
        XCTAssertFalse(settles(100, from: false))
        XCTAssertTrue(settles(160, from: false))
        XCTAssertTrue(settles(260, from: true))
        XCTAssertFalse(settles(200, from: true))
        XCTAssertTrue(settles(20, from: false, at: 800), "a flick inward opens it")
        XCTAssertFalse(settles(340, from: true, at: -800), "a flick outward shuts it")
    }
}

/// The card slides in from the screen's right edge and back out to it.
@MainActor
final class OverviewDrawerTests: XCTestCase {
    private final class Card: UIView {
        override func systemLayoutSizeFitting(
            _ targetSize: CGSize, withHorizontalFittingPriority: UILayoutPriority,
            verticalFittingPriority: UILayoutPriority
        ) -> CGSize {
            CGSize(width: targetSize.width, height: 300)
        }
    }

    private func slide(_ drawer: OverviewDrawerView, open: Bool, animated: Bool = true) {
        drawer.update(
            shown: open ? 358 : 0, whole: 358, open: open, cardWidth: 346, tabHeight: 80,
            live: nil, tabVisible: false, tabSlim: true, animated: animated)
    }

    func testTheFirstSlideComesInFromTheSideAndTheLastIsNotCutShort() throws {
        AmuxEnvironment.current.reducesMotionOverride = false
        defer { AmuxEnvironment.current.reducesMotionOverride = nil }
        let controller = UIViewController()
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 390, height: 844))
        window.rootViewController = controller
        window.makeKeyAndVisible()
        defer { window.isHidden = true }
        let drawer = OverviewDrawerView()
        controller.view.addPinnedSubview(drawer)
        controller.view.layoutIfNeeded()

        let card = Card()
        drawer.setCard(card)
        slide(drawer, open: true)
        let holder = try XCTUnwrap(card.superview)
        let position = try XCTUnwrap(holder.layer.animation(forKey: "position") as? CABasicAnimation)
        let from = try XCTUnwrap(position.fromValue as? CGPoint)
        XCTAssertEqual(from.x, 358, accuracy: 0.5)
        XCTAssertEqual(from.y, 0, accuracy: 0.5)
        XCTAssertNil(holder.layer.animation(forKey: "bounds.size"), "it comes in at its own size")

        slide(drawer, open: false)
        slide(drawer, open: false, animated: false)
        XCTAssertFalse(holder.isHidden, "an update during the slide out leaves the card to finish it")
    }
}

/// The overview leans in by itself to teach that it is there, and stops.
final class OverviewLessonTests: XCTestCase {
    private func lesson() throws -> OverviewLesson {
        let suite = "overview-lesson-\(UUID())"
        addTeardownBlock { UserDefaults().removePersistentDomain(forName: suite) }
        return OverviewLesson(defaults: try XCTUnwrap(UserDefaults(suiteName: suite)))
    }

    private func agent(_ number: UInt8) -> AgentKey { AgentKey(host: [1], agent: [number]) }

    func testItIsTaughtOnceInAChatAndInThreeChatsAtMost() throws {
        let lesson = try lesson()
        XCTAssertFalse(lesson.begins(in: nil))
        XCTAssertTrue(lesson.begins(in: agent(1)))
        XCTAssertFalse(lesson.begins(in: agent(1)))
        XCTAssertTrue(lesson.begins(in: agent(2)))
        XCTAssertTrue(lesson.begins(in: agent(3)))
        XCTAssertFalse(lesson.begins(in: agent(4)))
    }

    func testItStopsForGoodOnceTheOverviewHasBeenOpened() throws {
        let lesson = try lesson()
        XCTAssertTrue(lesson.begins(in: agent(1)))
        lesson.learned()
        XCTAssertFalse(lesson.begins(in: agent(2)))
    }
}
