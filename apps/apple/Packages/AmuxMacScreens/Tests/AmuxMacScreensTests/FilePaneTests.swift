import AmuxValues
import AmuxWords
import AppKit
import XCTest
@testable import AmuxMacScreens

/// The File tab's lines, laid out without a window.
@MainActor
final class FilePaneTests: XCTestCase {
    private func shown(_ text: String, line: UInt32? = nil, to last: UInt32? = nil) -> FileTextView {
        let view = FileTextView()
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

    func testAFileWithNoLineNamedOpensAtItsTop() {
        XCTAssertEqual(shown(text(2000)).contentView.bounds.minY, 0)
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
}
