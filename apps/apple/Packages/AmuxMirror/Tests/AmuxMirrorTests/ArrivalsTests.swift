import XCTest

@testable import AmuxMirror

@MainActor
final class ArrivalsTests: XCTestCase {
    /// An answer that comes while a pass is drawing waits for the next turn,
    /// and what the core hands over after it still lands after it.
    func testAnAnswerWhileDrawingWaitsAndKeepsItsPlace() {
        var applied: [Int] = []
        let arrivals = Arrivals<Int> { applied.append($0) }
        let cycle = ObservationCycle { arrivals.answered(1) }
        cycle.mount()
        XCTAssertEqual(applied, [])

        arrivals.take(2)
        XCTAssertEqual(applied, [1, 2])

        arrivals.answered(3)
        XCTAssertEqual(applied, [1, 2, 3])
    }

    func testAHeldAnswerIsAppliedOnTheNextTurn() {
        var applied: [Int] = []
        let arrivals = Arrivals<Int> { applied.append($0) }
        ObservationCycle { arrivals.answered(1) }.mount()
        let turned = expectation(description: "next turn")
        DispatchQueue.main.async { turned.fulfill() }
        wait(for: [turned], timeout: 1)
        XCTAssertEqual(applied, [1])
    }
}
