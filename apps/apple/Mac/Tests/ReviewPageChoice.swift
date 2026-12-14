import AmuxCore
import AmuxFixtures
import AmuxValues
import Foundation
import XCTest

/// The tool window draws the agent's review as its chat hands it over.
@MainActor
final class ReviewPageChoice: XCTestCase {
    func testTheReviewIsDrawnOpeningUntilTheDeviceAnswers() {
        let model = ChatModel(source: Silent(), loadingHintAfter: .zero)
        let chat = MacChat(model: model, host: "this Mac")
        chat.openReviewPage()
        XCTAssertEqual(chat.reviewPage?.page.opening, true)
        model.apply(ChatDelta(
            chat: 1, keys: nil, rows: [], frame: nil, ask: nil, overview: nil, settings: nil, agents: nil,
            review: StillReview.flake(), keptDraft: nil))
        XCTAssertEqual(chat.reviewPage?.page.header?.snapshot, StillReview.snapshot)
    }
}

/// A chat that holds nothing and answers nothing: the page reaches the
/// model only through the deltas a test hands it.
private final class Silent: ChatSource {
    func opening() -> ChatDelta {
        ChatDelta(
            chat: 1,
            keys: .reload([]),
            rows: [],
            frame: nil,
            ask: nil,
            overview: nil,
            settings: nil,
            agents: nil,
            review: nil,
            keptDraft: nil)
    }
    func follow(_ following: Bool) {}
    func rows(for keys: [String]) -> [Row] { [] }
    func send(_ draft: Draft) async -> Result<SendOutcome, RuntimeFailure> { .failure(RuntimeFailure("silent")) }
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
        .failure(RuntimeFailure("silent"))
    }
    func blob(_ hash: [UInt8]) -> Data? { nil }
}
