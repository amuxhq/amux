import AmuxValues
import AmuxWords
import Foundation
import XCTest

@testable import AmuxCore

/// The fleet card every client draws, and which of its heads a list leaves out.
final class FleetCardFaceTests: XCTestCase {
    func testAHeadAtWorkIsLeftOutUntilShownSearchedForOrOpen() {
        let working = Cards.row(1, "flaky-e2e", attention: .working)
        XCTAssertTrue(working.atWork)
        XCTAssertTrue(working.hiddenAtWork(showing: false, searching: false, open: nil))
        XCTAssertFalse(working.hiddenAtWork(showing: true, searching: false, open: nil))
        XCTAssertFalse(working.hiddenAtWork(showing: false, searching: true, open: nil))
        XCTAssertFalse(working.hiddenAtWork(showing: false, searching: false, open: working.card.agent))
    }

    func testOnlyAnUnpinnedHeadAtWorkSpeakingForNobodyIsAtWork() {
        XCTAssertFalse(Cards.row(1, "pinned", attention: .working, filing: .pinned).atWork)
        XCTAssertFalse(Cards.row(2, "member", attention: .working, depth: 1).atWork)
        XCTAssertFalse(Cards.row(3, "waiting", attention: .needsYou).atWork)
        XCTAssertFalse(Cards.row(4, "idle", attention: .idle).atWork)
        let loud = LoudMember(
            agent: Cards.key(6), name: "child", secondLine: .blank)
        XCTAssertFalse(Cards.row(5, "head", attention: .working, loud: loud).atWork)
    }

    func testAWorkingCardCountsUpFromWhenItStarted() {
        let row = Cards.row(1, "flaky-e2e", attention: .working, minutesAgo: 4)
        let face = FleetCardFace(row: row, now: Cards.now)
        XCTAssertEqual(face.status?.text(at: Cards.now), "Working 4m")
        XCTAssertEqual(face.repository, "flaky-e2e")
    }

    func testAWaitingCardSaysNeedsYouAndAnIdleOneItsAge() {
        let waiting = FleetCardFace(row: Cards.row(1, "a", attention: .needsYou), now: Cards.now)
        XCTAssertEqual(waiting.status?.mark, .needsYou)
        XCTAssertEqual(waiting.status?.tone, .you)
        XCTAssertEqual(waiting.doing?.tone, .quiet)
        let idle = FleetCardFace(row: Cards.row(2, "b", attention: .idle), now: Cards.now)
        XCTAssertNil(idle.status)
        XCTAssertTrue(idle.dimmed)
    }
}
