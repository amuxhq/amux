import AmuxValues
import AmuxWords
import Foundation
import XCTest

#if canImport(UIKit)
import UIKit
#elseif canImport(AppKit)
import AppKit
#endif

#if canImport(UIKit) || canImport(AppKit)

final class NativeTextTests: XCTestCase {
    private func theme() -> NativeProseTheme { Self.makeTheme() }

    static func makeTheme() -> NativeProseTheme {
        NativeProseTheme(
            bodyFont: .systemFont(ofSize: 14),
            boldFont: .systemFont(ofSize: 14, weight: .semibold),
            italicFont: .systemFont(ofSize: 14),
            boldItalicFont: .systemFont(ofSize: 14, weight: .semibold),
            monoFont: .monospacedSystemFont(ofSize: 12.5, weight: .regular),
            heading1Font: .systemFont(ofSize: 18, weight: .semibold),
            heading2Font: .systemFont(ofSize: 16, weight: .semibold),
            heading3Font: .systemFont(ofSize: 14, weight: .semibold),
            ink: .labelColor,
            headingInk: .labelColor,
            secondaryInk: .secondaryLabelColor,
            tertiaryInk: .tertiaryLabelColor,
            codeInk: .purple,
            linkColor: nil,
            underlineLinks: true)
    }

    private func run(
        _ text: String, strong: Bool = false, emphasis: Bool = false,
        strikethrough: Bool = false, code: Bool = false, link: String? = nil
    ) -> InlineRun {
        InlineRun(text: text, strong: strong, emphasis: emphasis, strikethrough: strikethrough, code: code, link: link)
    }

    func testInlineCodeTakesItsInkAndScalesWithTheWordsAroundItOnNoGround() throws {
        let theme = theme()
        for (words, code) in [(theme.bodyFont, 12.5), (theme.heading1Font, 12.5 * 18 / 14)] {
            let text = NativeText.inline(
                [run("cap "), run("MAX", code: true)], font: words, ink: theme.ink, theme: theme,
                paragraphStyle: NSParagraphStyle())
            let attributes = text.attributes(at: 4, effectiveRange: nil)
            let font = try XCTUnwrap(attributes[.font] as? NativeFont)
            XCTAssertEqual(font.pointSize, code, accuracy: 0.01)
            XCTAssertEqual(attributes[.foregroundColor] as? NativeColor, theme.codeInk)
            XCTAssertNil(attributes[.backgroundColor])
        }
    }

    func testCodeHoldsTogetherButForSlashesAndCopiesAsWritten() {
        let theme = theme()
        func drawn(_ code: String) -> String {
            NativeText.inline(
                [run(code, code: true)], font: theme.bodyFont, ink: theme.ink, theme: theme,
                paragraphStyle: NSParagraphStyle()).string
        }
        let joiner = "\u{2060}"
        XCTAssertEqual(drawn("${a}"), ["$", "{", "a", "}"].joined(separator: joiner))
        // A path may break after each slash, not inside `//`.
        XCTAssertEqual(drawn("a/b"), "a" + joiner + "/b")
        XCTAssertEqual(drawn("x://y"), "x" + joiner + ":" + joiner + "/" + joiner + "/y")
        // Past 24 characters a span breaks at its spaces too.
        let long = "just mac storybook capture --out"
        XCTAssertFalse(drawn(long).contains(" " + joiner))
        XCTAssertTrue(drawn("inline code").contains(joiner + " " + joiner))
        for written in ["${location.hostname}:3000", "a/b", long] {
            XCTAssertEqual(NativeText.asWritten(drawn(written)), written)
        }
        let lines = NativeText.inline(
            [run("one\ntwo")], font: theme.bodyFont, ink: theme.ink, theme: theme,
            paragraphStyle: NSParagraphStyle()).string
        XCTAssertEqual(lines, "one\u{2028}two")
        XCTAssertEqual(NativeText.asWritten(lines), "one\ntwo")
    }

    func testANarrowCellsCodeBreaksAfterDotsAndColonsAndCopiesAsWritten() {
        let theme = theme()
        let written = "<a>.localhost:3000"
        let held = NativeText.inline(
            [run(written, code: true)], font: theme.bodyFont, ink: theme.ink, theme: theme,
            paragraphStyle: NSParagraphStyle())
        let loose = NativeText.unjoined(held).string
        XCTAssertEqual(loose, "<\u{2060}a>.\u{200B}localhost:\u{200B}3000")
        XCTAssertEqual(NativeText.asWritten(loose), written)
        let dollar = NativeText.unjoined(NativeText.inline(
            [run("${x}", code: true)], font: theme.bodyFont, ink: theme.ink, theme: theme,
            paragraphStyle: NSParagraphStyle())).string
        XCTAssertEqual(dollar, "$\u{2060}{\u{2060}x}")
    }

