import XCTest

@testable import AmuxMacScreens

/// The app restarts into a staged update only when left behind untouched,
/// and never under someone who has it in front of them.
final class IdleRestartTests: XCTestCase {
    private let start = ContinuousClock.now

    func testBehindOtherAppsItRestartsOnceLeftLongEnough() {
        var idle = IdleRestart(at: start, active: true)
        idle.front(false, at: start)
        XCTAssertFalse(idle.due(at: start + IdleRestart.idle - .seconds(1)))
        XCTAssertTrue(idle.due(at: start + IdleRestart.idle))
    }

    func testInFrontItNeverRestartsWhileTheScreenIsOpen() {
        let idle = IdleRestart(at: start, active: true)
        XCTAssertFalse(idle.due(at: start + .seconds(60 * 60)))
    }

    func testInFrontItRestartsBehindALockedScreen() {
        var idle = IdleRestart(at: start, active: true)
        idle.lock(true, at: start)
        XCTAssertFalse(idle.due(at: start + IdleRestart.idle - .seconds(1)))
        XCTAssertTrue(idle.due(at: start + IdleRestart.idle))
    }

    func testReadingLongInFrontThenSwitchingAwayStillWaitsTheFullTime() {
        var idle = IdleRestart(at: start, active: true)
        let away = start + .seconds(30 * 60)
        idle.front(false, at: away)
        XCTAssertFalse(idle.due(at: away + .seconds(60)))
        XCTAssertTrue(idle.due(at: away + IdleRestart.idle))
    }

    func testATouchWhileBehindStartsTheWaitAgain() {
        var idle = IdleRestart(at: start, active: false)
        let scrolled = start + .seconds(9 * 60)
        idle.touch(at: scrolled)
        XCTAssertFalse(idle.due(at: start + IdleRestart.idle))
        XCTAssertTrue(idle.due(at: scrolled + IdleRestart.idle))
    }
}
