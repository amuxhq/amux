import AmuxCore
import AmuxValues
import AppKit
import SwiftUI
import XCTest

@testable import AmuxMacScreens

/// The ruler in the chat's margin, over the app's own model and feed: a
/// mark for every message the person sent, loaded or not, one of them lit,
/// and each a way to its message.
@MainActor
final class MessageRulerWalk: XCTestCase {
    private var stage: Stage?

    override func tearDown() async throws {
        stage?.close()
        stage = nil
    }

    func testEveryMessageHasAMarkInTheFrameTheRowsCameIn() async throws {
        let (_, _, feed) = open(Paged(messages: 160, held: 20))
        // The first pass that places a row has the whole chat's marks.
        try await until("the rows placed") { !feed.documentView!.subviews.isEmpty }
        XCTAssertEqual(feed.ruler.orders.count, 160)
        XCTAssertEqual(feed.ruler.lit, Paged.order(160), "the newest is read at the end of the chat")
    }

    func testAChatOfTwoMessagesHasNoRuler() async throws {
        let (_, _, feed) = open(Paged(messages: 2, held: 2))
        try await until("the rows placed") { !feed.documentView!.subviews.isEmpty }
        XCTAssertNil(feed.ruler.middle(of: Paged.order(1)))
        XCTAssertNil(feed.hitTest(CGPoint(x: 10, y: 300)) as? MessageRuler)
    }

    func testPointingLightsOneMarkAndClickingGoesToItsMessage() async throws {
        let (_, chat, feed) = open(Paged(messages: 40, held: 40))
        try await until("the rows placed") { feed.documentView!.frame.height > 2_000 }
        let ruler = feed.ruler
        let place = try XCTUnwrap(ruler.middle(of: Paged.order(8)))

        ruler.point(at: place)
        XCTAssertEqual(ruler.lit, Paged.order(8))
        XCTAssertEqual(ruler.shownCard, Paged.order(8))
        try await until("the message read") { chat.messageCard(Paged.order(8)) != nil }
        ruler.leave()
        XCTAssertEqual(ruler.lit, Paged.order(40), "back to the one being read")
        XCTAssertNil(ruler.shownCard)

        ruler.pick(at: place)
        XCTAssertNil(ruler.shownCard, "the card is not left over what it went to")
        try await until("the message near the top") { near(feed, 8) }
        ruler.leave()
        XCTAssertEqual(ruler.lit, Paged.order(8))
        XCTAssertFalse(chat.following)
    }

    func testAMessageFarAboveWhatIsLoadedIsReachedWithTheLightOnItMeanwhile() async throws {
        let source = Paged(messages: 160, held: 20)
        let (_, _, feed) = open(source)
        try await until("the rows placed") { !feed.documentView!.subviews.isEmpty }
        feed.ruler.go(Paged.order(3))
        try await until("the light on it") { feed.ruler.lit == Paged.order(3) }
        XCTAssertNil(feed.top(of: "p3"), "not here yet")
        source.release()
        try await until("the message near the top") { near(feed, 3) }
        XCTAssertEqual(feed.ruler.orders.count, 160, "no mark came or went")
        XCTAssertEqual(feed.ruler.lit, Paged.order(3))
    }

    func testAMessageAnotherDeviceHasSaysTheDeviceIsOutOfReach() async throws {
        let source = Paged(messages: 160, held: 20)
        source.away = true
        let (_, chat, feed) = open(source)
        try await until("the rows placed") { !feed.documentView!.subviews.isEmpty }
        feed.ruler.go(Paged.order(3))
        source.release()
        try await until("why not") { chat.notice == "Can’t reach Studio for older messages" }
        XCTAssertEqual(feed.ruler.orders.count, 160, "every mark stays")
        try await until("the light back") { feed.ruler.lit == Paged.order(160) }
    }

    func testGoingToTheNewestOnTheWayToAMessageGivesItUp() async throws {
        let source = Paged(messages: 160, held: 20)
        let (_, chat, feed) = open(source)
        try await until("the rows placed") { !feed.documentView!.subviews.isEmpty }
        feed.ruler.go(Paged.order(3))
        chat.jumpToNewest()
        source.release()
        try await until("the page in") { chat.marks.first?.row != nil }
        try await settle()
        XCTAssertTrue(chat.following)
        XCTAssertEqual(feed.ruler.lit, Paged.order(160), "the page that came moved nobody")
    }

