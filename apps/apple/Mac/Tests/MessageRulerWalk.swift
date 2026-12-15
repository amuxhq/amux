import AmuxAppCore
import AmuxMirror
import AppKit
import SwiftUI
import XCTest

@testable import AmuxMacScreens

/// The ruler in the chat's margin: a mark for every message the person
/// sent, one of them lit, and each a way to its message, by the pointer, by
/// VoiceOver and by the keys that step through them.
///
/// The app's window on a daemon of the test's own, past the edge of every
/// display, its chat a dozen messages long, each answered at length.
@MainActor
final class MessageRulerWalk: XCTestCase {
    private static let messages = 12
    private var desk: LiveDesk?
    private var mirror: ChatMirror?
    private var chat: CoreChat?
    private var feed: ChatFeedView?

    override func setUp() async throws {
        NSApplication.shared.setActivationPolicy(.accessory)
    }

    override func tearDown() async throws {
        desk?.stop()
        desk = nil
    }

    func testEveryMessageHasAMarkAndEachIsAWayToItsMessage() async throws {
        let (chat, feed) = try await open()
        let ruler = feed.ruler
        try await until("a mark a message") { ruler.orders.count == Self.messages }
        XCTAssertEqual(ruler.orders, chat.marks.map(\.order))
        XCTAssertEqual(ruler.lit, chat.marks.last?.order, "the newest is read at the end of the chat")

        // Pointing lights one mark and shows what was asked; leaving puts
        // the light back on the one being read.
        let eighth = chat.marks[7].order
        let place = try XCTUnwrap(ruler.middle(of: eighth))
        ruler.point(at: place)
        XCTAssertEqual(ruler.lit, eighth)
        XCTAssertEqual(ruler.shownCard, eighth)
        try await until("the message read") { chat.messageCard(eighth) != nil }
        ruler.leave()
        XCTAssertEqual(ruler.lit, chat.marks.last?.order, "back to the one being read")
        XCTAssertNil(ruler.shownCard)

        // Clicking goes to it.
        ruler.pick(at: place)
        XCTAssertNil(ruler.shownCard, "the card is not left over what it went to")
        try await until("the message near the top") { self.near(8) }
        ruler.leave()
        XCTAssertEqual(ruler.lit, eighth)
        XCTAssertFalse(chat.following)

        // VoiceOver reaches each by name.
        let list = try XCTUnwrap(feed.accessibilityChildren()?.compactMap { $0 as? MessageRuler }.first)
        let marks = try XCTUnwrap(list.accessibilityChildren() as? [NSAccessibilityElement])
        XCTAssertEqual(marks.count, Self.messages)
        try await until("its name") { marks[2].accessibilityLabel()?.contains("message 3") ?? false }
        XCTAssertTrue(marks[2].accessibilityPerformPress())
        try await until("the message near the top") { self.near(3) }
    }

    /// From a message gone to, Previous Message goes back a message at a
    /// time, however quick the presses, and Next Message the other way;
    /// each lands its message where a message gone to stands. They are
    /// pressed as the Go menu presses them.
    func testStepsGoBackAMessageEachHoweverQuickThePresses() async throws {
        let (chat, feed) = try await open()
        let desk = try XCTUnwrap(desk), mirror = try XCTUnwrap(mirror)
        func previous() { desk.doing.press(mirror.parts.ruler.previous) }
        func next() { desk.doing.press(mirror.parts.ruler.next) }
        try await settle()
        let last = Self.messages
        chat.go(to: chat.marks[last - 1].order)
        try await until("the last message") { self.near(last) }
        previous()
        previous()
        previous()
        try await until("three quick presses, three messages") { self.near(last - 3) }
        XCTAssertEqual(feed.ruler.lit, chat.marks[last - 4].order)
        next()
        try await until("and one forward") { self.near(last - 2) }
    }

    /// The glide to a message ends on it whatever the rows on the way
    /// measure, over several frames, and what is on screen moves one way
    /// only. The message itself may come no nearer in a frame: the rows
    /// between, measured as they come near, can be taller than was thought.
    func testTheGlideEndsAtTheMessageWhateverTheRowsOnTheWayMeasure() async throws {
        let (chat, feed) = try await open()
        try await settle()
        let id = row(Self.messages - 1)
        chat.reading(atNewest: false, at: nil)
        let start = try XCTUnwrap(feed.top(of: id))
        XCTAssertLessThan(start, 0)
        let height = feed.contentView.bounds.height
        feed.beginGlide(to: .init(item: .row(id), below: ChatFeedView.landing))
        var tops: [CGFloat] = []
        for frame in 0..<20 {
            let shown = chat.ids.first { feed.top(of: $0).map { (0..<height).contains($0) } ?? false }
            let before = shown.flatMap(feed.top(of:))
            feed.glideOn(from: Double(frame) / 60, to: Double(frame + 1) / 60)
            if let shown, let before, let after = feed.top(of: shown) {
                XCTAssertGreaterThanOrEqual(after, before - 0.5, "frame \(frame) moved what was on screen back")
            }
            tops.append(try XCTUnwrap(feed.top(of: id)))
        }
        XCTAssertTrue(tops.contains { $0 > start + 1 && $0 < ChatFeedView.landing - 1 }, "over several frames: \(tops)")
        XCTAssertTrue(near(Self.messages - 1), "\(tops)")
    }

    /// A message sent adds its mark with its row.
    func testAMessageSentAddsItsMarkWithItsRow() async throws {
        let (chat, feed) = try await open()
        let desk = try XCTUnwrap(desk), mirror = try XCTUnwrap(mirror)
        try await desk.say("One more", in: mirror)
        try await until("its row") { chat.marks.count == Self.messages + 1 && self.top(of: Self.messages + 1) != nil }
        XCTAssertEqual(feed.ruler.orders, chat.marks.map(\.order))
        XCTAssertEqual(feed.ruler.lit, chat.marks.last?.order)
    }

    // MARK: - Helpers

    /// The chat of a dozen messages and its answers, on screen, at its end.
    private func open() async throws -> (CoreChat, ChatFeedView) {
        let words = (0..<600).map { "word\($0)" }.joined(separator: " ")
        let answer = #"{"text": {"chunks": ["\#(words)"]}}, "turn_end""#
        let desk = try await LiveDesk(
            steps: Array(repeating: answer, count: Self.messages + 1).joined(separator: ", "))
        self.desk = desk
        let mirror = try await desk.startAgent(saying: "message 1")
        try await desk.idle(mirror)
        for n in 2...Self.messages {
            try await desk.say("message \(n)", in: mirror)
            try await desk.idle(mirror)
        }
        _ = try await desk.window(size: CGSize(width: 1100, height: 720))
        let (chat, feed) = desk.app.feeds.kept(mirror, desk: desk.doing)
        (self.mirror, self.chat, self.feed) = (mirror, chat, feed)
        try await until("every message marked and the newest placed") {
            chat.marks.count == Self.messages && self.top(of: Self.messages) != nil
        }
        return (chat, feed)
    }

    /// The row of message `n`, from 1.
    private func row(_ n: Int) -> String { chat?.marks[n - 1].row ?? "" }

    private func top(of n: Int) -> CGFloat? {
        guard let chat, chat.marks.count >= n, let row = chat.marks[n - 1].row else { return nil }
        return feed?.top(of: row)
    }

    /// Whether message `n` stands where a message gone to is put.
    private func near(_ n: Int) -> Bool {
        top(of: n).map { abs($0 - ChatFeedView.landing) <= 1 } ?? false
    }

    private func settle() async throws {
        try await Task.sleep(for: .milliseconds(400))
    }
}
