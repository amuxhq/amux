import AmuxDesign
import AmuxValues
import AmuxWords
import UIKit
import XCTest

@testable import AmuxFeatures

/// What the overview's tab says is live, and when there is no tab at all.
final class LiveWorkTests: XCTestCase {
    private func live(
        tasks: (done: UInt32, total: UInt32)? = nil, jobs: [BackgroundKind] = [], servers: [ServerView] = [],
        children: [(String, ChildStanding)] = [], changes: ChangeTotals? = nil, terminals: [TerminalItem] = [],
        phase: PhaseView = .working
    ) -> LiveWork? {
        let overview = Overview(
            tasks: tasks.map { tasks in
                TasksView(
                    done: tasks.done, total: tasks.total, current: "",
                    entries: (0..<tasks.total).map {
                        TaskLine(subject: "\($0)", mark: $0 < tasks.done ? .done : .todo)
                    })
            },
            jobs: jobs.map { JobRow(step: nil, command: "job", startedAtMs: 0, kind: $0, stop: .unavailable) },
            failedServers: servers, limitReached: nil)
        let family = FamilyHeader(
            parent: nil,
            children: children.map { FamilyChild(card: agent($0.0), standing: $0.1) },
            attention: .working, needYou: 0)
        return LiveWork(
            card: ChatCard(
                git: BranchView(name: "main", base: nil), folder: "/src/amux", native: false, changes: changes,
                overview: overview, family: family, terminals: terminals),
            phase: phase)
    }

    private func agent(_ name: String) -> FleetCard {
        FleetCard(
            agent: AgentKey(host: [1], agent: Array(name.utf8)), name: name, handle: name, kind: .claude,
            provider: "claude", providerName: "Claude", attention: .working, state: .working, exitCause: nil,
            branch: nil, folder: "", repository: nil, phaseSinceMs: 0, host: "studio", hostReach: .online(.direct),
            place: "amux", placeAndDevice: "amux", familyAttention: .working, members: 1, descendants: 0,
            backgroundJobs: 0, unseen: false, done: false, closeHeld: false, draft: false, filing: .open, topLevel: false, native: false)
    }

    func testNothingUnderWayHasNoTab() {
        XCTAssertNil(live())
        XCTAssertNil(live(
            servers: [ServerView(name: "github", error: "", needsAuth: false)],
            children: [("over", .over), ("broke", .failed), ("gone", .away)],
            changes: ChangeTotals(files: 5, added: 56, removed: 20),
            terminals: [
                TerminalItem(
                    id: "a", name: "zsh", state: .running, command: "npm run dev", exitCode: nil, lastLine: "", cwd: "",
                    views: 1, runningSinceMs: 0, usedAtMs: 0)
            ]), "what the overview also lists is not work under way")
        XCTAssertNil(live(jobs: [.subagent]), "a provider's subagent is an agent, not a command")
    }

    func testATaskListIsLiveOnlyWhileTheAgentIsAtIt() {
        XCTAssertEqual(live(tasks: (3, 7))?.words, "3 of 7 tasks")
        XCTAssertEqual(live(tasks: (3, 7), phase: .needsYou)?.words, "3 of 7 tasks")
        XCTAssertNil(live(tasks: (3, 7), phase: .idle))
        XCTAssertNil(live(tasks: (7, 7)), "a finished list is done with")
    }

    func testTheOneThingMostWorthKnowingIsSaid() {
        let busy: [(String, ChildStanding)] = [("docs-sweep", .running), ("store-code", .running)]
        XCTAssertEqual(live(jobs: [.shell])?.words, "1 in background")
        XCTAssertEqual(live(jobs: [.shell], children: busy)?.words, "2 subagents")
        XCTAssertEqual(live(tasks: (0, 2), jobs: [.shell], children: busy)?.words, "0 of 2 tasks")
        let waiting = live(tasks: (0, 2), jobs: [.shell], children: [("pairing-tests", .waiting)] + busy)
        XCTAssertEqual(waiting?.words, "pairing-tests needs you")
        XCTAssertEqual(live(children: [("a", .waiting), ("b", .waiting)])?.words, "2 subagents need you")
        XCTAssertEqual(live(children: [("", .waiting)])?.words, "A subagent needs you")
    }

    func testOnlyASubagentWaitingOnThePersonIsTheirTurn() {
        XCTAssertEqual(live(children: [("a", .waiting)])?.needsYou, true)
        XCTAssertEqual(live(tasks: (3, 7), phase: .needsYou)?.needsYou, false)
        XCTAssertEqual(live(jobs: [.shell])?.needsYou, false)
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