    func testTableColumnsTakeWhatTheyNeedUpToAnEvenShare() {
        // Everything fits on one line: each column as wide as its words.
        XCTAssertEqual(TableLayout.columns(least: [10, 20], most: [40, 60], room: 200, gap: 10), [40, 60])
        // A narrow column keeps its words on one line; the wide ones share the rest evenly.
        XCTAssertEqual(
            TableLayout.columns(least: [40, 30, 30], most: [60, 400, 500], room: 320, gap: 10), [60, 120, 120])
        // A long word is never cut below its length while there is room for it.
        XCTAssertEqual(TableLayout.columns(least: [90, 20], most: [90, 900], room: 300, gap: 0), [90, 210])
        // Too narrow for even the longest words: each at its longest word.
        XCTAssertEqual(TableLayout.columns(least: [60, 60], most: [100, 100], room: 100, gap: 0), [50, 50])
        // Whole points, whatever the room.
        XCTAssertEqual(TableLayout.columns(least: [300, 300, 300], most: [300, 300, 300], room: 401, gap: 0), [133, 133, 133])
    }

    func testPartitionMergesConsecutiveTextAndSplitsCodeQuotesTablesAndRules() {
        let blocks: [ProseBlock] = [
            .heading(level: 2, text: [run("Title")]),
            .paragraph(text: [run("Hello")]),
            .code(language: "rust", code: "fn a() {}", closed: false),
            .rule,
            .paragraph(text: [run("End")]),
        ]
        let segments = NativeProseSegment.partition(blocks, streaming: true)
        XCTAssertEqual(segments.count, 4)
        if case .richText(let merged) = segments[0] {
            XCTAssertEqual(merged.count, 2)
        } else {
            XCTFail("expected merged richText")
        }
        if case .code(let lang, let code, let isStreaming) = segments[1] {
            XCTAssertEqual(lang, "rust")
            XCTAssertEqual(code, "fn a() {}")
            XCTAssertFalse(isStreaming, "non-final code block is not streaming")
        } else {
            XCTFail("expected code segment")
        }
        XCTAssertEqual(segments[2], .rule)
        if case .richText(let tail) = segments[3] {
            XCTAssertEqual(tail.count, 1)
        } else {
            XCTFail("expected tail richText")
        }
    }

    func testIncrementalRichTextUpdateMatchesFullRebuild() {
        let t = theme()
        let p1 = ProseBlock.paragraph(text: [run("First paragraph.")])
        let p2a = ProseBlock.paragraph(text: [run("Growing")])
        let p2b = ProseBlock.paragraph(text: [run("Growing with more "), run("code", code: true)])
        let p3 = ProseBlock.paragraph(text: [run("Third", strong: true)])

        let initial = NativeText.richText([p1, p2a], theme: t)
        let storage = NSTextStorage(attributedString: initial.text)
        var lengths = initial.blockLengths

        // Token append on last paragraph
        lengths = NativeText.updateRichText(
            storage: storage, oldBlocks: [p1, p2a], oldLengths: lengths, newBlocks: [p1, p2b], theme: t)
        let expected1 = NativeText.richText([p1, p2b], theme: t)
        XCTAssertEqual(storage.string, expected1.text.string)
        XCTAssertEqual(lengths, expected1.blockLengths)

        // New third paragraph added
        lengths = NativeText.updateRichText(
            storage: storage, oldBlocks: [p1, p2b], oldLengths: lengths, newBlocks: [p1, p2b, p3], theme: t)
        let expected2 = NativeText.richText([p1, p2b, p3], theme: t)
        XCTAssertEqual(storage.string, expected2.text.string)
        XCTAssertEqual(lengths, expected2.blockLengths)
    }

    /// An item that opens with a list of its own (`- - word`) has its marker
    /// above what it marks, and a paragraph before the list adds no blank
    /// line, however the text came to be built.
    func testAListThatOpensWithAListStandsTheSameBuiltOrUpdated() {
        func list(_ words: String) -> ProseBlock {
            let inner = ProseBlock.list(
                ordered: true, start: 4, depth: 1, tight: true,
                items: [ProseItem(task: nil, blocks: [.paragraph(text: [run(words)])])])
            return .list(
                ordered: true, start: 1, depth: 0, tight: true, items: [ProseItem(task: nil, blocks: [inner])])
        }
        let t = theme()
        let before = ProseBlock.paragraph(text: [run("Before")])
        let storage = NSTextStorage(attributedString: NativeText.richText([before, list("a")], theme: t).text)
        XCTAssertEqual(storage.string, "Before\n\t1.\n\t4.\ta")
        _ = NativeText.updateRichText(
            storage: storage, oldBlocks: [before, list("a")], oldLengths: [7, 10],
            newBlocks: [before, list("a b")], theme: t)
        XCTAssertEqual(storage.string, NativeText.richText([before, list("a b")], theme: t).text.string)
    }

