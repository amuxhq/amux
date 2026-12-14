import AmuxReview
import AmuxValues
@testable import AmuxWords
import Foundation
import XCTest

/// A file the agent named: the link its words carry, the page that reads it
/// and the numbers beside its lines.
@MainActor
final class OpenFileTests: XCTestCase {
    private func page(_ body: FileBody, line: UInt32? = nil) -> FilePage {
        FilePage(
            path: "/work/docs/a.md", name: "a.md", place: "docs/a.md", crumbs: [], size: 10, cut: false, line: line,
            scopes: [], body: body)
    }

    private let prose = FileBody.prose(markdown: Markdown(source: "# A", blocks: []))

    func testALinkComesBackFromItsURLAsItWas() throws {
        let links = [
            FileLink(path: "src/main.rs"),
            FileLink(path: "/a b/c&d=e?#%20+é.rs", line: 12, lastLine: 20),
            FileLink(path: #"C:\work\main.rs"#, line: 3),
        ]
        for link in links {
            XCTAssertEqual(FileLink(url: try XCTUnwrap(link.url)), link)
        }
        XCTAssertNil(FileLink(url: URL(string: "https://example.com/?path=a")!))
    }

    /// A link with this app's own scheme written by an agent opens nothing.
    func testOnlyARunTheSharedViewReadAsAFileOpensOne() throws {
        let url = try XCTUnwrap(FileLink(path: "/etc/hosts").url)
        XCTAssertNil(OpenableLink(url))
    }

    /// Lines are in a prose file's source alone, so a link to one opens it.
    func testProseOpensDrawnUnlessALinkNamesALine() async {
        let body = prose
        let drawn = OpenFile(FileLink(path: "docs/a.md")) { _ in .page(self.page(body)) }
        await drawn.read()
        XCTAssertNotNil(drawn.prose)
        XCTAssertNil(drawn.lines)
        XCTAssertTrue(drawn.hasSource)
        drawn.source = true
        XCTAssertEqual(drawn.lines, "# A")

        let named = OpenFile(FileLink(path: "docs/a.md", line: 1)) { _ in .page(self.page(body, line: 1)) }
        await named.read()
        XCTAssertNil(named.prose)
        XCTAssertEqual(named.lines, "# A")
        XCTAssertEqual(named.picked, 1...1)
        named.source = false
        XCTAssertNotNil(named.prose)
    }

    func testAFailureIsSaidAndReadingAgainClearsIt() async {
        var answers: [FileAnswer] = [.problem(.gone), .page(page(.text(text: "x")))]
        let file = OpenFile(FileLink(path: "docs/a.md")) { _ in answers.removeFirst() }
        XCTAssertEqual(file.name, "a.md", "named before it is read")
        await file.read()
        XCTAssertEqual(file.problem, .gone)
        XCTAssertNil(file.page)
        await file.read()
        XCTAssertNil(file.problem)
        XCTAssertEqual(file.lines, "x")
    }

    func testLinesAreCountedAsAnEditorCountsThem() {
        let lines = NumberedLines()
        let font = NativeFont.monospacedSystemFont(ofSize: 13, weight: .regular)
        let look = NumberedLines.Look(
            font: font, number: font, ink: .black, picked: .blue, wash: 0.1, added: .green, removed: .red)
        lines.count("a\r\n\nçé\nlast\n", look: look, size: 13, compact: true)
        XCTAssertEqual(lines.starts, [0, 3, 4, 7])
        XCTAssertEqual([0, 2, 3, 4, 6, 11].map(lines.line(at:)), [1, 1, 2, 3, 3, 4])
        lines.count("", look: look, size: 13, compact: true)
        XCTAssertEqual(lines.starts, [0])
    }

    func testPickedLinesStretchFromTheFirstPickedAndReadAsText() async {
        let file = OpenFile(FileLink(path: "a.rs")) { _ in .page(self.page(.text(text: "one\r\ntwo\nthree\nfour\n"))) }
        await file.read()
        XCTAssertNil(file.picked)
        file.pick(3)
        file.pick(2, extending: true)
        XCTAssertEqual(file.picked, 2...3)
        XCTAssertEqual(file.pickedText, "two\nthree")
        file.pick(4, extending: true)
        XCTAssertEqual(file.picked, 3...4, "from the line picked first, not from the last reach")
        file.pick(1)
        XCTAssertEqual(file.picked, 1...1)
        file.pick(1)
        XCTAssertNil(file.picked)
        file.pick(2, extending: true)
        XCTAssertEqual(file.picked, 2...2, "there is nothing to stretch from")
        await file.read()
        XCTAssertEqual(file.picked, 2...2, "reading again keeps what was picked")
    }

    func testAFilesRunIsDottedAndCarriesItsLink() {
        let run = InlineRun(
            text: "a.rs:3", strong: false, emphasis: false, strikethrough: false, code: true, link: nil,
            file: FileLink(path: "a.rs", line: 3))
        let theme = NativeTextTests.makeTheme()
        func drawn(files: Bool) -> [NSAttributedString.Key: Any] {
            NativeText.inline(
                [run], font: theme.bodyFont, ink: theme.ink, theme: theme, paragraphStyle: NSParagraphStyle(),
                files: files
            ).attributes(at: 0, effectiveRange: nil)
        }
        XCTAssertEqual((drawn(files: true)[.link] as? URL).flatMap(FileLink.init(url:)), run.file)
        XCTAssertNotNil(drawn(files: true)[.underlineStyle])
        XCTAssertNil(drawn(files: false)[.link], "where a tap picks an answer, a file is only its words")
    }
}
