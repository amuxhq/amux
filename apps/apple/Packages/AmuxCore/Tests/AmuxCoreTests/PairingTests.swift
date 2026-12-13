import AmuxValues
import Foundation
import XCTest

@testable import AmuxCore

@MainActor
final class PairingTests: XCTestCase {
    private let studio = PairingDevice(hostId: Cards.desk.bytes, name: "studio", platform: .macos)

    private let none = PairOthers(names: [], on: true)
    private let others = PairOthers(names: ["winvm"], on: true)

    private func asking() -> PairingStore {
        let pairing = PairingStore()
        pairing.ask(.device(Cards.desk.bytes), named: "desk")
        return pairing
    }

    /// The name this phone knew stands until the device says its own.
    func testAnAskIsComparedThenWaitsThenPairs() {
        let pairing = asking()
        XCTAssertEqual(pairing.phase, .connecting)
        XCTAssertEqual(pairing.name, "desk")
        XCTAssertNil(pairing.agree(introduce: true), "there is nothing to say yes to yet")

        pairing.moved(.compare(token: [1, 2], device: studio, digits: "482 913", others: others))
        XCTAssertEqual(pairing.phase, .comparing(studio, digits: "482 913", others: others))
        XCTAssertEqual(pairing.name, "studio")

        XCTAssertEqual(pairing.agree(introduce: true), [1, 2])
        XCTAssertEqual(pairing.phase, .waiting(studio, digits: "482 913"))
        XCTAssertNil(pairing.agree(introduce: true), "one yes is sent once")

        pairing.moved(.paired(studio))
        XCTAssertEqual(pairing.phase, .paired(studio))
        XCTAssertEqual(pairing.introducing, ["winvm"])
    }

    func testAnAskThatEndsKeepsTheNameItAsked() {
        let pairing = asking()
        pairing.moved(.ended(.unreachable))
        XCTAssertEqual(pairing.phase, .ended(.unreachable))
        XCTAssertEqual(pairing.name, "desk")
    }

    func testNewsOfAPairingSomebodyLeftIsDropped() {
        let pairing = asking()
        pairing.leave()
        pairing.moved(.compare(token: [1], device: studio, digits: "482 913", others: none))
        XCTAssertNil(pairing.phase)
        XCTAssertNil(pairing.agree(introduce: true))
    }

    func testOthersLeftOutAreNotSaidToFollow() {
        let pairing = asking()
        pairing.moved(.compare(token: [1], device: studio, digits: "482 913", others: others))
        XCTAssertNotNil(pairing.agree(introduce: false))
        pairing.moved(.paired(studio))
        XCTAssertEqual(pairing.introducing, [])
    }

    /// A link's device proved itself, so there is no number to compare.
    func testAScannedCodeHasNoNumber() {
        let pairing = PairingStore()
        pairing.ask(.link("https://amux.sh/p#x"), named: nil)
        XCTAssertTrue(pairing.scanned)
        XCTAssertNil(pairing.name)
        pairing.moved(.compare(token: [3], device: studio, digits: nil, others: none))
        XCTAssertEqual(pairing.phase, .comparing(studio, digits: nil, others: none))
        XCTAssertEqual(pairing.agree(introduce: true), [3])
    }
}
