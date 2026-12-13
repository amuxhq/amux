import AmuxValues
import AmuxWords
import AppKit
import SwiftUI
import XCTest

@testable import AmuxMacScreens

/// A heading on the card beside a chat folds its section at a click and
/// opens it at the next, however often. The fold once showed for the first
/// two clicks only, while every click after them was kept and not drawn.
///
/// The clicks are events handed to the test's own window, which sits past
/// the edge of every display: nothing reaches the window server's pointer.
@MainActor
final class ChatCardClicks: XCTestCase {
    func testAHeadingFoldsItsSectionAtEveryClick() async throws {
        let name = "ChatCardClicks"
        let defaults = try XCTUnwrap(UserDefaults(suiteName: name))
        defaults.removePersistentDomain(forName: name)
        defer { defaults.removePersistentDomain(forName: name) }
        let tasks = TasksView(
            done: 1, total: 2, current: "",
            entries: [TaskLine(subject: "One", mark: .done), TaskLine(subject: "Two", mark: .todo)])
        let card = try XCTUnwrap(ChatCard(
            git: BranchView(name: "branch", base: nil), folder: "/src/amux", here: false, native: false, changes: nil,
            overview: Overview(tasks: tasks, jobs: [], failedServers: []), family: nil, terminals: [], previews: []))

        var height: CGFloat = 0
        let view = ChatCardView(card: card, apps: FolderApps(), actions: ChatCardActions()).equatable()
            .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { height = $0 }
            .frame(width: 400, height: 400, alignment: .top)
            .defaultAppStorage(defaults)
        let window = OffDisplayWindow(
            contentRect: CGRect(x: 0, y: 0, width: 400, height: 400), styleMask: [.borderless], backing: .buffered,
            defer: false)
        window.isReleasedWhenClosed = false
        window.setFrameOrigin(NSPoint(x: -20000, y: -20000))
        window.contentView = NSHostingView(rootView: view)
        window.orderBack(nil)
        defer {
            window.contentView = nil
            window.orderOut(nil)
            window.close()
        }
        try await Task.sleep(for: .milliseconds(300))
        let open = height

        // The card's edge, its two rows, the rule, and half the heading.
        let heading = NSPoint(x: 200, y: 400 - (4 + 60 + 9 + 13))
        for click in 1...6 {
            for type in [NSEvent.EventType.leftMouseDown, .leftMouseUp] {
                window.sendEvent(try XCTUnwrap(NSEvent.mouseEvent(
                    with: type, location: heading, modifierFlags: [],
                    timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber, context: nil,
                    eventNumber: 0, clickCount: 1, pressure: type == .leftMouseDown ? 1 : 0)))
                try await Task.sleep(for: .milliseconds(50))
            }
            try await Task.sleep(for: .milliseconds(100))
            if click.isMultiple(of: 2) {
                XCTAssertEqual(height, open, "open after click \(click)")
            } else {
                XCTAssertLessThan(height, open, "folded after click \(click)")
            }
        }
    }
}
