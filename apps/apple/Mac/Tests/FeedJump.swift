import AmuxAppCore
import AmuxMacScreens
import AmuxMirror
import AmuxValues
import AppKit
import SwiftUI
import XCTest

/// The way back to the newest row: after the jump the feed stands at the
/// bottom and follows, through the heights it corrects and the rows that
/// arrive; the person scrolling up leaves it again, and the button that
/// takes them back is offered again. And a turn opened under the reader
/// holds still while its work goes in and comes out.
///
/// The app's window on a daemon of the test's own, past the edge of every
/// display; the reader's wheel is handed to the feed.
@MainActor
final class FeedJump: XCTestCase {
    private var desk: LiveDesk?

    override func setUp() async throws {
        NSApplication.shared.setActivationPolicy(.accessory)
    }

    override func tearDown() async throws {
        desk?.stop()
        desk = nil
    }

    func testAJumpPinsTheFeedToTheBottomAndScrollingUpOffersItAgain() async throws {
        let desk = try await LiveDesk(
            steps: Self.answer(80) + ", \"turn_end\", " + Self.answer(30) + ", \"turn_end\"", chunkMs: 10)
        self.desk = desk
        let mirror = try await desk.startAgent(saying: "Tell me everything")
        _ = try await desk.window(size: CGSize(width: 1100, height: 720))
        try await desk.idle(mirror)
        let (chat, feed) = desk.app.feeds.kept(mirror, desk: desk.doing)

        try await until("the feed at its newest row") {
            (feed.documentView?.frame.height ?? 0) > 2_000 && feed.aboveBottom <= 0.5
        }
        XCTAssertTrue(chat.following)

        // The person scrolls up, a wheel tick at a time.
        for _ in 0..<10 {
            ReaderWheel.scroll(feed, up: 120)
            try await frame()
        }
        XCTAssertFalse(chat.following, "the person's scroll leaves the bottom")
        XCTAssertFalse(chat.newActivity)
        XCTAssertGreaterThan(feed.aboveBottom, 600)
        XCTAssertEqual(NewestOffer.of(chat), .arrow, "the round arrow offers the way back")

        chat.jumpToNewest()
        try await until("the jump lands") { feed.aboveBottom <= 0.5 }
        XCTAssertTrue(chat.following, "the jump follows the newest row again")
        try await settle()
        XCTAssertLessThanOrEqual(feed.aboveBottom, 0.5, "held at the bottom through the heights measured on the way")
        XCTAssertNil(NewestOffer.of(chat), "nothing is offered at the bottom")

        // An answer arriving while the reader follows: the list moves itself
        // and keeps the bottom.
        let held = feed.documentView?.frame.height ?? 0
        try await desk.say("Go on", in: mirror)
        try await desk.idle(mirror)
        try await settle()
        XCTAssertGreaterThan(feed.documentView?.frame.height ?? 0, held + 500, "the answer came")
        XCTAssertTrue(chat.following)
        XCTAssertLessThanOrEqual(feed.aboveBottom, 0.5, "arrivals keep the bottom")

        // Within a thumb's slack of the bottom the reader still follows; the
        // person bringing the bottom back follows at once.
        ReaderWheel.scroll(feed, up: 10)
        XCTAssertTrue(chat.following, "within the slack the reader still follows")
        ReaderWheel.scroll(feed, up: 300)
        XCTAssertFalse(chat.following)
        ReaderWheel.scroll(feed, up: -400)
        XCTAssertTrue(chat.following, "the bottom brought back follows at once")

        // Scrolling up again brings the button back.
        for _ in 0..<4 {
            ReaderWheel.scroll(feed, up: 120)
            try await frame()
        }
        XCTAssertFalse(chat.following, "the person's scroll leaves the bottom again")
        XCTAssertGreaterThan(feed.aboveBottom, 24)
        try await settle()
        XCTAssertEqual(NewestOffer.of(chat), .arrow, "and the way back is offered again")
    }

