import AmuxWords
import XCTest

/// When a put-away card's name is forgotten, so the card can come back.
final class CalloutKeyTests: XCTestCase {
    func testAStatusIsForgottenOnlyWhenItsConditionEnds() {
        let away = CalloutKey.unreachable("studio")
        let dismissed: Set = [away, CalloutKey.notificationsOffer]
        // A launch's first frames know nothing yet: no condition has held,
        // so nothing has ended.
        XCTAssertEqual(CalloutKey.ended(dismissed, was: [], now: []), [])
        // Still out of reach, card drawn or not.
        XCTAssertEqual(CalloutKey.ended(dismissed, was: [away], now: [away]), [])
        // Reached again: forgotten, so the card comes back next time.
        XCTAssertEqual(CalloutKey.ended(dismissed, was: [away], now: []), [away])
    }

    func testAnOfferPutAwayStaysAway() {
        let offer = CalloutKey.subscribeOffer("desk")
        XCTAssertEqual(CalloutKey.ended([offer], was: [offer], now: []), [])
    }
}
