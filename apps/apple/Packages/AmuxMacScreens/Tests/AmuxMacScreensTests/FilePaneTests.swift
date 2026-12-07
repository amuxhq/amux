import AmuxValues
import AmuxWords
import AppKit
import XCTest
@testable import AmuxMacScreens

/// The File tab's lines, laid out without a window.
@MainActor
final class FilePaneTests: XCTestCase {
    private func shown(
        _ text: String, line: UInt32? = nil, to last: UInt32? = nil, scrollers: NSScroller.Style = .overlay
    ) -> FileTextView {
        let view = FileTextView()
        view.scrollerStyle = scrollers
        view.frame = NSRect(x: 0, y: 0, width: 420, height: 300)
        view.show(FileLines(text: text, path: "/a/b.rs", line: line, lastLine: last, highlighting: .plain))
        view.layoutSubtreeIfNeeded()
        return view
    }

    private func text(_ count: Int) -> String { (1...count).map { "line \($0)\n" }.joined() }

    func testAFileOpensOnTheLineNamed() throws {
        let view = shown(text(2000), line: 1500)
        let rect = try XCTUnwrap(view.numbered.rect(ofLine: 1500))
        let seen = view.contentView.bounds
        XCTAssertGreaterThan(seen.minY, 0)
        XCTAssertTrue(seen.contains(CGPoint(x: 10, y: rect.midY + view.words.textContainerInset.height)))
    }

    /// Scroll bars that take room narrow the words once the file needs one,
    /// as on a Mac with a mouse.
    func testAFileWithNoLineNamedOpensAtItsTop() {
        for scrollers in [NSScroller.Style.overlay, .legacy] {
            let view = shown(text(2000), scrollers: scrollers)
            XCTAssertEqual(view.contentView.bounds.minY, 0)
            view.setFrameSize(NSSize(width: 300, height: 300))
            view.layoutSubtreeIfNeeded()
            XCTAssertEqual(view.contentView.bounds.minY, 0, "narrowed")
        }
    }

    func testALinePastTheEndOpensTheFileAtItsTop() {
        let view = shown(text(10), line: 400)
        XCTAssertNil(view.numbered.named)
        XCTAssertEqual(view.contentView.bounds.minY, 0)
    }

    func testReadingTheFileAgainKeepsTheReadersPlace() {
        let view = shown(text(2000), line: 1500)
        let before = view.contentView.bounds.minY
        view.show(FileLines(
            text: text(2000) + "one more\n", path: "/a/b.rs", line: 1500, lastLine: nil, highlighting: .plain))
        view.layoutSubtreeIfNeeded()
        XCTAssertEqual(view.contentView.bounds.minY, before, accuracy: 1)
    }

    func testAnEmptyFileShows() {
        XCTAssertEqual(shown("").numbered.starts, [0])
    }

    func testAFileIsDrawnInItsColours() async throws {
        let line = "fn main() {}"
        let view = FileTextView()
        view.frame = NSRect(x: 0, y: 0, width: 420, height: 300)
        let colours = CodeHighlighting { request in
            guard case .file = request else { return nil }
            return HighlightedCode(lines: [[0, 2, 1]], hashes: [HighlightedCode.lineHash(line)], settled: true)
        }
        view.show(FileLines(text: line, path: "/a/b.rs", line: nil, lastLine: nil, highlighting: colours))
        func ink(_ at: Int) -> NSColor? {
            view.words.textStorage?.attribute(.foregroundColor, at: at, effectiveRange: nil) as? NSColor
        }
        for _ in 0..<200 where ink(0) != Palette.nsSyntax(.keyword) { try await Task.sleep(for: .milliseconds(10)) }
        XCTAssertEqual(ink(0), Palette.nsSyntax(.keyword))
        XCTAssertNotEqual(ink(0), ink(4))
    }
}
