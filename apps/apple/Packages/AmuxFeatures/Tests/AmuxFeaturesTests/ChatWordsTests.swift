import AmuxCore
import AmuxWords
import XCTest

@testable import AmuxFeatures

final class ChatWordsTests: XCTestCase {
    private func row(_ kind: RowKind, attention: Bool = false, decision: Decision? = nil) -> Row {
        Row(
            id: "k",
            order: 1,
            atMs: 0,
            kind: kind,
            run: nil,
            placement: .own,
            decision: decision,
            attention: attention,
            opens: nil,
            group: nil,
            closing: nil)
    }

    private func turnLine(
        _ outcome: TurnEnding, durationMs: Int64? = 91_000, loading: Bool = false, unreachable: Bool = false,
        failed: Bool = false
    ) -> TurnLine {
        TurnLine(
            turn: 1,
            durationMs: durationMs,
            outcome: outcome,
            work: true,
            open: false,
            loading: loading,
            unreachable: unreachable,
            failed: failed)
    }

    private func field(
        _ name: String, _ kind: FormFieldKind, required: Bool = false, initial: FormValue = .text("")
    ) -> FormField {
        FormField(name: name, title: name, description: "", required: required, kind: kind, initial: initial)
    }

    private var asked: [FormField] {
        [
            field("repo", .text(minLength: nil, maxLength: nil), required: true),
            field("count", .number(integer: true, minimum: 1, maximum: nil)),
            field("assign", .toggle, initial: .toggle(true)),
        ]
    }

    func testEveryNameProblemHasWords() {
        for problem in AgentNameProblem.allCases {
            XCTAssertFalse(ChatWords.nameProblem(problem).isEmpty, "\(problem)")
        }
    }

    // MARK: - Subagents
}