    func testAReaderWhoNeverGetsThereFollowsAsBefore() async throws {
        let source = Paged(messages: 160, held: 20)
        source.away = true
        let (_, chat, feed) = open(source)
        try await until("the rows placed") { !feed.documentView!.subviews.isEmpty }
        feed.ruler.go(Paged.order(3))
        feed.ruler.go(Paged.order(5))
        XCTAssertFalse(chat.following)
        source.release()
        source.release()
        try await until("why not") { chat.notice != nil }
        XCTAssertTrue(chat.following, "still at the newest row, after two tries")
    }

    func testTheGlideEndsAtTheMessageWhateverTheRowsOnTheWayMeasure() async throws {
        let (_, chat, feed) = open(Paged(messages: 40, held: 40))
        try await until("the rows placed") { feed.documentView!.frame.height > 2_000 }
        chat.reading(atNewest: false)
        let start = try XCTUnwrap(feed.top(of: "p34"))
        feed.beginGlide(to: .init(item: .row("p34"), below: ChatFeedView.landing))
        var tops: [CGFloat] = []
        for frame in 0..<20 {
            feed.glideOn(from: Double(frame) / 60, to: Double(frame + 1) / 60)
            tops.append(try XCTUnwrap(feed.top(of: "p34")))
        }
        XCTAssertLessThan(start, 0)
        XCTAssertEqual(tops, tops.sorted(), "one way, with no jump back")
        XCTAssertTrue(tops.contains { $0 > start + 1 && $0 < ChatFeedView.landing - 1 }, "over several frames")
        XCTAssertTrue(near(feed, 34), "\(tops)")
    }

    func testVoiceOverReachesTheMessagesByName() async throws {
        let (_, chat, feed) = open(Paged(messages: 40, held: 40))
        try await until("the rows placed") { feed.documentView!.frame.height > 2_000 }
        let list = try XCTUnwrap(feed.accessibilityChildren()?.compactMap { $0 as? MessageRuler }.first)
        let marks = try XCTUnwrap(list.accessibilityChildren() as? [NSAccessibilityElement])
        XCTAssertEqual(marks.count, 40)
        try await until("its name") { marks[7].accessibilityLabel()?.contains("message 8") ?? false }
        XCTAssertTrue(marks[7].accessibilityPerformPress())
        try await until("the message near the top") { near(feed, 8) }
        XCTAssertFalse(chat.following)
    }

    func testStepsGoToTheTopOfTheMessageBeingReadThenBackAMessageEach() async throws {
        let (_, _, feed) = open(Paged(messages: 40, held: 40, answer: 900))
        try await until("the rows placed") { feed.documentView!.frame.height > 2_000 }
        try await settle()
        XCTAssertLessThan(feed.top(of: "p40") ?? 0, 0, "the end of a long answer, its question above")

        feed.step(1)
        try await settle()
        XCTAssertLessThan(feed.top(of: "p40") ?? 0, 0, "nothing after the last answer, and no way back from it")
        feed.step(-1)
        try await until("the question of the answer being read") { near(feed, 40) }
        feed.step(-1)
        feed.step(-1)
        feed.step(-1)
        try await until("three quick presses, three messages") { near(feed, 37) }
        XCTAssertEqual(feed.ruler.lit, Paged.order(37))
        feed.step(1)
        try await until("and one forward") { near(feed, 38) }

        // Part way down its answer, back is first to its question.
        try await settle()
        ReaderWheel.scroll(feed, up: -400)
        try await settle()
        XCTAssertEqual(feed.ruler.lit, Paged.order(38))
        feed.step(-1)
        try await until("its question") { near(feed, 38) }
    }

    func testAMessageArrivingAddsItsMarkWithItsRow() async throws {
        let source = Paged(messages: 5, held: 5)
        let (model, _, feed) = open(source)
        try await until("the rows placed") { !feed.documentView!.subviews.isEmpty }
        model.apply(source.arrival())
        try await until("its row") { feed.top(of: "p6") != nil }
        XCTAssertEqual(feed.ruler.orders, (1...6).map(Paged.order))
        XCTAssertEqual(feed.ruler.lit, Paged.order(6))
    }

    // MARK: - Helpers

