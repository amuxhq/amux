import AmuxAppCore
import XCTest
@testable import AmuxFeatures

/// What the paywall says about unconfirmed purchases.
@MainActor
final class PaywallWordingTests: XCTestCase {
    func testUnconfirmedHeadlinesAndDetailsMatchCause() {
        XCTAssertEqual(Paywall.trouble(.unreachable), "Your purchase is not confirmed yet")
        XCTAssertEqual(Paywall.trouble(.refused("expired")), "Your purchase is not confirmed yet")
        XCTAssertEqual(Paywall.trouble(.switchingOn), "Your subscription is still switching on")
        XCTAssertTrue(Paywall.unconfirmed(.unreachable).contains("retries confirmation"))
        XCTAssertTrue(Paywall.unconfirmed(.refused("expired")).hasSuffix("expired."))
        XCTAssertTrue(Paywall.unconfirmed(.switchingOn).contains("Tap Retry"))
    }

    func testEndedAddsFinalStopOnlyWhenMissing() {
        XCTAssertEqual(Paywall.ended("expired"), "expired.")
        XCTAssertEqual(Paywall.ended("expired."), "expired.")
        XCTAssertEqual(Paywall.ended("why?"), "why?")
    }
}
