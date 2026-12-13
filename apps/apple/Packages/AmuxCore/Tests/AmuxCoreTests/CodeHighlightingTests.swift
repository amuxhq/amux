import AmuxFixtures
import AmuxValues
import Foundation
import Observation
import Synchronization
import XCTest
@testable import AmuxCore
@testable import AmuxWords

/// Code is coloured by the shared view in one shot, and kept by content so
/// a block scrolled back into view does not ask Rust again.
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

private func packed(_ lines: [[CodeRun]]) -> HighlightedCode {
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
    return HighlightedCode(lines: outLines, hashes: hashes)
}

@MainActor
final class CodeHighlightingTests: XCTestCase {
    private final class Counting: Sendable {
        let asked = Mutex(0)

        var highlighting: CodeHighlighting {
            CodeHighlighting { request in
                self.asked.withLock { $0 += 1 }
                guard case .block(let code, _) = request else { return nil }
                return packed([[piece(code, .keyword)]])
            }
        }

        var count: Int { asked.withLock { $0 } }
    }

    /// A kept answer is handed over at once without crossing again, so a
    /// view holds it too and still draws it once the keeping is let go.
    func testAKeptAnswerIsHandedWithoutAskingAgain() async {
        let counting = Counting()
        let highlighting = counting.highlighting
        let request = CodeHighlighting.Request.block(code: "fn", info: "rust")
        XCTAssertNil(highlighting.kept(request))
        await highlighting.follow(request) { _ in }
        var drawn: [HighlightedCode?] = []
        await highlighting.follow(request) { drawn.append($0) }
        XCTAssertEqual(counting.count, 1, "a kept answer crossed again")
        XCTAssertEqual(drawn.map { $0?.runs(["fn"]) }, [[[piece("fn", .keyword)]]])
    }

    /// A whole file's colours are the page's alone: kept here, every file
    /// opened would stay in memory after its page closed.
    func testAFilesColoursAreNotKept() async {
        let highlighting = CodeHighlighting { _ in packed([[piece("fn", .keyword)]]) }
        let request = CodeHighlighting.Request.file(path: "/app/main.rs", text: "fn")
        var drawn: [HighlightedCode?] = []
        await highlighting.follow(request) { drawn.append($0) }
        XCTAssertEqual(drawn.count, 1)
        XCTAssertNil(highlighting.kept(request))
    }

    /// Two views show the same code. The first draws it plain, before any
    /// answer; the second's answer arrives. The first is drawn again,
    /// because what it read is observed.
    func testAViewThatDrewPlainIsDrawnAgainWhenAnotherAnswersItsCode() async {
        let highlighting = Counting().highlighting
        let request = CodeHighlighting.Request.block(code: "fn", info: "rust")
        let redrawn = Mutex(false)
        let first = withObservationTracking {
            highlighting.kept(request)
        } onChange: {
            redrawn.withLock { $0 = true }
        }
        XCTAssertNil(first, "the first view drew before anything was kept")
        await highlighting.follow(request) { _ in }
        XCTAssertTrue(redrawn.withLock { $0 }, "the first view was not told its code was kept")
        XCTAssertEqual(highlighting.kept(request)?.runs(["fn"]), [[piece("fn", .keyword)]])
    }

    /// Two views show different code. Answering the first does not draw
    /// the second again.
    func testKeepingOneRequestLeavesAViewReadingAnotherAlone() async {
        let highlighting = Counting().highlighting
        let first = CodeHighlighting.Request.block(code: "fn", info: "rust")
        let other = CodeHighlighting.Request.block(code: "let", info: "swift")
        let redrawn = Mutex(false)
        _ = withObservationTracking {
            highlighting.kept(other)
        } onChange: {
            redrawn.withLock { $0 = true }
        }
        await highlighting.follow(first) { _ in }
        XCTAssertNotNil(highlighting.kept(first))
        XCTAssertFalse(redrawn.withLock { $0 }, "a view reading other code was drawn again")
        await highlighting.follow(other) { _ in }
        XCTAssertTrue(redrawn.withLock { $0 }, "the view was not told its own code was kept")
    }

    /// Nothing able to colour the code hands nil, so a view lets go of an
    /// answer for an earlier text rather than draw it on.
    func testNoAnswerIsHandedAsNil() async {
        let nothing = CodeHighlighting { _ in nil }
        let request = CodeHighlighting.Request.block(code: "fn", info: "rust")
        var drawn: [HighlightedCode?] = []
        await nothing.follow(request) { drawn.append($0) }
        XCTAssertEqual(drawn.count, 1)
        XCTAssertNil(drawn.first ?? nil)
    }