    func testHighlightedCodeAppliesPackedSpansIncludingNonAscii() {
        let code = "let café = 42\nfn run() {}"
        let l0 = "let café = 42"
        let l1 = "fn run() {}"
        // "let" = 0..3 (keyword=1), "42" = 12..14 in UTF-8 ("café" is 5 UTF-8 bytes) (number=3)
        // "fn" = 0..2 (keyword=1)
        let highlighted = HighlightedCode(
            lines: [[0, 3, 1, 12, 14, 3], [0, 2, 1]],
            hashes: [HighlightedCode.lineHash(l0), HighlightedCode.lineHash(l1)])
        let red: NativeColor = .systemRed
        let blue: NativeColor = .systemBlue
        let attr = NativeText.highlightedCode(
            code,
            highlighted: highlighted,
            font: .monospacedSystemFont(ofSize: 12, weight: .regular),
            baseInk: .labelColor,
            lineSpacing: 4
        ) { kind in
            switch kind {
            case .keyword: red
            case .number: blue
            default: nil
            }
        }
        XCTAssertEqual(attr.string, code)
        XCTAssertEqual(attr.attribute(.foregroundColor, at: 0, effectiveRange: nil) as? NativeColor, red)
        // In UTF-16, "let café = " is 11 chars ("é" is 1 UTF-16 code unit), so "42" is at index 11
        XCTAssertEqual(attr.attribute(.foregroundColor, at: 11, effectiveRange: nil) as? NativeColor, blue)
        // Line 2 starts at UTF-16 index 14 ("fn")
        XCTAssertEqual(attr.attribute(.foregroundColor, at: 14, effectiveRange: nil) as? NativeColor, red)
    }

    func testHighlightedCodeAppliesPackedSpansWithCRLF() {
        let code = "let x = 1\r\nfn run() {}\r\n"
        let highlighted = HighlightedCode(
            lines: [[0, 3, 1], [0, 2, 1]],
            hashes: [HighlightedCode.lineHash("let x = 1"), HighlightedCode.lineHash("fn run() {}")])
        let red: NativeColor = .systemRed
        let attr = NativeText.highlightedCode(
            code,
            highlighted: highlighted,
            font: .monospacedSystemFont(ofSize: 12, weight: .regular),
            baseInk: .labelColor,
            lineSpacing: 4
        ) { kind in kind == .keyword ? red : nil }
        XCTAssertEqual(attr.attribute(.foregroundColor, at: 0, effectiveRange: nil) as? NativeColor, red)
        // "let x = 1\r\n" is 11 UTF-16 units; "fn" starts at index 11.
        XCTAssertEqual(attr.attribute(.foregroundColor, at: 11, effectiveRange: nil) as? NativeColor, red)
    }

    @MainActor
    func testCodeBlockHighlightStatePreservesPriorAnswerWhileStreaming() {
        var state = CodeBlockHighlightState()
        let first = HighlightedCode(
            lines: [[0, 3, 1]],
            hashes: [HighlightedCode.lineHash("let x = 1")])
        let highlighting = CodeHighlighting { _ in first }
        let p1 = state.prepare(language: "rust", text: "let x = 1", highlighting: highlighting)
        XCTAssertFalse(p1.unchanged)
        XCTAssertTrue(p1.shouldFollow)
        XCTAssertTrue(state.recordAnswer(first, for: p1.request))

        // Streaming next token: request changes and isn't cached yet, so prior
        // answer MUST be preserved rather than flashing plain.
        let p2 = state.prepare(language: "rust", text: "let x = 1\nlet y", highlighting: highlighting)
        XCTAssertFalse(p2.unchanged)
        XCTAssertEqual(p2.resolvedAnswer, first)
        XCTAssertTrue(p2.shouldFollow)

        // Language change clears the prior answer.
        let p3 = state.prepare(language: "python", text: "let x = 1\nlet y", highlighting: highlighting)
        XCTAssertNil(p3.resolvedAnswer)
    }
}

#if canImport(UIKit)
private extension NativeColor {
    static var labelColor: UIColor { .label }
    static var secondaryLabelColor: UIColor { .secondaryLabel }
    static var tertiaryLabelColor: UIColor { .tertiaryLabel }
}
#endif

#endif
