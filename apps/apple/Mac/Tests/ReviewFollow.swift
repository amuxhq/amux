import AmuxValues
import AppKit
import SwiftUI
import XCTest

@testable import AmuxMacScreens

/// The review beside its list of files, in a window off every display: a
/// file picked from the list comes to the top with its changes showing, and
/// the row lit is the file being read.
@MainActor
final class ReviewFollow: XCTestCase {
    private static let size = CGSize(width: 1000, height: 600)

    /// Six files of forty lines, the fourth folded until it is opened.
    @Observable
    final class Page: ReviewPageSurface {
        var folded: Set<Int> = [3]
        private(set) var selected: ClosedRange<Int>?
        var anchor: ReviewAnchor? { nil }
        var waiting: Int { 0 }
        var notice: String? { nil }
        var writing = false
        var words = ""
        let reading = ReviewReading()

        var page: ReviewPage {
            ReviewPage(
                header: ReviewHeader(
                    baseBranch: "main", baseCommit: "a", snapshot: "b", view: .all, comparedWith: "a", comparedBase: "",
                    views: [ReviewViewTab(view: .all, files: 6)], rounds: 0, files: 6, added: 240, removed: 0,
                    drafts: 0, sent: 0, discardDrafts: false, startOver: false),
                banners: [],
                rows: (0..<6).flatMap { file in
                    [ReviewFollow.head(file, folded: folded.contains(file))]
                        + (folded.contains(file) ? [] : (1...40).map { ReviewFollow.line(file, $0) })
                },
                empty: nil, toFetch: [], opening: false)
        }

        func toggleFile(_ path: String) {
            let file = Int(path.prefix(1))!
            if folded.remove(file) == nil { folded.insert(file) }
        }

        func refresh() {}
        func moreContext(_ ask: ReviewContextAsk) {}
        func show(_ view: ReviewView) {}
        func toggleComment(_ id: [UInt8]) {}
        func select(_ row: Int) { selected = row...row }
        func extend(to row: Int) {}
        func clearSelection() { selected = nil }
        func comment(_ text: String) {}
        func reword(_ id: [UInt8], as text: String) {}
        func delete(_ id: [UInt8]) {}
        func discardDrafts() {}
        func startOver() {}
    }

    func testAFilePickedComesToTheTopAndTheLitRowFollowsTheReader() async throws {
        let page = Page()
        let following = page.reading.following
        let window = OffDisplayWindow(
            contentRect: CGRect(origin: .zero, size: Self.size), styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.setFrameOrigin(NSPoint(x: -20000, y: -20000))
        window.contentView = NSHostingView(
            rootView: ReviewPagePane(review: page)
                .frame(width: Self.size.width, height: Self.size.height))
        window.orderBack(nil)
        defer {
            window.contentView = nil
            window.close()
        }
        try await Task.sleep(for: .milliseconds(400))
        XCTAssertEqual(following.current, "f/0", "the first file, at the top")

        // The page is the wider of the two lists.
        let scroll = try XCTUnwrap(
            Self.scrolls(window.contentView).max { $0.frame.width < $1.frame.width }, "nothing scrolls")
        XCTAssertGreaterThan(scroll.frame.width, 700)

        await pick(2, in: window)
        XCTAssertEqual(following.current, "f/2")
        let third = scroll.documentVisibleRect.minY
        XCTAssertGreaterThan(third, 1000, "past two files of forty lines")

        // The reader scrolls back into the second file, and its row lights.
        scroll.contentView.scroll(to: NSPoint(x: 0, y: third - 200))
        scroll.reflectScrolledClipView(scroll.contentView)
        try await Task.sleep(for: .milliseconds(400))
        XCTAssertLessThan(scroll.documentVisibleRect.minY, third)
        XCTAssertEqual(following.current, "f/1")

        // A folded file opens, its head at the top.
        await pick(3, in: window)
        XCTAssertFalse(page.folded.contains(3), "the file picked is unfolded")
        XCTAssertEqual(following.current, "f/3")
        XCTAssertGreaterThan(scroll.documentVisibleRect.minY, third + 500, "the folded file's head came to the top")

        // The last files are shorter than the page, so the row stays on the
        // one picked though its head can't reach the top.
        await pick(5, in: window)
        XCTAssertEqual(following.current, "f/5")
    }

    /// Presses the list's row for a file: the files stand under the bar, in
    /// no folder, so with no heading between them.
    private func pick(_ file: Int, in window: NSWindow) async {
        let y = Metrics.bar + 6 + 26 * CGFloat(file) + 13
        let top = window.contentView?.frame.height ?? Self.size.height
        for type in [NSEvent.EventType.leftMouseDown, .leftMouseUp] {
            let event = NSEvent.mouseEvent(
                with: type, location: NSPoint(x: Self.size.width - 120, y: top - y), modifierFlags: [],
                timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber, context: nil,
                eventNumber: 0, clickCount: 1, pressure: type == .leftMouseDown ? 1 : 0)
            if let event { window.sendEvent(event) }
            try? await Task.sleep(for: .milliseconds(50))
        }
        try? await Task.sleep(for: .milliseconds(500))
    }

    private static func scrolls(_ view: NSView?) -> [NSScrollView] {
        guard let view else { return [] }
        return (view as? NSScrollView).map { [$0] } ?? view.subviews.flatMap(scrolls)
    }

    nonisolated static func head(_ file: Int, folded: Bool) -> ReviewRow {
        ReviewRow(
            key: "f/\(file)",
            of: .file(ReviewFileHead(
                path: "\(file).rs", oldPath: nil, status: .modified, added: 40, removed: 0, binary: false,
                language: "", flags: [], folded: folded, changedSinceLast: false, inChange: true, comments: 0,
                outline: [])))
    }

    nonisolated static func line(_ file: Int, _ number: UInt32) -> ReviewRow {
        ReviewRow(
            key: "l/\(file)/\(number)",
            of: .line(ReviewCodeLine(
                path: "\(file).rs", kind: .added, oldLine: nil, newLine: number, text: "let x = \(number);", runs: [],
                commented: false, extra: false)))
    }
}
