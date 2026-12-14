import AmuxValues
import AmuxWords
import AppKit
import XCTest
@testable import AmuxMacScreens

/// A file's lines in a Files tab, laid out without a window.
@MainActor
final class FilePaneTests: XCTestCase {
    private func lines(
        _ text: String, top: Int? = nil, picked: ClosedRange<Int>? = nil, size: CGFloat = 14,
        highlighting: CodeHighlighting = .plain
    ) -> FileLines {
        FileLines(text: text, path: "/a/b.rs", top: top, picked: picked, marks: nil, size: size, highlighting: highlighting)
    }

    private func shown(_ lines: FileLines, scrollers: NSScroller.Style = .overlay) -> FileTextView {
        let view = FileTextView()
        view.scrollerStyle = scrollers
        view.frame = NSRect(x: 0, y: 0, width: 420, height: 300)
        view.show(lines)
        view.layoutSubtreeIfNeeded()
        return view
    }

    /// The line at the top of the page.
    private func top(_ view: FileTextView) throws -> Int {
        let container = try XCTUnwrap(view.words.textContainer)
        return try XCTUnwrap(view.numbered.line(atY: view.contentView.bounds.minY - 8 + 1, in: container)).line
    }

    private func text(_ count: Int) -> String { (1...count).map { "line \($0)\n" }.joined() }

    func testAFileOpensOnTheLineNamedWithWhatLeadsUpToIt() throws {
        let view = shown(lines(text(2000), picked: 1500...1500))
        let rect = try XCTUnwrap(view.numbered.rect(ofLine: 1500))
        let seen = view.contentView.bounds
        XCTAssertTrue(seen.contains(CGPoint(x: 10, y: rect.midY + view.words.textContainerInset.height)))
        XCTAssertLessThan(try top(view), 1500)
    }

    func testAFileComeBackToOpensWhereItWasLeft() throws {
        XCTAssertEqual(try top(shown(lines(text(2000), top: 900))), 900)
    }

    /// Scroll bars that take room narrow the words once the file needs one,
    /// as on a Mac with a mouse.
    func testAFileWithNoLineNamedOpensAtItsTop() {
        for scrollers in [NSScroller.Style.overlay, .legacy] {
            let view = shown(lines(text(2000)), scrollers: scrollers)
            XCTAssertEqual(view.contentView.bounds.minY, 0)
            view.setFrameSize(NSSize(width: 300, height: 300))
            view.layoutSubtreeIfNeeded()
            XCTAssertEqual(view.contentView.bounds.minY, 0, "narrowed")
        }
    }

    func testReadingTheFileAgainKeepsTheReadersPlace() throws {
        let view = shown(lines(text(2000), top: 900))
        view.show(lines(text(2000) + "one more\n", top: 900))
        view.layoutSubtreeIfNeeded()
        XCTAssertEqual(try top(view), 900)
    }

    /// Long lines wrap to more rows in a narrower pane and at a larger size,
    /// so the page's height moves and the line read must not.
    func testTheLineReadStaysAtTheTopAsThePaneAndTheSizeChange() throws {
        let long = (1...400).map { "    let name_\($0) = something_long_enough_to_wrap(\($0), another_argument);\n" }.joined()
        let view = shown(lines(long, top: 200))
        XCTAssertEqual(try top(view), 200)
        view.setFrameSize(NSSize(width: 260, height: 300))
        view.layoutSubtreeIfNeeded()
        XCTAssertEqual(try top(view), 200, "narrower")
        view.show(lines(long, top: 200, size: 20))
        view.layoutSubtreeIfNeeded()
        XCTAssertEqual(try top(view), 200, "larger")
    }

    func testAnEmptyFileShows() {
        XCTAssertEqual(shown(lines("")).numbered.starts, [0])
    }

    func testAFileIsDrawnInItsColours() async throws {
        let line = "fn main() {}"
        let view = FileTextView()
        view.frame = NSRect(x: 0, y: 0, width: 420, height: 300)
        let colours = CodeHighlighting { request in
            guard case .file = request else { return nil }
            return HighlightedCode(lines: [[0, 2, 1]], hashes: [HighlightedCode.lineHash(line)])
        }
        view.show(lines(line, highlighting: colours))
        func ink(_ at: Int) -> NSColor? {
            view.numbered.layoutManager(
                view.numbered, shouldUseTemporaryAttributes: [.foregroundColor: Palette.nsText], forDrawingToScreen: true,
                atCharacterIndex: at, effectiveRange: nil)?[.foregroundColor] as? NSColor
        }
        for _ in 0..<200 where ink(0) != Palette.nsSyntax(.keyword) { try await Task.sleep(for: .milliseconds(10)) }
        XCTAssertEqual(ink(0), Palette.nsSyntax(.keyword))
        XCTAssertNotEqual(ink(0), ink(4))
    }
}
