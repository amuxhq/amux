import AmuxValues
import AppKit
import SwiftUI
import XCTest

@testable import AmuxMacScreens

/// The title row's buttons take a click. The row is drawn up into the
/// window's title bar, where a toolbar, a drag over the row or a row no
/// taller than the title bar each leave its buttons lighting up under the
/// pointer and doing nothing.
///
/// The clicks are events handed to the test's own window, which sits past
/// the edge of every display: nothing reaches the window server's pointer.
@MainActor
final class TitleRowClicks: XCTestCase {
    private final class Held {
        var place = Place()
    }

    private static let style: NSWindow.StyleMask = [
        .titled, .closable, .miniaturizable, .resizable, .fullSizeContentView,
    ]

    /// The sidebar toggle, the first button past the window's buttons, on
    /// their line, which is where the row centres its buttons.
    func testTheSidebarToggleTakesAClickOnTheWindowButtonsLine() async throws {
        let held = Held()
        let window = await open(held)
        defer { close(window) }

        XCTAssertNil(window.toolbar, "a toolbar takes every press over it")
        let line = try buttonsLine(window)
        await click(window, at: NSPoint(x: Metrics.windowButtons + 14, y: line))
        XCTAssertFalse(held.place.sidebar, "a click on the sidebar toggle hides the sidebar")
    }

    /// The window's buttons sit in the middle of the title row, as far in
    /// from the left as from the top, not against the window's top edge
    /// where the system's 28-point title bar leaves them; and they are put
    /// back after a resize, which lays them out again.
    func testTheWindowButtonsSitInTheMiddleOfTheTitleRow() async throws {
        let window = await open(Held())
        defer { close(window) }

        for size in [CGSize(width: 1000, height: 700), CGSize(width: 1200, height: 800)] {
            window.setContentSize(size)
            try? await Task.sleep(for: .milliseconds(100))
            let close = try XCTUnwrap(window.standardWindowButton(.closeButton))
            let frame = close.convert(close.bounds, to: nil)
            XCTAssertEqual(window.frame.height - frame.midY, Metrics.titleRow / 2, accuracy: 1)
            XCTAssertEqual(frame.minX, Metrics.windowButtonsInset, accuracy: 1)
        }
    }

    /// The same click on the rail, under the title row, as a check on the
    /// clicking itself.
    func testARailButtonTakesAClick() async {
        let held = Held()
        let window = await open(held)
        defer { close(window) }

        // Devices, the rail's second tile.
        await click(window, at: NSPoint(x: Metrics.rail / 2, y: window.frame.height - 104))
        XCTAssertEqual(held.place.surface, .hosts)
    }

    /// The row's empty part, past its buttons, is the frame's ground, which
    /// drags the window and zooms it on a double-click. Only where the press
    /// lands is checked: a drag or a zoom would bring the window onto a
    /// display.
    func testTheRowsEmptyPartIsTheWindowsGround() async throws {
        let window = await open(Held())
        defer { close(window) }

        let empty = NSPoint(x: 600, y: try buttonsLine(window))
        XCTAssertTrue(window.contentView?.superview?.hitTest(empty) is WindowGround.GroundView)
    }

    /// The window buttons' centre line, in the window's coordinates.
    private func buttonsLine(_ window: NSWindow) throws -> CGFloat {
        let close = try XCTUnwrap(window.standardWindowButton(.closeButton))
        return close.convert(close.bounds, to: nil).midY
    }

    private func open(_ held: Held) async -> NSWindow {
        let place = Binding(get: { held.place }, set: { held.place = $0 })
        let screen = MainScreen(content: MainContent(profiles: []), place: place) { Color.clear }
        let window = OffDisplayWindow(
            contentRect: CGRect(x: 0, y: 0, width: 1000, height: 700), styleMask: Self.style, backing: .buffered,
            defer: false)
        window.isReleasedWhenClosed = false
        window.setFrameOrigin(NSPoint(x: -20000, y: -20000))
        window.contentView = NSHostingView(rootView: screen)
        window.orderBack(nil)
        try? await Task.sleep(for: .milliseconds(300))
        return window
    }

    private func close(_ window: NSWindow) {
        window.contentView = nil
        window.orderOut(nil)
        window.close()
    }

    /// A press and a release at `point`, in the window's coordinates.
    private func click(_ window: NSWindow, at point: NSPoint) async {
        for type in [NSEvent.EventType.leftMouseDown, .leftMouseUp] {
            let event = NSEvent.mouseEvent(
                with: type, location: point, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
                windowNumber: window.windowNumber, context: nil, eventNumber: 0, clickCount: 1,
                pressure: type == .leftMouseDown ? 1 : 0)
            if let event { window.sendEvent(event) }
            try? await Task.sleep(for: .milliseconds(50))
        }
        try? await Task.sleep(for: .milliseconds(100))
    }
}
