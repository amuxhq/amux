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
        place.show(.review)
        XCTAssertTrue(place.showsTools, "the parent's review is open")

        place.agent = subagent
        XCTAssertFalse(place.showsTools, "the next chat's tools are shut")
        let files = Tool.files(UUID())
        place.show(files)
        XCTAssertEqual(place.tabs, [files])

        place.goBack(where: { _ in true })
        XCTAssertEqual(place.agent, parent)
        XCTAssertTrue(place.showsTools, "back on the parent, its tools are open again")
        XCTAssertEqual(place.tabs, [.review], "with the tabs it was left with")
        XCTAssertEqual(place.tab, .review)
        place.toolsOpen = false
        place.agent = subagent
        XCTAssertTrue(place.showsTools, "shutting one chat's tools leaves the other's")
    }
}
