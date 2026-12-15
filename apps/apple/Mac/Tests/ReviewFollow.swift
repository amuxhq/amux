import AmuxAppCore
import AmuxMirror
import AppKit
import SwiftUI
import XCTest

@testable import AmuxMacScreens

/// The review beside its list of files: a file picked from the list comes
/// to the top with its changes showing, and the row lit is the file being
/// read, following the reader's scroll.
///
/// The app's window on a daemon of the test's own, its agent in a
/// repository of six new files of forty lines; the clicks are events handed
/// to the window, which sits past the edge of every display.
@MainActor
final class ReviewFollow: XCTestCase {
    private var desk: LiveDesk?

    override func setUp() async throws {
        NSApplication.shared.setActivationPolicy(.accessory)
    }

    override func tearDown() async throws {
        desk?.stop()
        desk = nil
    }

    func testAFilePickedComesToTheTopAndTheLitRowFollowsTheReader() async throws {
        let desk = try await LiveDesk(steps: #"{"text": {"chunks": ["Ready."]}}, "turn_end""#)
        self.desk = desk
        let git = [
            "-c", "user.name=T", "-c", "user.email=t@example.com", "-c", "commit.gpgsign=false", "-C",
            desk.folder.path,
        ]
        let binary = URL(filePath: "/usr/bin/git")
        ScratchDaemon.run(binary, git + ["init", "-q", "-b", "main"], environment: [:])
        ScratchDaemon.run(binary, git + ["commit", "-q", "--allow-empty", "-m", "Begin"], environment: [:])
        let lines = (1...40).map { "let x = \($0);" }.joined(separator: "\n") + "\n"
        for file in 0..<6 {
            try lines.write(to: desk.folder.appending(path: "\(file).rs"), atomically: true, encoding: .utf8)
        }
        let chat = try await desk.startAgent(inRepository: true)
        let window = try await desk.window(size: CGSize(width: 1400, height: 760))
        try await desk.idle(chat)
        desk.send(.tools(chat.id, .open(.review)))
        desk.send(.tools(chat.id, .wide(true)))
        try await until("the six files listed") { chat.parts.reviewMap.count == 6 }

        let feed = try await desk.value("the review drawn") {
            views(under: window.contentView).lazy.compactMap { $0 as? ReviewFeedView }
                .first { $0.window != nil && ($0.documentView?.frame.height ?? 0) > 2000 }
        }
        let following = try XCTUnwrap(feed.following)
        try await until("the first file, at the top") { following.current == "f/0.rs" }

        try await pick("2.rs", in: window)
        try await until("the file picked lit") { following.current == "f/2.rs" }
        try await settle()
        let third = feed.documentVisibleRect.minY
        XCTAssertGreaterThan(third, 1000, "past two files of forty lines")

        // The reader scrolls back into the second file, and its row lights.
        feed.contentView.scroll(to: NSPoint(x: 0, y: third - 200))
        feed.reflectScrolledClipView(feed.contentView)
        try await until("the second file lit") { following.current == "f/1.rs" }
        XCTAssertLessThan(feed.documentVisibleRect.minY, third)

        // The last files are shorter than the page, so the row stays on the
        // one picked though its head can't reach the top.
        try await pick("5.rs", in: window)
        try await settle()
        XCTAssertEqual(following.current, "f/5.rs")
    }

    /// Clicks the list's row for `file`, found by what it says aloud.
    private func pick(_ file: String, in window: NSWindow) async throws {
        let row = try XCTUnwrap(
            views(under: window.contentView).first {
                $0.window != nil && $0.isAccessibilityElement()
                    && $0.accessibilityLabel()?.hasPrefix("\(file),") == true
            }, "the list's row for \(file)")
        let frame = row.convert(row.bounds, to: nil)
        try await click(window, at: NSPoint(x: frame.midX, y: frame.midY))
    }

    private func settle() async throws {
        try await Task.sleep(for: .milliseconds(500))
    }
}
