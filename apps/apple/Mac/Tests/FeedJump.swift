import AmuxCore
import AmuxMacScreens
import AmuxValues
import AmuxWords
import AppKit
import SwiftUI
import XCTest

/// The way back to the newest row: after the jump the feed stands at the
/// bottom and follows, through the heights it corrects and the rows that
/// arrive; the person scrolling up leaves it again, and the button that
/// takes them back is offered again.
@MainActor
final class FeedJump: XCTestCase {
    private var stage: Stage?

    override func tearDown() async throws {
        stage?.close()
        stage = nil
    }

    func testAJumpPinsTheFeedToTheBottomAndScrollingUpOffersItAgain() async throws {
        let model = ChatModel(source: Held(rows: (1...120).map(Self.row)), loadingHintAfter: .zero)
        let chat = MacChat(model: model, host: "this Mac")
        let feed = ChatFeedView()
        let stage = Stage(ChatPane(chat: chat, row: nil, feed: feed), size: CGSize(width: 900, height: 640))
        self.stage = stage
        stage.window.setFrameOrigin(NSPoint(x: -20000, y: -20000))
        XCTAssertEqual(stage.window.frame.origin.x, -20000, "the window stays past the edge of every display")
        stage.window.orderBack(nil)

        try await until("the feed opens at its newest row") { feed.documentView!.frame.height > 2_000 }
        XCTAssertTrue(chat.following)
        XCTAssertLessThanOrEqual(feed.aboveBottom, 0.5)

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

        // Rows arriving, and a row growing, while the reader follows: the
        // list moves itself and keeps the bottom.
        model.apply(Self.arrival((121...124).map(Self.row)))
        try await settle()
        XCTAssertTrue(chat.following)
        XCTAssertLessThanOrEqual(feed.aboveBottom, 0.5, "arrivals keep the bottom")
        model.apply(Self.arrival([Self.row(125, words: 60)]))
        try await settle()
        XCTAssertLessThanOrEqual(feed.aboveBottom, 0.5, "a tall arrival keeps the bottom")

        // Scrolling up again brings the button back.
        for _ in 0..<4 {
            ReaderWheel.scroll(feed, up: 120)
            try await frame()
        }
        XCTAssertFalse(chat.following, "the person's scroll leaves the bottom again")
        XCTAssertGreaterThan(feed.aboveBottom, FeedJump.slack)
        try await settle()
        XCTAssertEqual(NewestOffer.of(chat), .arrow, "and the way back is offered again")
    }

    func testAScrollUpWithinTheSlackStillFollowsAndABottomReachedFollowsAgain() async throws {
        let model = ChatModel(source: Held(rows: (1...60).map(Self.row)), loadingHintAfter: .zero)
        let chat = MacChat(model: model, host: "this Mac")
        let feed = ChatFeedView()
        let stage = Stage(ChatPane(chat: chat, row: nil, feed: feed), size: CGSize(width: 900, height: 640))
        self.stage = stage
        stage.window.setFrameOrigin(NSPoint(x: -20000, y: -20000))
        stage.window.orderBack(nil)
        try await until("the feed opens at its newest row") { feed.documentView!.frame.height > 1_000 }

        ReaderWheel.scroll(feed, up: 10)
        XCTAssertTrue(chat.following, "within a thumb's slack of the bottom the reader still follows")
        ReaderWheel.scroll(feed, up: 300)
        XCTAssertFalse(chat.following)
        ReaderWheel.scroll(feed, up: -400)
        XCTAssertTrue(chat.following, "the person bringing the bottom back follows at once")
    }

    // MARK: - Helpers

    private static let slack: CGFloat = 24

    private func frame() async throws {
        try await Task.sleep(for: .milliseconds(16))
    }

    /// Past the reader's rest after a wheel tick, and a few frames more.
    private func settle() async throws {
        try await Task.sleep(for: .milliseconds(400))
    }

    private func until(_ what: String, within seconds: TimeInterval = 10, _ check: () -> Bool) async throws {
        let deadline = Date().addingTimeInterval(seconds)
        while !check() {
            guard Date() < deadline else { return XCTFail("timed out waiting for \(what)") }
            try await Task.sleep(for: .milliseconds(20))
        }
    }

