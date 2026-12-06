import AmuxFixtures
import AmuxValues
import Foundation
import Observation
import Synchronization
import XCTest
@testable import AmuxCore
@testable import AmuxWords

/// Code is coloured by the shared view through the bridge, drawn as it is
/// while unsettled and asked for again shortly, and kept once settled so a
/// block scrolled back into view does not cross the bridge again.
private func piece(_ text: String, _ kind: TokenKind) -> CodeRun {
    CodeRun(text: text, kind: kind)
}

private func tag(of kind: TokenKind) -> UInt32 {
    switch kind {
    case .plain: 0
    case .keyword: 1
    case .string: 2
    case .number: 3
    case .type: 4
    case .function: 5
    case .comment: 6
    case .inserted: 7
    case .deleted: 8
    }
}

private func packed(_ lines: [[CodeRun]], settled: Bool) -> HighlightedCode {
    var outLines: [[UInt32]] = []
    var hashes: [UInt32] = []
    for line in lines {
        var text = ""
        var spans: [UInt32] = []
        var offset: UInt32 = 0
        for run in line {
            text += run.text
            let len = UInt32(run.text.utf8.count)
            let end = offset + len
            if run.kind != .plain, len > 0 {
                spans.append(contentsOf: [offset, end, tag(of: run.kind)])
            }
            offset = end
        }
        outLines.append(spans)
        hashes.append(HighlightedCode.lineHash(text))
    }
    return HighlightedCode(lines: outLines, hashes: hashes, settled: settled)
}

@MainActor
final class CodeHighlightingTests: XCTestCase {
    /// A stand-in that answers unsettled until it has been asked `settleAt`
    /// times, and counts what it was asked.
    private final class Scripted: Sendable {
        let asked = Mutex(0)
        let settleAt: Int

        init(settleAt: Int) { self.settleAt = settleAt }

        var highlighting: CodeHighlighting {
            CodeHighlighting { request in
                let count = self.asked.withLock { asked in
                    asked += 1
                    return asked
                }
                guard case .block(let code, _, _) = request else { return nil }
                let settled = count >= self.settleAt
                return packed([[piece(code, settled ? .keyword : .plain)]], settled: settled)
            }
        }

        var count: Int { asked.withLock { $0 } }
    }

    func testAnUnsettledAnswerIsDrawnAndAskedForAgainUntilItSettles() async {
        let scripted = Scripted(settleAt: 3)
        let highlighting = scripted.highlighting
        let request = CodeHighlighting.Request.block(code: "fn", info: "rust", streaming: false)
        var drawn: [HighlightedCode?] = []
        await highlighting.follow(request) { drawn.append($0) }
        XCTAssertEqual(drawn.map { $0?.settled }, [false, false, true])
        XCTAssertEqual(drawn.last??.runs(["fn"]), [[piece("fn", .keyword)]])
        XCTAssertEqual(highlighting.kept(request)?.settled, true)
    }

    /// A kept answer is handed over at once without crossing again, so a
    /// view holds it too and still draws it once the keeping is let go.
    func testAKeptAnswerIsHandedWithoutAskingAgain() async {
        let scripted = Scripted(settleAt: 1)
        let highlighting = scripted.highlighting
        let request = CodeHighlighting.Request.block(code: "fn", info: "rust", streaming: false)
        XCTAssertNil(highlighting.kept(request))
        await highlighting.follow(request) { _ in }
        var drawn: [HighlightedCode?] = []
        await highlighting.follow(request) { drawn.append($0) }
        XCTAssertEqual(scripted.count, 1, "a kept answer crossed again")
        XCTAssertEqual(drawn.map { $0?.runs(["fn"]) }, [[[piece("fn", .keyword)]]])
    }

    /// A whole file's colours are the page's alone: kept here, every file
    /// opened would stay in memory after its page closed.
    func testAFilesColoursAreNotKept() async {
        let highlighting = CodeHighlighting { _ in packed([[piece("fn", .keyword)]], settled: true) }
        let request = CodeHighlighting.Request.file(path: "/app/main.rs", text: "fn")
        var drawn: [HighlightedCode?] = []
        await highlighting.follow(request) { drawn.append($0) }
        XCTAssertEqual(drawn.map { $0?.settled }, [true])
        XCTAssertNil(highlighting.kept(request))
    }

    /// Two views show the same code. The first draws it plain, before any
    /// answer; the second's answer settles. The first is drawn again,
    /// because what it read is observed, whether or not its own task has
    /// run yet: nothing it holds has to catch the update.
    func testAViewThatDrewPlainIsDrawnAgainWhenAnotherSettlesItsCode() async {
        let highlighting = Scripted(settleAt: 1).highlighting
        let request = CodeHighlighting.Request.block(code: "fn", info: "rust", streaming: false)
        let redrawn = Mutex(false)
        let first = withObservationTracking {
            highlighting.kept(request)
        } onChange: {
            redrawn.withLock { $0 = true }
        }
        XCTAssertNil(first, "the first view drew before anything was kept")
        await highlighting.follow(request) { _ in }
        XCTAssertTrue(redrawn.withLock { $0 }, "the first view was not told its code settled")
        XCTAssertEqual(highlighting.kept(request)?.runs(["fn"]), [[piece("fn", .keyword)]])
    }

