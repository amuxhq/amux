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
        model.apply(Self.arrival((121...124).map(Self.row), after: "m120"))
        try await settle()
        XCTAssertTrue(chat.following)
        XCTAssertLessThanOrEqual(feed.aboveBottom, 0.5, "arrivals keep the bottom")
        model.apply(Self.arrival([Self.row(125, words: 60)], after: "m124"))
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

    func testAClickedTurnLineStaysWhereItIsThroughOpeningEachPageAndClosing() async throws {
        try await assertHeldThroughOpeningEachPageAndClosing("turn-line:1") {
            Self.turnLine("turn-line:1", open: $0, loading: $1)
        }
    }

    func testClickedEarlierWorkStaysWhereItIsThroughOpeningEachPageAndClosing() async throws {
        try await assertHeldThroughOpeningEachPageAndClosing("earlier-work:1") {
            Self.earlierWork("earlier-work:1", open: $0, loading: $1)
        }
    }

    /// The person clicks a turn's folded row (a finished turn's line, or a
    /// running turn's earlier work) near the bottom of a chat they follow.
    /// Its work goes in below the row, page by page, then comes out again;
    /// the row never moves on screen, nor do the rows above it, and what
    /// came after it is pushed down.
    private func assertHeldThroughOpeningEachPageAndClosing(
        _ line: String, fold: (_ open: Bool, _ loading: Bool) -> Row
    ) async throws {
        let rows = (1...40).map(Self.row) + [fold(false, false)] + (61...64).map(Self.row)
        let model = ChatModel(source: Held(rows: rows), loadingHintAfter: .zero)
        let chat = MacChat(model: model, host: "this Mac")
        let feed = ChatFeedView()
        let stage = Stage(ChatPane(chat: chat, row: nil, feed: feed), size: CGSize(width: 900, height: 640))
        self.stage = stage
        stage.window.setFrameOrigin(NSPoint(x: -20000, y: -20000))
        stage.window.orderBack(nil)
        try await until("the feed opens at its newest row") { feed.documentView!.frame.height > 1_000 }
        try await settle()
        XCTAssertTrue(chat.following)
        let lineTop = try XCTUnwrap(feed.top(of: line))
        XCTAssertTrue((0..<640).contains(lineTop), "the row is on screen")
        let aboveTop = try XCTUnwrap(feed.top(of: "m40"))
        let answerTop = try XCTUnwrap(feed.top(of: "m61"))
        let turn = try XCTUnwrap(model.cell(for: line).row?.foldedTurn, "the row folds a turn")

        chat.toggleTurn(turn, at: line)
        let first = (41...50).map(Self.row)
        model.apply(Self.splice([fold(true, true)] + first, inserted: first, after: line))
        try await settle()
        XCTAssertEqual(feed.top(of: line) ?? .nan, lineTop, accuracy: 0.5, "opening moved the row")
        XCTAssertEqual(feed.top(of: "m40") ?? .nan, aboveTop, accuracy: 0.5, "opening moved the row above")
        XCTAssertGreaterThan(feed.top(of: "m61") ?? .nan, answerTop, "what came after is pushed down")

        let second = (51...60).map(Self.row)
        model.apply(Self.splice([fold(true, false)] + second, inserted: second, after: "m50"))
        try await settle()
        XCTAssertEqual(model.ids.firstIndex(of: "m60").map { $0 + 1 }, model.ids.firstIndex(of: "m61"))
        XCTAssertEqual(feed.top(of: line) ?? .nan, lineTop, accuracy: 0.5, "a later page moved the row")
        XCTAssertEqual(feed.top(of: "m40") ?? .nan, aboveTop, accuracy: 0.5, "a later page moved the row above")

        chat.toggleTurn(turn, at: line)
        model.apply(Self.splice([fold(false, false)], removed: (first + second).map(\.id), after: line))
        try await settle()
        XCTAssertEqual(feed.top(of: line) ?? .nan, lineTop, accuracy: 0.5, "closing moved the row")
        XCTAssertEqual(feed.top(of: "m40") ?? .nan, aboveTop, accuracy: 0.5, "closing moved the row above")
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
            id: "m\(n)",
            order: UInt64(n),
            atMs: 0,
            kind: .prose(text: [.text(Markdown(words: text))], streaming: false, workingNote: false),
            run: nil,
            placement: .own,
            decision: nil,
            attention: false,
            opens: nil,
            group: nil,
            closing: nil)
    }

    /// A finished turn's line.
    private static func turnLine(_ id: String, open: Bool = false, loading: Bool = false) -> Row {
        Row(
            id: id,
            order: 41,
            atMs: 0,
            kind: .turnLine(TurnLine(
                turn: 1,
                durationMs: 91_000,
                outcome: .completed,
                work: true,
                open: open,
                loading: loading,
                unreachable: false,
                failed: false)),
            run: nil,
            placement: .own,
            decision: nil,
            attention: false,
            opens: nil,
            group: nil,
            closing: nil)
    }

    /// A running turn's earlier work, folded to its row.
    private static func earlierWork(_ id: String, open: Bool = false, loading: Bool = false) -> Row {
        Row(
            id: id,
            order: 41,
            atMs: 0,
            kind: .earlierWork(turn: 1, open: open, loading: loading, unreachable: false, failed: false),
            run: nil,
            placement: .own,
            decision: nil,
            attention: false,
            opens: nil,
            group: nil,
            closing: nil)
    }

    /// The feed's rows changing in the middle: `rows` handed over, and
    /// `removed` going and `inserted` landing after `after`.
    private static func splice(
        _ rows: [Row], inserted: [Row] = [], removed: [String] = [], after: String?
    ) -> ChatDelta {
        ChatDelta(
            chat: 1,
            keys: .splices([Splice(after: after, removed: removed, inserted: inserted.map(\.id))]),
            rows: rows,
            frame: nil,
            ask: nil,
            overview: nil,
            settings: nil,
            agents: nil,
            review: nil,
            keptDraft: nil)
    }

    /// Rows arriving after the newest, `after`, as a feed's splice.
    private static func arrival(_ rows: [Row], after: String?) -> ChatDelta {
        ChatDelta(
            chat: 1,
            keys: .splices([Splice(after: after, removed: [], inserted: rows.map(\.id))]),
            rows: rows,
            frame: nil,
            ask: nil,
            overview: nil,
            settings: nil,
            agents: nil,
            review: nil,
            keptDraft: nil)
    }
}

