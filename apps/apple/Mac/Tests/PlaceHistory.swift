import AmuxValues
import XCTest

@testable import AmuxMacScreens

/// The window's place: Back offers only agents it can still open, and the
/// sidebar toggle brings back a sidebar the window's width set aside.
final class PlaceHistory: XCTestCase {
    private let first = AgentKey(host: [1], agent: [1])
    private let second = AgentKey(host: [1], agent: [2])

    func testBackIsOffWhenEveryAgentBehindIsGone() {
        var place = Place(agent: first)
        place.agent = second
        XCTAssertTrue(place.canGoBack { _ in true })
        XCTAssertFalse(place.canGoBack { $0 != self.first }, "the only agent behind was deleted")
    }

    /// A message begun on New Agent and left for another agent is a Back
    /// away, as any page is.
    func testBackAndForwardGoThroughTheNewAgentPage() {
        var place = Place()
        place.agent = first
        place.goBack { _ in true }
        XCTAssertNil(place.agent, "back on New Agent")
        XCTAssertFalse(place.canGoBack { _ in true })
        place.goForward { _ in true }
        XCTAssertEqual(place.agent, first)
        place.agent = nil
        place.agent = second
        place.agent = nil
        place.goBack { $0 == self.first }
        XCTAssertEqual(place.agent, first, "past the agent deleted, and the page on screen already")
    }

    func testAnotherProfileStartsWithNoHistory() {
        var place = Place(agent: first)
        place.agent = nil
        place.forgetHistory()
        XCTAssertFalse(place.canGoBack { _ in true })
        XCTAssertFalse(place.canGoForward { _ in true })
    }

    func testTheToggleHidesASidebarOnScreen() {
        var place = Place(agent: first, tool: .review)
        place.toggleSidebar(shown: true)
        XCTAssertFalse(place.sidebar)
        XCTAssertTrue(place.toolsOpen, "hiding the sidebar leaves the tools be")
    }

    func testTheToggleBringsBackASidebarTheToolsSetAside() {
        // On, but the window too narrow for it beside the tools.
        var place = Place(agent: first, sidebar: true, tool: .review)
        place.toggleSidebar(shown: false)
        XCTAssertTrue(place.sidebar)
        XCTAssertFalse(place.toolsOpen, "the sidebar comes back in the tools' place")
    }
}