    /// Two views show different code. Settling the first's does not draw
    /// the second again: on an approval card showing several files, one
    /// file settling must not colour every other file again.
    func testSettlingOneRequestLeavesAViewReadingAnotherAlone() async {
        let highlighting = Scripted(settleAt: 1).highlighting
        let settled = CodeHighlighting.Request.block(code: "fn", info: "rust", streaming: false)
        let other = CodeHighlighting.Request.block(code: "let", info: "swift", streaming: false)
        let redrawn = Mutex(false)
        _ = withObservationTracking {
            highlighting.kept(other)
        } onChange: {
            redrawn.withLock { $0 = true }
        }
        await highlighting.follow(settled) { _ in }
        XCTAssertNotNil(highlighting.kept(settled))
        XCTAssertFalse(redrawn.withLock { $0 }, "a view reading other code was drawn again")
        // Its own answer still reaches it.
        await highlighting.follow(other) { _ in }
        XCTAssertTrue(redrawn.withLock { $0 }, "the view was not told its own code settled")
    }

    func testAnUnsettledAnswerIsNotKept() async {
        let scripted = Scripted(settleAt: 2)
        let highlighting = scripted.highlighting
        let request = CodeHighlighting.Request.block(code: "fn", info: "rust", streaming: true)
        // Stopped after its first answer, as a view's task is when the
        // streaming block grows.
        let task = Task { @MainActor in
            await highlighting.follow(request) { _ in withUnsafeCurrentTask { $0?.cancel() } }
        }
        await task.value
        XCTAssertEqual(scripted.count, 1)
        XCTAssertNil(highlighting.kept(request))
    }

    /// Nothing able to colour the code hands nil, so a view lets go of an
    /// answer for an earlier text rather than draw it on.
    func testNoAnswerIsHandedAsNil() async {
        let nothing = CodeHighlighting { _ in nil }
        let request = CodeHighlighting.Request.block(code: "fn", info: "rust", streaming: false)
        var drawn: [HighlightedCode?] = []
        await nothing.follow(request) { drawn.append($0) }
        XCTAssertEqual(drawn.count, 1)
        XCTAssertNil(drawn.first ?? nil)
    }

    func testPlainAnswersNothingAndEachHighlightingIsItsOwn() async {
        let request = CodeHighlighting.Request.block(code: "fn", info: "rust", streaming: false)
        XCTAssertNil(CodeHighlighting.plain.kept(request))
        var drawn = 0
        await CodeHighlighting.plain.follow(request) { _ in drawn += 1 }
        XCTAssertEqual(drawn, 0)
        XCTAssertEqual(CodeHighlighting.bridge, CodeHighlighting.bridge)
        XCTAssertNotEqual(CodeHighlighting.bridge, CodeHighlighting.plain)
        XCTAssertNotEqual(Scripted(settleAt: 1).highlighting, Scripted(settleAt: 1).highlighting)
    }

    /// While the answer for a streaming block's newest text is on its way,
    /// the last answer goes on colouring the lines it still knows, so the
    /// block does not flash plain on every arrival.
    func testAnEarlierAnswerColoursTheLinesItStillKnows() {
        let earlier = packed(
            [[piece("let", .keyword), piece(" a = 1", .plain)], [piece("le", .plain)]],
            settled: true)
        XCTAssertEqual(earlier.runs(["let a = 1", "let b = 2", ""]), [
            [piece("let", .keyword), piece(" a = 1", .plain)],
            [piece("let b = 2", .plain)],
            [],
        ])
        // A line that no longer reads as it did is drawn plain, not in
        // another text's colours.
        XCTAssertEqual(earlier.runs(["var a = 1"]), [[piece("var a = 1", .plain)]])
        XCTAssertEqual(HighlightedCode.plain(["x", ""]), [[piece("x", .plain)], []])
    }

    func testCodeIsTextInItsKindsColours() {
        let text = CodeText.attributed(
            lines: [[piece("fn", .keyword), piece(" main", .plain)], []]
        ) { kind in kind == .keyword ? .red : nil }
        XCTAssertEqual(String(text.characters), "fn main\n")
        let keyword = text.runs.first { String(text[$0.range].characters) == "fn" }
        XCTAssertEqual(keyword?.foregroundColor, .red)
        let plain = text.runs.first { String(text[$0.range].characters) == " main" }
        XCTAssertNil(plain?.foregroundColor, "a kind given no colour takes the text's own")
    }

