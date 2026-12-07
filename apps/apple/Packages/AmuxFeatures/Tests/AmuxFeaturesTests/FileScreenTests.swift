import AmuxCore
import AmuxDesign
import AmuxWords
import UIKit
import XCTest
@testable import AmuxFeatures

/// A file's page on the phone, and the ways to it from the chat.
@MainActor
final class FileScreenTests: XCTestCase {
    private let theme = IOSFeedTheme.of(design: .app, dynamicTypeSize: .large)

    private func shown(_ text: String, line: UInt32? = nil) -> FileTextView {
        let view = FileTextView()
        view.frame = CGRect(x: 0, y: 0, width: 390, height: 600)
        view.show(FileLines(
            text: text, path: "/a/b.rs", line: line, lastLine: nil, theme: theme, highlighting: .plain))
        view.layoutIfNeeded()
        return view
    }

    private func text(_ count: Int) -> String { (1...count).map { "line \($0)\n" }.joined() }

    func testAFileOpensOnTheLineNamed() throws {
        let view = shown(text(2000), line: 1500)
        let rect = try XCTUnwrap(view.numbered.rect(ofLine: 1500))
        XCTAssertTrue(
            view.bounds.contains(CGPoint(x: 10, y: rect.midY + view.textContainerInset.top)),
            "line at \(rect), showing \(view.bounds) of \(view.contentSize)")
    }

    func testALinePastTheEndOpensTheFileAtItsTop() {
        XCTAssertLessThanOrEqual(shown(text(10), line: 400).contentOffset.y, 0)
    }

    func testReadingTheFileAgainKeepsTheReadersPlace() {
        let view = shown(text(2000), line: 1500)
        let before = view.contentOffset.y
        XCTAssertGreaterThan(before, 0)
        view.show(FileLines(
            text: text(2000) + "one more\n", path: "/a/b.rs", line: 1500, lastLine: nil, theme: theme,
            highlighting: .plain))
        view.layoutIfNeeded()
        XCTAssertEqual(view.contentOffset.y, before, accuracy: 1)
    }

    /// What goes to another app under a file's name is that file, whole.
    func testOnlyAWholeFileIsShared() async {
        func shared(_ body: FileBody, cut: Bool) async -> SharedFile? {
            let page = FilePage(path: "/a/b.rs", name: "b.rs", size: 9, cut: cut, body: body)
            let file = OpenFile(FileLink(path: "b.rs")) { _ in .page(page) }
            await file.read()
            return SharedFile(file)
        }
        let whole = await shared(.text(text: "x"), cut: false)
        XCTAssertEqual(whole?.bytes, Data("x".utf8))
        XCTAssertEqual(whole?.name, "b.rs")
        let cut = await shared(.text(text: "x"), cut: true)
        XCTAssertNil(cut)
        let other = await shared(.other, cut: false)
        XCTAssertNil(other)
    }

    func testTextFindsWhatOpensItsFiles() {
        final class Opening: UIView, IOSFileOpening {
            var opened: [FileLink] = []
            func open(file: FileLink) { opened.append(file) }
        }
        let outer = Opening()
        let middle = UIView()
        let words = IOSSelectableTextView()
        outer.addSubview(middle)
        middle.addSubview(words)
        words.fileOpening?.open(file: FileLink(path: "a.rs"))
        XCTAssertEqual(outer.opened, [FileLink(path: "a.rs")])
    }
}