    /// The person, read a wheel tick above the newest row, clicks a finished
    /// turn's folded line. Its work goes in below the line, then comes out
    /// again; the line never moves on screen, nor does the row above it,
    /// and what came after it is pushed down.
    func testAClickedTurnLineStaysWhereItIsThroughOpeningAndClosing() async throws {
        let tool = #"{"tool": {"class": "exploration"}}"#
        let work = [#"{"text": {"chunks": ["working on it"]}}"#, #"{"text": {"chunks": ["nearly"]}}"#]
            + Array(repeating: tool, count: 12) + [#"{"text": {"chunks": ["All done."]}}"#, "\"turn_end\""]
        let desk = try await LiveDesk(steps: Self.answer(40) + ", \"turn_end\", " + work.joined(separator: ", "))
        self.desk = desk
        let mirror = try await desk.startAgent(saying: "Tell me everything")
        _ = try await desk.window(size: CGSize(width: 1100, height: 720))
        try await desk.idle(mirror)
        try await desk.say("Now do it", in: mirror)
        let (chat, feed) = desk.app.feeds.kept(mirror, desk: desk.doing)
        func line(_ id: String) -> TurnLine? {
            if case .turnLine(let line)? = chat.row(id)?.kind { return line }
            return nil
        }
        let id = try await desk.value("the second turn folded to its line") {
            chat.ids.last { line($0).map { $0.work && !$0.open } ?? false }
        }
        try await desk.idle(mirror)
        try await settle()
        ReaderWheel.scroll(feed, up: 120)
        try await settle()
        XCTAssertFalse(chat.following)
        let at = try XCTUnwrap(chat.ids.firstIndex(of: id))
        let (above, after) = (chat.ids[at - 1], chat.ids[at + 1])
        let lineTop = try XCTUnwrap(feed.top(of: id))
        XCTAssertTrue((0..<720).contains(lineTop), "the line is on screen")
        let aboveTop = try XCTUnwrap(feed.top(of: above))
        let afterTop = try XCTUnwrap(feed.top(of: after))
        let turn = try XCTUnwrap(line(id)).turn

        chat.toggleTurn(turn, at: id)
        try await until("the turn's work in") { line(id).map { $0.open && !$0.loading } ?? false }
        try await settle()
        XCTAssertGreaterThan(chat.ids.firstIndex(of: after) ?? 0, at + 1, "its work went in under it")
        XCTAssertEqual(feed.top(of: id) ?? .nan, lineTop, accuracy: 0.5, "opening moved the line")
        XCTAssertEqual(feed.top(of: above) ?? .nan, aboveTop, accuracy: 0.5, "opening moved the row above")
        XCTAssertGreaterThan(feed.top(of: after) ?? .nan, afterTop, "what came after is pushed down")

        chat.toggleTurn(turn, at: id)
        try await until("the turn folded again") { line(id).map { !$0.open } ?? false }
        try await settle()
        XCTAssertEqual(feed.top(of: id) ?? .nan, lineTop, accuracy: 0.5, "closing moved the line")
        XCTAssertEqual(feed.top(of: above) ?? .nan, aboveTop, accuracy: 0.5, "closing moved the row above")
    }

    // MARK: - Helpers

    /// An answer of `paragraphs` paragraphs, a chunk each, as a script's
    /// step.
    private static func answer(_ paragraphs: Int) -> String {
        let chunks = (1...paragraphs).map { n in
            "Paragraph \(n): " + (0..<(n % 7 == 0 ? 40 : 12)).map { "word\($0 + n)" }.joined(separator: " ")
                + "\n\n"
        }
        return #"{"text": {"chunks": \#(json(chunks))}}"#
    }

    private func frame() async throws {
        try await Task.sleep(for: .milliseconds(16))
    }

    /// Past the reader's rest after a wheel tick, and a few frames more.
    private func settle() async throws {
        try await Task.sleep(for: .milliseconds(400))
    }
}