    func testPlainAnswersNothingAndEachHighlightingIsItsOwn() async {
        let request = CodeHighlighting.Request.block(code: "fn", info: "rust")
        XCTAssertNil(CodeHighlighting.plain.kept(request))
        var drawn = 0
        await CodeHighlighting.plain.follow(request) { _ in drawn += 1 }
        XCTAssertEqual(drawn, 0)
        XCTAssertEqual(CodeHighlighting.shared, CodeHighlighting.shared)
        XCTAssertNotEqual(CodeHighlighting.shared, CodeHighlighting.plain)
        XCTAssertNotEqual(Counting().highlighting, Counting().highlighting)
    }

    /// While the answer for a streaming block's newest text is on its way,
    /// the last answer goes on colouring the lines it still knows, so the
    /// block does not flash plain on every arrival.
    func testAnEarlierAnswerColoursTheLinesItStillKnows() {
        let earlier = packed(
            [[piece("let", .keyword), piece(" a = 1", .plain)], [piece("le", .plain)]])
        XCTAssertEqual(earlier.runs(["let a = 1", "let b = 2", ""]), [
            [piece("let", .keyword), piece(" a = 1", .plain)],
            [piece("let b = 2", .plain)],
            [],
        ])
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
    func testABlockWithWindowsLineEndingsIsColouredByTheSharedView() async throws {
        let parsed = MarkdownFixtures.parsed("```rust\r\nfn a() {}\r\nfn b() {}\r\n```\r\n")
        guard case .code(let language, let text, _) = try XCTUnwrap(parsed.blocks.first)
        else { return XCTFail("expected code") }
        let request = CodeHighlighting.Request.block(code: text, info: language)
        var drawn: HighlightedCode?
        await CodeHighlighting.shared.follow(request) { drawn = $0 }
        let runs = try XCTUnwrap(drawn).runs(CodeText.lines(text))
        XCTAssertEqual(runs.count, 2)
        for line in runs {
            XCTAssertEqual(line.first, piece("fn", .keyword), "a line drew plain: \(runs)")
        }
    }

    /// Through the real library: one answer decodes into the generated values
    /// and comes back coloured immediately for a fenced block and for an edit
    /// card's patch.
    func testTheSharedViewColoursABlockAndAnEdit() async {
        let block = CodeHighlighting.Request.block(code: "fn main() {}\n", info: "rust")
        var answers: [HighlightedCode?] = []
        await CodeHighlighting.shared.follow(block) { answers.append($0) }
        XCTAssertEqual(answers.count, 1)
        let code = answers.last ?? nil
        XCTAssertEqual(code?.runs(["fn main() {}"]).first?.first, piece("fn", .keyword))

        let edit = CodeHighlighting.Request.patch(path: "src/pair.py", hunks: [
            PatchHunk(start: HunkStart(old: 3, new: 3), lines: [PatchLine(number: 3, kind: .added, text: "n = 1")]),
        ])
        var patches: [HighlightedCode?] = []
        await CodeHighlighting.shared.follow(edit) { patches.append($0) }
        XCTAssertEqual(patches.count, 1)
        let lines = (patches.last ?? nil)?.runs(["n = 1"])
        XCTAssertEqual(lines?.count, 1)
        XCTAssertTrue(lines?.last?.contains(piece("1", .number)) ?? false, "\(String(describing: lines))")
    }

    /// Through the real library, an edit's two hunks are coloured apart, as
    /// the app hands them over: the block comment the first leaves open
    /// does not reach the second, which is elsewhere in the file. Read as
    /// one hunk, the second would be comment.
    func testTheSharedViewColoursAnEditsHunksApart() async throws {
        let opened = PatchLine(number: nil, kind: .added, text: "/* opened here")
        let far = PatchLine(number: nil, kind: .added, text: "fn far() {}")
        let apart = CodeHighlighting.Request.patch(path: "src/lib.rs", hunks: [
            PatchHunk(start: nil, lines: [opened]),
            PatchHunk(start: nil, lines: [far]),
        ])
        var drawn: HighlightedCode?
        await CodeHighlighting.shared.follow(apart) { drawn = $0 }
        let lines = try XCTUnwrap(drawn).runs(["/* opened here", "fn far() {}"])
        XCTAssertEqual(lines.count, 2, "a line for each of the hunks' lines")
        XCTAssertEqual(lines.first, [piece("/* opened here", .comment)])
        XCTAssertEqual(lines.last?.first, piece("fn", .keyword), "\(lines)")

        let joined = CodeHighlighting.Request.patch(path: "src/lib.rs", hunks: [
            PatchHunk(start: nil, lines: [opened, far]),
        ])
        await CodeHighlighting.shared.follow(joined) { drawn = $0 }
        XCTAssertNotEqual(
            try XCTUnwrap(drawn).runs(["/* opened here", "fn far() {}"]).last?.first?.kind,
            .keyword, "the test no longer tells")
    }
}
