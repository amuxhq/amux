import AmuxCore
import AmuxDesign
import AmuxWords
import UIKit
import SwiftUI
import XCTest
@testable import AmuxFeatures

/// A file's page on the phone, and the ways to it from the chat.
@MainActor
final class FileScreenTests: XCTestCase {
    /// A file read and laid out as its page is, on the line its link names.
    private func shown(
        _ text: String, line: UInt32? = nil, scopes: [CodeScope] = []
    ) async -> (view: FileTextView, file: OpenFile) {
        let file = OpenFile(FileLink(path: "b.rs", line: line)) { _ in
            .page(FilePage(
                path: "/a/b.rs", name: "b.rs", place: "b.rs", crumbs: [], size: 9, cut: false, line: line, scopes: scopes,
                body: .text(text: text)))
        }
        await file.read()
        let view = FileTextView()
        view.frame = CGRect(x: 0, y: 0, width: 390, height: 600)
        draw(text, of: file, in: view)
        return (view, file)
    }

    private func draw(
        _ text: String, of file: OpenFile, in view: FileTextView, size: CGFloat = 13,
        highlighting: CodeHighlighting = .plain
    ) {
        view.show(
            FileLines(
                text: text, file: file, marks: nil, size: size, design: .app, type: .large, highlighting: highlighting),
            picked: file.picked)
        view.layoutIfNeeded()
    }

    private func text(_ count: Int) -> String { (1...count).map { "line \($0)\n" }.joined() }

    private func shows(_ line: Int, _ view: FileTextView) throws -> Bool {
        let rect = try XCTUnwrap(view.numbered.rect(ofLine: line))
        return view.bounds.contains(CGPoint(x: 10, y: rect.midY + view.textContainerInset.top))
    }

    func testAFileOpensOnTheLineNamed() async throws {
        let (view, file) = await shown(text(2000), line: 1500)
        XCTAssertTrue(try shows(1500, view), "showing \(view.bounds) of \(view.contentSize)")
        XCTAssertEqual(view.numbered.picked, 1500...1500)
        XCTAssertNotNil(file.top)
    }

    func testThePageSaysWhatFunctionIsAtItsTop() async throws {
        let (view, file) = await shown(
            text(400), scopes: [CodeScope(line: 100, labels: ["impl Tide", "fn ebb"]), CodeScope(line: 300, labels: [])])
        var said: [String?] = []
        view.show(
            FileLines(
                text: text(400), file: file, marks: nil, size: 13, design: .app, type: .large, highlighting: .plain,
                scope: Binding(get: { said.last ?? nil }, set: { said.append($0) })),
            picked: nil)
        for line in [1, 150, 160, 350] {
            view.layoutManager.ensureLayout(for: view.textContainer)
            view.contentOffset.y = try XCTUnwrap(view.numbered.rect(ofLine: line)).midY + view.textContainerInset.top
            view.layoutIfNeeded()
            await Task.yield()
        }
        for _ in 0..<20 where said.count < 2 { try await Task.sleep(for: .milliseconds(10)) }
        XCTAssertEqual(said, ["fn ebb", nil], "once for each it comes to")
    }

    func testALinePastTheEndOpensTheFileAtItsLast() async throws {
        let (view, _) = await shown(text(10), line: 400)
        XCTAssertLessThanOrEqual(view.contentOffset.y, 0, "all of it fits")
    }

    func testReadingTheFileAgainKeepsTheReadersPlace() async throws {
        let (view, file) = await shown(text(2000), line: 1500)
        let before = view.contentOffset.y
        XCTAssertGreaterThan(before, 0)
        draw(text(2000) + "one more\n", of: file, in: view)
        XCTAssertEqual(view.contentOffset.y, before, accuracy: 1)
    }

    func testAnotherSizeKeepsTheLineAtTheTop() async throws {
        let (view, file) = await shown(text(2000), line: 1500)
        let top = try XCTUnwrap(file.top)
        draw(text(2000), of: file, in: view, size: 22)
        XCTAssertEqual(file.top, top)
    }

    /// Coming back to a file opens it where it was left, not on the line its
    /// link named.
    func testAFileDrawnAgainOpensWhereItWasLeft() async throws {
        let (view, file) = await shown(text(2000), line: 1500)
        let top = try XCTUnwrap(file.top)
        XCTAssertGreaterThan(top, 1400)
        file.unpick()
        let again = FileTextView()
        again.frame = view.frame
        draw(text(2000), of: file, in: again)
        XCTAssertEqual(file.top, top)
    }

    /// A file is coloured where it is read, and the rest as it is reached.
    func testColoursFollowTheReader() async throws {
        let text = text(2000)
        let (view, file) = await shown(text, line: 1500)
        let before = view.contentOffset.y
        let words = text.split(separator: "\n").map(String.init)
        let code = HighlightedCode(
            lines: words.map { _ in [0, 4, 1] }, hashes: words.map { HighlightedCode.lineHash($0) })
        let highlighting = CodeHighlighting { _ in code }
        let again = FileTextView()
        again.frame = view.frame
        draw(text, of: file, in: again, highlighting: highlighting)
        let keyword = Design.app.ink(.keyword).uiColor.resolvedColor(with: again.traitCollection)
        func coloured(_ line: Int) -> Bool {
            let ink = again.textStorage.attribute(
                .foregroundColor, at: again.numbered.starts[line - 1], effectiveRange: nil) as? UIColor
            return ink?.resolvedColor(with: again.traitCollection) == keyword
        }
        await again.colouring?.value
        XCTAssertTrue(coloured(1500))
        XCTAssertFalse(coloured(1))
        XCTAssertEqual(again.contentOffset.y, before, accuracy: 20)
        again.contentOffset = .zero
        again.layoutIfNeeded()
        XCTAssertTrue(coloured(1))
    }

    /// What goes to another app under a file's name is that file, whole.
    func testOnlyAWholeFileIsShared() async {
        func shared(_ body: FileBody, cut: Bool) async -> SharedFile? {
            let page = FilePage(
                path: "/a/b.rs", name: "b.rs", place: "b.rs", crumbs: [], size: 9, cut: cut, scopes: [], body: body)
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
