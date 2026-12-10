import AmuxMacScreens
import AmuxValues
import XCTest

/// The tool window is the open chat's own: another chat's is shut until it
/// is opened there, and going back finds it as it was left.
@MainActor
final class SubagentChanges: XCTestCase {
    private let parent = AgentKey(host: Array(repeating: 1, count: 16), agent: Array(repeating: 1, count: 16))
    private let subagent = AgentKey(host: Array(repeating: 1, count: 16), agent: Array(repeating: 2, count: 16))

    func testOpeningAnotherChatLeavesTheToolsWithTheOneTheyWereOpenedIn() {
        var place = Place(agent: parent)
        place.changes = true
        XCTAssertTrue(content.showsTools(place), "the parent's changes are open")

        place.agent = subagent
        XCTAssertFalse(place.changes, "the next chat's tools are shut")
        place.showFile()
        XCTAssertEqual(place.tool, .file)

        place.goBack(where: { _ in true })
        XCTAssertEqual(place.agent, parent)
        XCTAssertTrue(content.showsTools(place), "back on the parent, its changes are open again")
        XCTAssertEqual(place.tool, .review, "on the tab it was left on")
        place.changes = false
        place.agent = subagent
        XCTAssertTrue(place.changes, "shutting one chat's tools leaves the other's")
    }

    /// A parent on this Mac and the provider subagent it started.
    private var content: MainContent {
        let rows = [row(parent, "lead", native: false), row(subagent, "survey part 1", native: true)]
        return MainContent(
            profiles: [],
            fleet: FleetContent(sections: [FleetSection(kind: .live, families: 1, foldedByDefault: false, rows: rows)]))
    }

    private func row(_ agent: AgentKey, _ name: String, native: Bool) -> FleetRow {
        FleetRow(
            card: FleetCard(
                agent: agent,
                name: name,
                handle: name,
                kind: .claude,
                provider: "claude",
                providerName: "Claude",
                attention: .working,
                state: .working,
                exitCause: nil,
                branch: nil,
                folder: "/src/amux",
                repository: nil,
                phaseSinceMs: 0,
                host: "this Mac",
                hostReach: .online(.direct),
                children: native ? 0 : 1,
                familyAttention: .working,
                members: native ? 1 : 2,
                descendants: native ? 0 : 1,
                backgroundJobs: 0,
                closeHeld: false,
                filing: .open,
                topLevel: !native,
                native: native),
            depth: native ? 1 : 0, expanded: true, secondLine: .blank, loud: nil)
    }
}