    private static func row(_ n: Int) -> Row { row(n, words: n % 7 == 0 ? 40 : 8) }

    private static func row(_ n: Int, words: Int) -> Row {
        let text = (0..<words).map { "word\($0 + n)" }.joined(separator: " ")
        return Row(
            id: "m\(n)", order: UInt64(n), atMs: 0,
            kind: .prose(text: [.text(Markdown(words: text))], streaming: false, workingNote: false),
            placement: .own, collapsed: false, attention: false, decision: nil, group: nil, opens: nil, parent: nil, run: nil, turn: nil)
    }

    private static func arrival(_ rows: [Row]) -> ChatDelta {
        ChatDelta(
            chat: 1, rows: rows, agents: nil, ask: nil, frame: nil, keptDraft: nil,
            keys: .edges(above: rows.map(\.id), below: [], dropped: 0), overview: nil, review: nil, settings: nil)
    }
}

/// A chat holding its rows and answering nothing; what arrives reaches the
/// model through the deltas a test hands it.
private final class Held: ChatSource, @unchecked Sendable {
    let rows: [Row]

    init(rows: [Row]) { self.rows = rows }

    func opening() -> ChatDelta {
        ChatDelta(
            chat: 1, rows: rows, agents: nil, ask: nil, frame: Held.frame, keptDraft: nil,
            keys: .reload(rows.map(\.id)), overview: nil, review: nil, settings: nil)
    }

    static let frame = ChatFrame(
        agent: AgentKey(host: [1], agent: [2]), name: "a",
        provider: ProviderLabel(provider: "claude", name: "Claude"),
        capabilities: Capabilities(
            stopsJob: true, switchesBack: false, attachable: false, resumable: true, sendsNow: true, images: true,
            files: true, passesUnknownCommands: true), phase: .idle,
        composer: ComposerView(mode: .send, switchedAway: false, activity: nil),
        controls: ControlsSummary(effort: nil, mode: nil, model: nil, permission: nil), connection: .live,
        caughtUp: true, hasOlder: false, arrivalsHeld: false, queue: [], underway: [], refused: [], askInput: nil,
        context: nil, ended: nil, git: nil, reviewChip: nil, signIn: nil)

    func follow(_ following: Bool) {}
    func rows(for keys: [String]) -> [Row] { rows.filter { keys.contains($0.id) } }
    func send(_ draft: Draft) async -> Result<SendOutcome, RuntimeFailure> { .failure(RuntimeFailure("held")) }
    func answer(_ ask: String, choice: Int, note: String?) async -> ActOutcome? { nil }
    func answer(_ ask: String, responses: [QuestionResponse]) async -> ActOutcome? { nil }
    func replyInstead(_ ask: String, text: String, soFar: [QuestionResponse]) async -> ActOutcome? { nil }
    func toggleRun(_ member: String) {}
    func toggleGroup(_ member: String) {}
    func foldTurns(_ on: Bool) {}
    func toggleTurn(_ end: String) {}
    func answerForm(_ ask: String, values: [FormValue]) async -> ActOutcome? { nil }
    func withdraw(_ input: [UInt8]) async -> ActOutcome? { nil }
    func draft(of input: [UInt8]) -> Draft? { nil }
    func sendNow(_ input: [UInt8]) async -> ActOutcome? { nil }
    func resend(_ input: [UInt8]) async -> SendOutcome? { nil }
    func discard(_ input: [UInt8]) {}
    func interrupt() async -> ActOutcome? { nil }
    func stopJob(_ key: String) async -> ActOutcome? { nil }
    func change(_ setting: SettingChange) async -> ActOutcome? { nil }
    func resume(with draft: Draft) async -> ActOutcome? { nil }
    func pageOlder(_ rows: UInt32) async -> PageOutcome? { nil }
    func attachmentRefusal(name: String, mime: String, size: Int) -> String? { nil }
    func putBlob(_ data: Data, name: String, mime: String) async -> Result<BlobRef, RuntimeFailure> {
        .failure(RuntimeFailure("held"))
    }
    func blob(_ hash: [UInt8]) -> Data? { nil }
    func openOverview(_ comparison: Comparison) async -> Result<Overview, RuntimeFailure> {
        .failure(RuntimeFailure("held"))
    }
}
