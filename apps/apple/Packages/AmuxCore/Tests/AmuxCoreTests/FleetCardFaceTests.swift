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
        XCTAssertFalse(Cards.row(3, "waiting", attention: .needsYou).atWork)
        XCTAssertFalse(Cards.row(4, "idle", attention: .idle).atWork)
        XCTAssertFalse(Cards.row(5, "head", attention: .working, memberAsks: true).atWork)
    }

    func testAWorkingCardCountsUpFromWhenItStarted() {
        let row = Cards.row(1, "flaky-e2e", attention: .working, minutesAgo: 4)
        let face = FleetCardFace(row: row, now: Cards.now)
        XCTAssertEqual(face.status?.text(at: Cards.now), "Working 4m")
        XCTAssertEqual(face.place, "flaky-e2e")
    }

    func testAWaitingCardSaysNeedsYouAndAnIdleOneItsAge() {
        let waiting = FleetCardFace(row: Cards.row(1, "a", attention: .needsYou), now: Cards.now)
        XCTAssertEqual(waiting.status?.mark, .needsYou)
        XCTAssertEqual(waiting.status?.tone, .you)
        let idle = FleetCardFace(row: Cards.row(2, "b", attention: .idle), now: Cards.now)
        XCTAssertNil(idle.status)
        XCTAssertTrue(idle.dimmed)
    }

    /// The first line is the card's place as the runtime words it, the
    /// device after it when the list names devices; never the branch.
    func testTheFirstLineIsTheCardsPlace() {
        var row = Cards.row(1, "amux")
        row.card.branch = "fix-auth"
        XCTAssertEqual(FleetCardFace(row: row, now: Cards.now).place, "amux")
        row.card.placeAndDevice = "amux · desk"
        XCTAssertEqual(FleetCardFace(row: row, now: Cards.now).place, "amux · desk")
    }

    /// The third line is the agent's own words, whatever its state, and is
    /// left out while it has said nothing; a subagent's ask stands in for
    /// its head's, unnamed, and makes the head read Needs you.
    func testTheThirdLineIsTheAgentsOwnWords() {
        var idle = Cards.row(1, "a")
        XCTAssertNil(FleetCardFace(row: idle, now: Cards.now).words)
        idle.secondLine = .lastSaid("Merged the fix.")
        XCTAssertEqual(FleetCardFace(row: idle, now: Cards.now).words?.text, "Merged the fix.")

        var head = Cards.row(2, "lead", attention: .working, memberAsks: true)
        head.secondLine = .said(.ask(key: "k", wants: .question(text: "Which base?"), why: "", more: 0))
        let face = FleetCardFace(row: head, now: Cards.now)
        XCTAssertEqual(face.words?.text, "Which base?")
        XCTAssertEqual(face.status?.mark, .needsYou)
        XCTAssertFalse(face.dimmed)
    }
}
