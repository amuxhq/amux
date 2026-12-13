import AmuxValues
import Foundation
import XCTest

@testable import AmuxCore

@MainActor
final class PairingTests: XCTestCase {
    private let studio = PairingDevice(hostId: Cards.desk.bytes, name: "studio", platform: .macos)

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
        XCTAssertNil(pairing.agree(), "there is nothing to say yes to yet")

        pairing.moved(.compare(token: [1, 2], device: studio, digits: "482 913"))
        XCTAssertEqual(pairing.phase, .comparing(studio, digits: "482 913"))
        XCTAssertEqual(pairing.name, "studio")

        XCTAssertEqual(pairing.agree(), [1, 2])
        XCTAssertEqual(pairing.phase, .waiting(studio, digits: "482 913"))
        XCTAssertNil(pairing.agree(), "one yes is sent once")

        pairing.moved(.paired(studio))
        XCTAssertEqual(pairing.phase, .paired(studio))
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
        pairing.moved(.compare(token: [1], device: studio, digits: "482 913"))
        XCTAssertNil(pairing.phase)
        XCTAssertNil(pairing.agree())
    }

    /// A link's device proved itself, so there is no number to compare.
    func testAScannedCodeHasNoNumber() {
        let pairing = PairingStore()
        pairing.ask(.link("https://amux.sh/p#x"), named: nil)
        XCTAssertTrue(pairing.scanned)
        XCTAssertNil(pairing.name)
        pairing.moved(.compare(token: [3], device: studio, digits: nil))
        XCTAssertEqual(pairing.phase, .comparing(studio, digits: nil))
        XCTAssertEqual(pairing.agree(), [3])
    }
}