    private func open(_ source: Paged) -> (ChatModel, MacChat, ChatFeedView) {
        let model = ChatModel(source: source, loadingHintAfter: .zero)
        source.model = model
        let chat = MacChat(model: model, host: "Studio")
        let feed = ChatFeedView()
        let stage = Stage(ChatPane(chat: chat, row: nil, feed: feed), size: CGSize(width: 900, height: 700))
        self.stage = stage
        stage.window.setFrameOrigin(NSPoint(x: -20000, y: -20000))
        XCTAssertEqual(stage.window.frame.origin.x, -20000, "the window stays past the edge of every display")
        stage.window.orderBack(nil)
        return (model, chat, feed)
    }

    /// Whether message `n` stands where a message gone to is put.
    private func near(_ feed: ChatFeedView, _ n: Int) -> Bool {
        feed.top(of: "p\(n)").map { abs($0 - ChatFeedView.landing) <= 1 } ?? false
    }

    private func settle() async throws {
        try await Task.sleep(for: .milliseconds(400))
    }

    private func until(_ what: String, within seconds: TimeInterval = 10, _ check: () -> Bool) async throws {
        let deadline = Date().addingTimeInterval(seconds)
        while !check() {
            guard Date() < deadline else { throw NeverSaw(what) }
            try await Task.sleep(for: .milliseconds(5))
        }
    }
}

/// A chat of the person's messages, each with an answer, of which it holds
/// the newest few until it is paged back through.
final class Paged: ChatSource, @unchecked Sendable {
    private let messages: Int
    private let words: Int
    private var held: Int
    private let gate = AsyncStream<Void>.makeStream()
    /// The device with the rest cannot be reached.
    var away = false
    @MainActor weak var model: ChatModel?

    init(messages: Int, held: Int, answer words: Int = 30) {
        self.messages = messages
        self.held = held
        self.words = words
    }

    static func order(_ n: Int) -> UInt64 { UInt64(n * 10) }

    /// Lets a page asked for come.
    func release() { gate.continuation.yield() }

    private func rows(_ numbers: ClosedRange<Int>) -> [Row] {
        numbers.flatMap { n in
            [
                Self.row("p\(n)", Self.order(n), .prompt(text: Self.words("message \(n)"), steered: false)),
                Self.row(
                    "a\(n)", Self.order(n) + 1,
                    .prose(
                        text: Self.words((0..<words).map { "word\($0)" }.joined(separator: " ")), streaming: false,
                        workingNote: false)),
            ]
        }
    }

    private static func words(_ text: String) -> [ProsePart] { [.text(Markdown(words: text))] }

    private static func row(_ id: String, _ order: UInt64, _ kind: RowKind) -> Row {
        Row(
            id: id, order: order, atMs: 0, kind: kind, run: nil, placement: .own, decision: nil, attention: false,
            opens: nil, group: nil, closing: nil)
    }

    private func marks(of messages: Int) -> [MessageMark] {
        (1...messages).map { MessageMark(order: Self.order($0), row: $0 > messages - held ? "p\($0)" : nil) }
    }

    private func delta(_ keys: KeysMoved, _ rows: [Row], marks: [MessageMark]) -> ChatDelta {
        ChatDelta(
            chat: 1, keys: keys, rows: rows, frame: Held.frame, ask: nil, overview: nil, settings: nil,
            agents: nil, review: nil, keptDraft: nil, marks: marks)
    }

    func opening() -> ChatDelta {
        let rows = rows((messages - held + 1)...messages)
        return delta(.reload(rows.map(\.id)), rows, marks: marks(of: messages))
    }

    /// One more message, and its answer.
    func arrival() -> ChatDelta {
        held += 1
        let rows = rows((messages + 1)...(messages + 1))
        let splice = Splice(after: "a\(messages)", removed: [], inserted: rows.map(\.id))
        return delta(.splices([splice]), rows, marks: marks(of: messages + 1))
    }

    func pageTo(_ order: UInt64) async -> PageOutcome? {
        for await _ in gate.stream { break }
        guard !away else { return .originUnreachable }
        let rows = rows(1...(messages - held))
        held = messages
        let splice = Splice(after: nil, removed: [], inserted: rows.map(\.id))
        let page = delta(.splices([splice]), rows, marks: marks(of: messages))
        await model?.apply(page)
        return .arrived(UInt32(rows.count))
    }

    func messages(_ orders: [UInt64]) async -> [MessageCard] {
        orders.map { MessageCard(order: $0, atMs: 0, text: "message \($0 / 10)", answer: "word0 word1") }
    }

    func follow(_ following: Bool) {}
    func rows(for keys: [String]) -> [Row] { [] }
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
}
