import AmuxAppCore
import AmuxMirror
import AppKit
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

    /// Lines picked are let go by Escape, whether the keys are on the code or
    /// nowhere, and by the bar's cross. The comments waiting above the
    /// message are discarded by theirs, once, after asking.
    func testWhatIsPickedAndWhatWaitsCanBeLetGo() async throws {
        let desk = try await LiveDesk(steps: #"{"text": {"chunks": ["Ready."]}}, "turn_end""#)
        self.desk = desk
        let binary = URL(filePath: "/usr/bin/git")
        let git = [
            "-c", "user.name=T", "-c", "user.email=t@example.com", "-c", "commit.gpgsign=false", "-C",
            desk.folder.path,
        ]
        ScratchDaemon.run(binary, git + ["init", "-q", "-b", "main"], environment: [:])
        ScratchDaemon.run(binary, git + ["commit", "-q", "--allow-empty", "-m", "Begin"], environment: [:])
        try "let x = 1;\nlet y = 2;\n".write(
            to: desk.folder.appending(path: "a.rs"), atomically: true, encoding: .utf8)
        let chat = try await desk.startAgent(inRepository: true)
        let window = try await desk.window(size: CGSize(width: 1400, height: 760))
        try await desk.idle(chat)
        desk.send(.tools(chat.id, .open(.review)))
        let feed = try await desk.value("the review drawn") {
            views(under: window.contentView).lazy.compactMap { $0 as? ReviewFeedView }.first { $0.window != nil }
        }
        let line = try await desk.value("a line of code") {
            chat.review.first { if case .line = $0.of { true } else { false } }?.key
        }
        func picked() -> Bool { chat.parts.review?.page?.picked != nil }
        func cross(_ label: String) throws -> MacButton {
            try XCTUnwrap(
                views(under: window.contentView).lazy.compactMap { $0 as? MacButton }
                    .first { $0.accessibilityLabel() == label && !$0.isHiddenOrHasHiddenAncestor }, label)
        }
        func pickLine() async throws {
            desk.send(.act(.review(chat.id, .select(line))))
            try await until("a line picked") { picked() }
            try await settle()
        }

        for holder in [feed, nil] {
            try await pickLine()
            XCTAssertTrue(window.makeFirstResponder(holder))
            escape(window)
            try await until("Escape lets it go") { !picked() }
        }
        try await pickLine()
        XCTAssertTrue(try cross("Cancel").accessibilityPerformPress())
        try await until("the cross lets it go") { !picked() }

        desk.send(.act(.review(chat.id, .commentOn(line))))
        let writing = try await desk.value("a comment begun") { chat.parts.review?.page?.writing }
        desk.type("Why?", into: .reviewComment(chat.id), given: writing.field)
        let save = try await desk.value("its words") { chat.parts.review?.page?.writing?.save.ready }
        desk.send(.act(save))
        try await until("one comment waiting") { chat.composerStatic.comments?.comments == 1 }
        try await settle()
        XCTAssertTrue(try cross("Discard Drafts").accessibilityPerformPress())
        let sheet = try await desk.value("it asks first") { window.attachedSheet }
        XCTAssertEqual(window.sheets.count, 1)
        let discard = try XCTUnwrap(
            views(under: sheet.contentView).lazy.compactMap { $0 as? NSButton }.first { $0.title == "Discard Drafts" })
        discard.performClick(nil)
        try await until("none waiting") { chat.composerStatic.comments == nil }
    }

    private func escape(_ window: NSWindow) {
        window.sendEvent(
            NSEvent.keyEvent(
                with: .keyDown, location: .zero, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
                windowNumber: window.windowNumber, context: nil, characters: "\u{1b}",
                charactersIgnoringModifiers: "\u{1b}", isARepeat: false, keyCode: 53)!)
    }

    /// Clicks the list's row for `file`, found by what it says aloud.
    private func pick(_ file: String, in window: NSWindow) async throws {
        let row = try await XCTUnwrap(desk).value("the list's row for \(file)") {
            views(under: window.contentView).first {
                $0.window != nil && $0.isAccessibilityElement()
                    && $0.accessibilityLabel()?.hasPrefix("\(file),") == true
            }
        }
        let frame = row.convert(row.bounds, to: nil)
        try await click(window, at: NSPoint(x: frame.midX, y: frame.midY))
    }

    private func settle() async throws {
        try await Task.sleep(for: .milliseconds(500))
    }
}
