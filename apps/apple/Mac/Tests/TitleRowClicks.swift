import AppKit
import XCTest

@testable import AmuxMacScreens

/// The title row's buttons take a click. The row is drawn up into the
/// window's title bar, where a toolbar, a drag over the row or a row no
/// taller than the title bar each leave its buttons lighting up under the
/// pointer and doing nothing.
///
/// The app's window on a daemon of the test's own. The clicks are events
/// handed to the window, which sits past the edge of every display: nothing
/// reaches the window server's pointer.
@MainActor
final class TitleRowClicks: XCTestCase {
    private var desk: LiveDesk?

    override func setUp() async throws {
        NSApplication.shared.setActivationPolicy(.accessory)
    }

    override func tearDown() async throws {
        desk?.stop()
        desk = nil
    }

    func testTheTitleRowsButtonsTakeAClickAndItsEmptyPartIsTheWindowsGround() async throws {
        let desk = try await LiveDesk()
        self.desk = desk
        let window = try await desk.window(size: CGSize(width: 1000, height: 700))
        XCTAssertNil(window.toolbar, "a toolbar takes every press over it")

        // The sidebar toggle, the first button past the window's buttons,
        // on their line, which is where the row centres its buttons.
        XCTAssertTrue(desk.mirror.frame.sidebar.on)
        try await click(window, at: NSPoint(x: Metrics.windowButtons + 14, y: try buttonsLine(window)))
        try await until("the sidebar hidden by its toggle") { !desk.mirror.frame.sidebar.on }

        // The same click on the rail, under the title row, as a check on
        // the clicking itself: Devices, the rail's second tile.
        try await click(window, at: NSPoint(x: Metrics.rail / 2, y: window.frame.height - 104))
        try await until("Devices in front") { desk.mirror.frame.rail == .devices }

        // The row's empty part, past its buttons, is the frame's ground,
        // which drags the window and zooms it on a double-click. Only where
        // the press lands is checked: a drag or a zoom would bring the
        // window onto a display.
        let empty = NSPoint(x: 600, y: try buttonsLine(window))
        XCTAssertTrue(window.contentView?.superview?.hitTest(empty) is MacWindowGroundView)

        // The window's buttons sit in the middle of the title row, as far
        // in from the left as from the top, not against the window's top
        // edge where the system's 28-point title bar leaves them; and they
        // are put back after a resize, which lays them out again.
        for size in [CGSize(width: 1000, height: 700), CGSize(width: 1200, height: 800)] {
            window.setContentSize(size)
            try await Task.sleep(for: .milliseconds(100))
            let close = try XCTUnwrap(window.standardWindowButton(.closeButton))
            let frame = close.convert(close.bounds, to: nil)
            XCTAssertEqual(window.frame.height - frame.midY, Metrics.titleRow / 2, accuracy: 1)
            XCTAssertEqual(frame.minX, Metrics.windowButtonsInset, accuracy: 1)
        }
    }

    func testAWindowTooNarrowForBothHasTheListInTheChatsPlace() async throws {
        let desk = try await LiveDesk()
        self.desk = desk
        let window = try await desk.window(size: CGSize(width: 500, height: 700))
        try await until("no room for the list") { !desk.mirror.frame.menu.sidebarShown }
        let toggle = NSPoint(x: Metrics.windowButtons + 14, y: try buttonsLine(window))
        try await click(window, at: toggle)
        try await until("the list alone") { desk.mirror.frame.sidebar.alone }
        try await Task.sleep(for: .milliseconds(400))
        let content = try XCTUnwrap(window.contentView)
        let list = try XCTUnwrap(first(DeskSidebarView.self, in: content))
        XCTAssertFalse(list.isHiddenOrHasHiddenAncestor)
        XCTAssertEqual(list.bounds.width, content.bounds.width - Metrics.rail - Metrics.gap, accuracy: 1)
        let behind = try XCTUnwrap(first(NewAgentPartView.self, in: content))
        XCTAssertTrue(behind.isHiddenOrHasHiddenAncestor)

        try await click(window, at: toggle)
        try await until("the list put away") { !desk.mirror.frame.sidebar.alone }
        try await Task.sleep(for: .milliseconds(400))
        XCTAssertTrue(list.isHiddenOrHasHiddenAncestor)
        XCTAssertFalse(behind.isHiddenOrHasHiddenAncestor)
    }

    private func first<V: NSView>(_ kind: V.Type, in view: NSView) -> V? {
        if let view = view as? V { return view }
        return view.subviews.lazy.compactMap { self.first(kind, in: $0) }.first
    }

    /// The window buttons' centre line, in the window's coordinates.
    private func buttonsLine(_ window: NSWindow) throws -> CGFloat {
        let close = try XCTUnwrap(window.standardWindowButton(.closeButton))
        return close.convert(close.bounds, to: nil).midY
    }
}
