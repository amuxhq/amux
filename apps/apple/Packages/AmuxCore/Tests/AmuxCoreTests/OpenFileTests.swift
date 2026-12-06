import AmuxValues
@testable import AmuxWords
import Foundation
import XCTest

/// A file the agent named: the link its words carry, the page that reads it
/// and the numbers beside its lines.
@MainActor
final class OpenFileTests: XCTestCase {
    private func page(_ body: FileBody, line: UInt32? = nil) -> FilePage {
        FilePage(path: "/work/docs/a.md", name: "a.md", size: 10, cut: false, line: line, body: body)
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

    func testProseOpensDrawnAndOpensOnItsSourceWhenALineIsNamed() async {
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
        XCTAssertEqual(named.lines, "# A")
    }

    func testAFailureIsSaidAndReadingAgainClearsIt() async {
        var answers: [OpenFile.Answer] = [.failed("there is no file there"), .page(page(.text(text: "x")))]
        let file = OpenFile(FileLink(path: "docs/a.md")) { _ in answers.removeFirst() }
        XCTAssertEqual(file.name, "a.md", "named before it is read")
        await file.read()
        XCTAssertEqual(file.failure, "there is no file there")
        XCTAssertNil(file.page)
        await file.read()
        XCTAssertNil(file.failure)
        XCTAssertEqual(file.lines, "x")
    }

    func testALinkInAFileIsFromThatFilesFolder() async {
        let body = prose
        let file = OpenFile(FileLink(path: "docs/a.md")) { _ in .page(self.page(body)) }
        await file.read()
        XCTAssertEqual(file.link(FileLink(path: "b.md", line: 2)), FileLink(path: "/work/docs/b.md", line: 2))
    }

    func testLinesAreCountedAsAnEditorCountsThem() {
        let lines = NumberedLines()
        lines.count("a\r\n\nçé\nlast\n", named: 2, to: 9)
        XCTAssertEqual(lines.starts, [0, 3, 4, 7])
        XCTAssertEqual(lines.named, 2...4, "a range past the end stops there")
        XCTAssertEqual([0, 2, 3, 4, 6, 11].map(lines.line(at:)), [1, 1, 2, 3, 3, 4])
        lines.count("", named: 1, to: nil)
        XCTAssertEqual(lines.starts, [0])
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
