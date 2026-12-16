import AmuxAppCore
import AppKit
import SwiftUI
import XCTest

@testable import AmuxMacScreens

/// Another chat comes at once, with its own tool window open or shut: only
/// opening or shutting the tools slides. A chat's messages once slid over
/// to make way for the card as the chat was opened.
///
/// The app's window on a daemon of the test's own, past the edge of every
/// display.
@MainActor
final class ChatSwitch: XCTestCase {
    private var desk: LiveDesk?

    override func setUp() async throws {
        NSApplication.shared.setActivationPolicy(.accessory)
    }

    override func tearDown() async throws {
        desk?.stop()
        desk = nil
    }

    func testAChatComesAtOnce() async throws {
        let answer = (1...12).map { "Line \($0) of what the agent found, long enough to wrap where the column ends. " }
        let desk = try await LiveDesk(steps: #"{"text": {"chunks": \#(json(answer))}}, "turn_end""#)
        self.desk = desk
        let shut = try await desk.startAgent(saying: "Look around")
        try await desk.idle(shut)
        let open = try await desk.startAgent(saying: "Look around too")
        try await desk.idle(open)
        let window = try await desk.window(size: CGSize(width: 1512, height: 900))
        desk.doing.press(desk.mirror.frame.menu.tools)
        try await until("the tools open beside the second chat") { desk.mirror.frame.tools?.open == true }
        // Each chat has been drawn once, as any the person goes back to has.
        desk.send(.openChat(shut.id))
        try await until("the first chat drawn") { self.sample(window, shut.id) != nil }
        try await Task.sleep(for: .milliseconds(600))

        var shutSeen: [Sample] = [], openSeen: [Sample] = []
        for _ in 1...2 {
            openSeen += try await positions(of: open.id, window, desk)
            shutSeen += try await positions(of: shut.id, window, desk)
        }
        XCTAssertEqual(Set(shutSeen).count, 1, "the chat with its tools shut moves as it comes: \(shutSeen)")
        XCTAssertEqual(Set(openSeen).count, 1, "the chat with its tools open moves as it comes: \(openSeen)")
        XCTAssertNotEqual(shutSeen.first, openSeen.first, "the tools beside one chat make no difference")
    }

    private struct Sample: Hashable {
        let rows: CGRect
        let reply: CGRect
    }

    /// Where the chat stands in each frame after it is opened.
    private func positions(of chat: ChatId, _ window: NSWindow, _ desk: LiveDesk) async throws -> [Sample] {
        desk.send(.openChat(chat))
        let start = ProcessInfo.processInfo.systemUptime
        var seen: [Sample] = []
        while ProcessInfo.processInfo.systemUptime - start < 0.6 {
            try await Task.sleep(for: .milliseconds(2))
            guard let now = sample(window, chat), now != seen.last else { continue }
            seen.append(now)
        }
        return seen
    }

    /// Where `chat`'s rows and its reply box stand, once it is the chat on
    /// screen.
    private func sample(_ window: NSWindow, _ chat: ChatId) -> Sample? {
        guard let desk, desk.mirror.frame.chat == chat, let mirror = desk.mirror.chat else { return nil }
        let feed = desk.app.feeds.kept(mirror, desk: desk.doing).feed
        guard feed.window === window, let row = feed.documentView?.subviews.first(where: { !$0.isHidden }),
            let reply = views(under: window.contentView).compactMap({ $0 as? NSTextView }).first(where: \.isEditable)
        else { return nil }
        return Sample(
            rows: row.convert(row.bounds, to: nil).integral, reply: reply.convert(reply.bounds, to: nil).integral)
    }
}
