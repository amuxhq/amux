import AmuxValues
import XCTest

@testable import AmuxMacScreens

/// Nightly builds send usage counts and reports: turning nightly on asks
/// first when either is off, and then sends all three on together.
final class NightlySettingsTests: XCTestCase {
    private func settings(telemetry: Bool, autoReports: Bool, nightly: Bool = false) -> MachineSettings {
        MachineSettings(
            hostName: "desk", startAtLogin: nil, keepAwake: true, telemetry: telemetry,
            autoReports: autoReports, nightly: nightly, repositories: [], experiments: [])
    }

    func testWithEitherOffNightlyAsksAndTurnsBothOn() {
        for (telemetry, autoReports) in [(false, true), (true, false), (false, false)] {
            let machine = settings(telemetry: telemetry, autoReports: autoReports)
            XCTAssertTrue(machine.nightlyNeedsConsent)
            XCTAssertEqual(machine.turningNightlyOn, .with(telemetry: true, autoReports: true, nightly: true))
        }
    }

    func testWithBothOnNightlyTurnsOnAlone() {
        let machine = settings(telemetry: true, autoReports: true)
        XCTAssertFalse(machine.nightlyNeedsConsent)
        XCTAssertEqual(machine.turningNightlyOn, .with(nightly: true))
    }

    func testOnNightlyThereIsNothingToAsk() {
        XCTAssertFalse(settings(telemetry: true, autoReports: true, nightly: true).nightlyNeedsConsent)
    }
}
