import AmuxCore
import AmuxWords
import Foundation
import XCTest
@testable import AmuxFeatures

/// How a fleet row's state is worded. Which state a row is in is decided
/// once in the shared view layer and pinned by its tests; these pin the
/// words each state reads as.
@MainActor
final class RowStateTests: XCTestCase {
    private let machine = HostId(UUID(uuidString: "00000000-0000-0000-0000-0000000000AA")!)

    private func row(
        _ attention: Attention, state: RowState, exitCause: ExitCause? = nil, filing: Filing = .open
    ) -> FleetRow {
        FleetRow(
            card: FleetCard(
                agent: AgentKey(host: machine, agent: UUID()),
                name: "refactor-auth",
                handle: "refactor-auth",
                kind: .claude,
                provider: "claude",
                providerName: "Claude",
                attention: attention,
                state: state,
                exitCause: exitCause,
                branch: nil,
                folder: "~/src/amux",
                repository: nil,
                phaseSinceMs: 0,
                host: "Studio.local",
                hostReach: .online(.direct),
                place: "amux", placeAndDevice: "amux",
                familyAttention: attention,
                members: 1,
                descendants: 0,
                backgroundJobs: 0,
                unseen: false, done: false,
                closeHeld: false,
                draft: false,
                filing: filing,
                topLevel: true,
                native: false),
            secondLine: .blank, memberAsks: false)
    }

    func testEachStateSpeaksInWords() {
        XCTAssertEqual(RowState.working.word(machine: "Studio"), "Working")
        XCTAssertEqual(RowState.starting.word(machine: "Studio"), "Starting")
        XCTAssertEqual(RowState.idle.word(machine: "Studio"), "Idle")
        XCTAssertEqual(RowState.exited(.finished).word(machine: "Studio"), "Finished")
        XCTAssertNil(RowState.exited(.finished).elaboration)
        XCTAssertEqual(RowState.exited(.ended).word(machine: "Studio"), "Stopped")
        XCTAssertEqual(RowState.exited(.failed("code 1")).word(machine: "Studio"), "Ended")
        XCTAssertNil(
            RowState.exited(.failed("code 1")).elaboration,
            "why it exited is the second line's to say")
    }

    func testNeedingYouSaysSoAndIsTheOnlyMark() {
        let state = RowState.needsYou
        XCTAssertEqual(state.word(machine: "Studio"), "Needs you")
        XCTAssertTrue(state.needsYou)
        XCTAssertEqual(state.spoken(machine: "Studio"), "Needs you")
    }

    func testAKindThisBuildCannotOpenSaysToUpdate() {
        XCTAssertEqual(RowState.unsupported.elaboration, "update amux to open it")
    }

    func testAnOfflineMachineIsNamed() {
        let state = RowState.hostOffline
        XCTAssertEqual(state.word(machine: "Studio"), "Studio offline")
        XCTAssertTrue(state.namesTheHost)
    }

    func testAnAwayMachineIsNotLive() {
        let state = RowState.hostAway
        XCTAssertEqual(state.elaboration, "not live")
        XCTAssertEqual(state.spoken(machine: "Studio"), "Studio is away, not live")
    }

    /// Settled says what the person did; a failure still says it failed.
    func testASettledAgentSaysSettledAndAFailureLeavesItToTheSecondLine() {
        XCTAssertEqual(RowState.settled.spoken(machine: "Studio"), "Settled")
        XCTAssertNil(
            RowState.exited(.failed("code 1")).spoken(machine: "Studio"),
            "the second line says it failed, and why")
    }

    func testEveryStateHasADistinctName() {
        let names = [
            RowState.needsYou, .working, .starting, .hostOffline, .hostAway,
            .unsupported, .exited(.ended), .settled, .idle,
        ].map(\.name)
        XCTAssertEqual(Set(names).count, names.count)
    }

    /// A provider subagent goes with its parent: never pinned, and settled,
    /// still not deleted on its own.
    func testASubagentIsNeverPinnedOrDeletedOnItsOwn() {
        var settled = row(.exited, state: .settled, exitCause: .finished, filing: .closed)
        XCTAssertTrue(settled.deletable)
        settled.card.native = true
        settled.card.topLevel = false
        XCTAssertFalse(settled.deletable)
        XCTAssertTrue(settled.native)
        var live = row(.working, state: .working)
        XCTAssertTrue(live.pinnable)
        live.card.native = true
        XCTAssertFalse(live.pinnable, "a subagent is offered a pin")
    }
}