    /// A block from an agent writing Windows line endings is coloured line
    /// for line: the shared parser hands its code over with `\n` line ends,
    /// and the lines drawn are split by the same rule as the lines the
    /// shared view answered, so every one reads as its answer.
    func testABlockWithWindowsLineEndingsIsColouredThroughTheBridge() async throws {
        let parsed = MarkdownFixtures.parsed("```rust\r\nfn a() {}\r\nfn b() {}\r\n```\r\n")
        guard case .code(let language, let text, _) = try XCTUnwrap(parsed.blocks.first)
        else { return XCTFail("expected code") }
        let request = CodeHighlighting.Request.block(code: text, info: language, streaming: false)
        var drawn: HighlightedCode?
        await CodeHighlighting.bridge.follow(request) { drawn = $0 }
        let runs = try XCTUnwrap(drawn).runs(CodeText.lines(text))
        XCTAssertEqual(runs.count, 2)
        for line in runs {
            XCTAssertEqual(line.first, piece("fn", .keyword), "a line drew plain: \(runs)")
        }
    }

    /// Through the real bridge: the shared view's answer decodes into the
    /// generated values and ends settled and coloured, for a fenced block
    /// and for an edit card's patch. Any answer before that is unsettled
    /// and plain, as while the grammar is built; whether there is one
    /// depends on whether an earlier test in this process built the
    /// grammar first, so every answer handed is held to that rule rather
    /// than one being expected. The building itself is shown step by step
    /// by the shared view's own tests, which hold the background work.
    func testTheBridgeColoursABlockAndAnEdit() async {
        let block = CodeHighlighting.Request.block(
            code: "fn main() {}\n", info: "rust", streaming: false)
        var answers: [HighlightedCode?] = []
        await CodeHighlighting.bridge.follow(block) { answers.append($0) }
        Self.assertPlainUntilSettled(answers)
        let code = answers.last ?? nil
        XCTAssertEqual(code?.settled, true)
        XCTAssertEqual(code?.runs(["fn main() {}"]).first?.first, piece("fn", .keyword))

        let edit = CodeHighlighting.Request.patch(path: "src/pair.py", hunks: [
            PatchHunk(start: HunkStart(old: 3, new: 3), lines: [PatchLine(number: 3, kind: .added, text: "n = 1")]),
        ])
        var patches: [HighlightedCode?] = []
        await CodeHighlighting.bridge.follow(edit) { patches.append($0) }
        Self.assertPlainUntilSettled(patches)
        XCTAssertEqual(patches.last??.settled, true)
        let lines = (patches.last ?? nil)?.runs(["n = 1"])
        XCTAssertEqual(lines?.count, 1)
        XCTAssertTrue(lines?.last?.contains(piece("1", .number)) ?? false, "\(String(describing: lines))")
    }

    /// Through the real bridge, an edit's two hunks are coloured apart, as
    /// the app hands them over: the block comment the first leaves open
    /// does not reach the second, which is elsewhere in the file. Read as
    /// one hunk, the second would be comment.
    func testTheBridgeColoursAnEditsHunksApart() async throws {
        let opened = PatchLine(number: nil, kind: .added, text: "/* opened here")
        let far = PatchLine(number: nil, kind: .added, text: "fn far() {}")
        let apart = CodeHighlighting.Request.patch(path: "src/lib.rs", hunks: [
            PatchHunk(start: nil, lines: [opened]),
            PatchHunk(start: nil, lines: [far]),
        ])
        var drawn: HighlightedCode?
        await CodeHighlighting.bridge.follow(apart) { drawn = $0 }
        let lines = try XCTUnwrap(drawn).runs(["/* opened here", "fn far() {}"])
        XCTAssertEqual(lines.count, 2, "a line for each of the hunks' lines")
        XCTAssertEqual(lines.first, [piece("/* opened here", .comment)])
        XCTAssertEqual(lines.last?.first, piece("fn", .keyword), "\(lines)")

        let joined = CodeHighlighting.Request.patch(path: "src/lib.rs", hunks: [
            PatchHunk(start: nil, lines: [opened, far]),
        ])
        await CodeHighlighting.bridge.follow(joined) { drawn = $0 }
        XCTAssertNotEqual(
            try XCTUnwrap(drawn).runs(["/* opened here", "fn far() {}"]).last?.first?.kind,
            .keyword, "the test no longer tells")
    }

    /// Every answer but the last is unsettled with nothing coloured, and
    /// the last is the one settled answer.
    private static func assertPlainUntilSettled(
        _ answers: [HighlightedCode?], file: StaticString = #filePath, line: UInt = #line
    ) {
        XCTAssertFalse(answers.isEmpty, "no answer was handed", file: file, line: line)
        for answer in answers.dropLast() {
            XCTAssertEqual(answer?.settled, false, "a settled answer was not the last", file: file, line: line)
            let hasSpans = answer?.lines.contains { !$0.isEmpty } ?? false
            XCTAssertFalse(hasSpans, "coloured before settling: \(String(describing: answer?.lines))", file: file, line: line)
        }
    }
}
