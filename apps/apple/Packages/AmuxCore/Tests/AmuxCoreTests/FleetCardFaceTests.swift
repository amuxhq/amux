import AmuxValues
import AmuxWords
import Foundation
import XCTest

@testable import AmuxCore

/// The fleet card every client draws.
final class FleetCardFaceTests: XCTestCase {
    /// Bright is for what is new: an agent that asks, or stopped with
    /// something nobody has seen. Only the second with nothing left running
    /// carries the mark of something done.
    func testOnlyAnAskOrAnUnseenTurnReadsBright() {
        func face(_ attention: Attention, unseen: Bool = false, done: Bool = false, state: RowState? = nil) -> FleetCardFace {
            var row = Cards.row(1, "a", attention: attention, state: state)
            row.card.unseen = unseen
            row.card.done = done
            return FleetCardFace(row: row, now: Cards.now)
        }
        let asks = face(.needsYou)
        XCTAssertEqual(asks.status?.mark, .needsYou)
        XCTAssertEqual(asks.status?.tone, .you)
        XCTAssertFalse(asks.dimmed)
        let finished = face(.idle, unseen: true, done: true)
        XCTAssertEqual(finished.status?.mark, .done)
        XCTAssertFalse(finished.dimmed)
        let leftRunning = face(.idle, unseen: true)
        XCTAssertNil(leftRunning.status)
        XCTAssertFalse(leftRunning.dimmed)
        let read = face(.idle)
        XCTAssertNil(read.status)
        XCTAssertTrue(read.dimmed)
        let working = face(.working)
        XCTAssertEqual(working.status?.mark, .working)
        XCTAssertTrue(working.dimmed)
        let failed = face(.exited, state: .exited(.failed("no rustup")))
        XCTAssertEqual(failed.status?.mark, .failed)
        XCTAssertTrue(failed.dimmed)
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