/// A chat holding its rows and answering nothing; what arrives reaches the
/// model through the deltas a test hands it.
private final class Held: ChatSource, @unchecked Sendable {
    let rows: [Row]

    init(rows: [Row]) { self.rows = rows }

    func opening() -> ChatDelta {
        ChatDelta(
            chat: 1,
            keys: .reload(rows.map(\.id)),
            rows: rows,
            frame: Held.frame,
            ask: nil,
            overview: nil,
            settings: nil,
            agents: nil,
            review: nil,
            keptDraft: nil)
    }

    static let frame = ChatFrame(
        agent: AgentKey(host: [1], agent: [2]),
        name: "a",
        provider: ProviderLabel(provider: "claude", name: "Claude"),
        capabilities: Capabilities(
            stopsJob: true, resumable: true, sendsNow: true, images: true,
            passesUnknownCommands: true),
        phase: .idle,
        exit: nil,
        composer: ComposerView(mode: .send, activity: nil),
        controls: ControlsSummary(model: nil, effort: nil, permission: nil, mode: nil),
        git: nil,
        context: nil,
        signIn: nil,
        connection: .live,
        caughtUp: true,
        hasOlder: false,
        arrivalsHeld: false,
        queue: [],
        underway: [],
        refused: [],
        askInput: nil,
        ended: nil,
        reviewChip: nil)

    func follow(_ following: Bool) {}
    func rows(for keys: [String]) -> [Row] { rows.filter { keys.contains($0.id) } }
    func send(_ draft: Draft) async -> Result<SendOutcome, RuntimeFailure> { .failure(RuntimeFailure("held")) }
    func answer(_ ask: String, choice: Int, note: String?) async -> ActOutcome? { nil }
    func answer(_ ask: String, responses: [QuestionResponse]) async -> ActOutcome? { nil }
    func replyInstead(_ ask: String, text: String, soFar: [QuestionResponse]) async -> ActOutcome? { nil }
    func toggleRun(_ member: String) {}
    func toggleGroup(_ member: String) {}
    func toggleTurn(_ turn: UInt64) {}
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
    func pageOlder() async -> PageOutcome? { nil }
    func attachmentRefusal(name: String, mime: String, size: Int) -> String? { nil }
    func putBlob(_ data: Data, name: String, mime: String) async -> Result<BlobRef, RuntimeFailure> {
        .failure(RuntimeFailure("held"))
    }
    func blob(_ hash: [UInt8]) -> Data? { nil }
    func readFile(_ link: FileLink) async -> Result<FilePage, RuntimeFailure> { .failure(RuntimeFailure("no")) }
    func openOverview(_ comparison: Comparison) async -> Result<Overview, RuntimeFailure> {
        .failure(RuntimeFailure("held"))
    }
}
