import AmuxReview
import AmuxValues
import CoreText
import Foundation
import XCTest

/// Where a review's rows are, which both apps scroll, press and search by.
@MainActor
final class ReviewPageTests: XCTestCase {
    private static let height: ReviewSectionIndex.RowHeight = { row, measured, _ in
        switch row.of {
        case .file: 36
        case .comment: measured ?? 68
        default: 20
        }
    }

    private func index(_ files: [TestReview.File]) -> ReviewSectionIndex {
        var index = ReviewSectionIndex(bottomPadding: 12)
        index.sync(sections: Self.sections(TestReview.page(files)), heightForRow: Self.height)
        return index
    }

    private static func sections(_ page: ReviewPage, revisions: [String: UInt64] = [:]) -> [ReviewSectionInput] {
        let heads = page.rows.indices.filter { page.rows[$0].key.hasPrefix("f/") }
        return zip(heads, heads.dropFirst() + [page.rows.count]).map { start, end in
            let path = String(page.rows[start].key.dropFirst(2))
            return ReviewSectionInput(
                path: path, revision: revisions[path] ?? 1, rowOffset: start, rows: Array(page.rows[start..<end]))
        }
    }

    private let a = TestReview.File("a.rs", "+one\n+two\n+three")
    private let b = TestReview.File("b.rs", "+one\n! draft c1 | Check this\n+two")

    func testAPressLandsOnTheLineUnderItAndADragHoldsWithinItsFile() {
        let index = index([a, b])
        // a.rs is 36 + 3 × 20; b.rs starts at 96 with its comment at 152.
        XCTAssertEqual(index.sections.map(\.top), [0, 96])
        XCTAssertEqual(index.totalHeight, 96 + 36 + 20 + 68 + 20 + 12)
        XCTAssertNil(index.codeLine(atY: 10, withinSection: nil), "a head is not a line")
        XCTAssertEqual(index.codeLine(atY: 37, withinSection: nil)?.globalIndex, 1)
        XCTAssertEqual(index.codeLine(atY: 90, withinSection: nil)?.globalIndex, 3)
        XCTAssertNil(index.codeLine(atY: 170, withinSection: nil), "nor is a comment")
        XCTAssertNil(index.codeLine(atY: 170, withinSection: 1), "over one a drag holds where it was")
        XCTAssertEqual(index.codeLine(atY: 5, withinSection: 0)?.globalIndex, 1, "above the first line")
        XCTAssertEqual(index.codeLine(atY: 230, withinSection: 0)?.globalIndex, 3, "past the last")
    }

    func testAFilesHeadStaysUntilTheNextPushesItUp() {
        let index = index([a, b])
        XCTAssertNil(index.stickyHeader(forViewportMinY: 0))
        XCTAssertEqual(index.stickyHeader(forViewportMinY: 40)?.y, 40)
        XCTAssertEqual(index.stickyHeader(forViewportMinY: 80)?.file.path, "a.rs")
        XCTAssertEqual(index.stickyHeader(forViewportMinY: 80)?.y, 60)
    }

    func testOneFileChangingMovesTheRestWithoutLayingThemOutAgain() {
        var index = index([a, b])
        XCTAssertTrue(index.setMeasuredHeight(100, forKey: "c/c1", inSection: 1, heightForRow: Self.height).changed)
        XCTAssertEqual(index.sections[1].height, 36 + 20 + 100 + 20)

        let folded = TestReview.page([a.with { $0.folded = true }, b])
        index.sync(
            sections: Self.sections(folded, revisions: ["a.rs": 2]),
            heightForRow: { row, measured, dropping in
                XCTAssertNotEqual(row.key, "l/b.rs/0/1", "b.rs is as it was")
                return Self.height(row, measured, dropping)
            })
        XCTAssertEqual(index.sections[0].height, 36)
        XCTAssertEqual(index.sections[1].top, 36)
        XCTAssertEqual(index.sections[1].rowOffset, 1)
    }

    /// Several files' lines can come at once, above the reader and under
    /// them: the place held is the file's when its own row has gone.
    func testAReaderOnAFileStillLoadingStaysOnItAsTheLinesCome() throws {
        let loading = ["a.rs", "b.rs", "c.rs"].map { TestReview.File($0).with { $0.loading = true } }
        var index = index(loading)
        let anchor = try XCTUnwrap(index.captureAnchor(atViewportMinY: index.sections[1].top + 40))
        XCTAssertEqual(anchor.rowKey, "w/b.rs")

        let lines = (1...10).map { "+line \($0)" }.joined(separator: "\n")
        let came = TestReview.page([TestReview.File("a.rs", lines), TestReview.File("b.rs", lines), loading[2]])
        index.sync(sections: Self.sections(came, revisions: ["a.rs": 2, "b.rs": 2]), heightForRow: Self.height)
        XCTAssertEqual(index.resolveAnchor(anchor), index.sections[1].top)
        XCTAssertEqual(index.location(ofKey: "f/c.rs")?.globalIndex, 22)
    }

    func testWhatIsOnScreenIsFetchedFirstThenWhatComesNext() {
        XCTAssertEqual(
            ReviewPriorityOrder.prioritizedPaths(
                visibleRange: 1..<2, sectionPaths: ["a.rs", "b.rs", "c.rs"], toFetch: ["a.rs", "b.rs", "c.rs"]),
            ["b.rs", "c.rs", "a.rs"])
    }

    /// The arrows stop at each run of changed lines once, in the next file
    /// after the last of one.
    func testTheArrowsGoFromChangeToChangeAcrossFiles() throws {
        let index = index([
            TestReview.File("a.rs", " one\n-two\n+two\n three\n+four"), TestReview.File("b.rs", " one\n+two"),
        ])
        var stops: [String] = []
        var y: CGFloat = 0
        while let next = index.change(after: y, forward: true) {
            stops.append(next.key)
            y = next.top
        }
        XCTAssertEqual(stops, ["l/a.rs/2/0", "l/a.rs/0/4", "l/b.rs/0/2"])
        XCTAssertEqual(index.change(after: y, forward: false)?.key, "l/a.rs/0/4")
        XCTAssertNil(index.change(after: 10, forward: false))
    }

    /// All of a file opens at the line being read in its change.
    func testAWholeFileOpensAtTheLineReadInItsChange() throws {
        let index = index([TestReview.File("a.rs", " one\n-two\n three"), TestReview.File("b.rs", " one")])
        let removed = try XCTUnwrap(index.change(after: 0, forward: true)).top
        XCTAssertEqual(index.lineLeft(atY: 0, in: "a.rs"), 1)
        XCTAssertEqual(index.lineLeft(atY: removed + 1, in: "a.rs"), 2, "after a line taken out, the next one there")
        XCTAssertNil(index.lineLeft(atY: 0, in: "b.rs"), "it is another file being read")
    }

    func testTheHeadNamesWhatTheLineAtTheTopIsIn() throws {
        let file = TestReview.File("a.rs", " use x;\n# fn open | impl Store\n+    let y = 1;")
        let index = index([file])
        XCTAssertNil(try XCTUnwrap(index.lineRead(atY: 40)).line.scope)
        let read = try XCTUnwrap(index.lineRead(atY: 60))
        XCTAssertEqual(read.line.scope.map { read.file.scopes[Int($0)].labels }, ["impl Store", "fn open"])
    }

    /// A phone has no room for the indentation that everything between two
    /// breaks shares.
    func testTheIndentationALineSharesWithItsNeighboursIsLeftOutWhereThereIsNoRoom() {
        let page = TestReview.page([
            TestReview.File("a.rs", "         let one = 1;\n+            two();\n \n~ 30\n     three();\n+    four();"),
        ])
        var index = ReviewSectionIndex(dropsSharedIndent: true)
        index.sync(sections: Self.sections(page), heightForRow: Self.height)
        XCTAssertEqual(index.sections[0].dropped, [8, 8, 8, 8, 4, 4, 4])
    }

    /// Numbers are drawn glyph by glyph, apart from the code's lines, and
    /// land on the row's baseline in a context whose y runs down.
    func testTheGuttersNumbersAreDrawnOnTheirRow() throws {
        let font = CTFontCreateUIFontForLanguage(.userFixedPitch, 12, nil)!
        let glyphs = ReviewGlyphTable(font: font)
        let (width, height) = (100, 60)
        let context = try XCTUnwrap(CGContext(
            data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: width,
            space: CGColorSpaceCreateDeviceGray(), bitmapInfo: CGImageAlphaInfo.none.rawValue))
        context.translateBy(x: 0, y: CGFloat(height))
        context.scaleBy(x: 1, y: -1)
        // The second of three rows.
        glyphs.drawNumber(
            147, rightEdge: 60, baselineY: 20 + ReviewGlyphTable.baseline(in: 20, font: font),
            color: CGColor(gray: 1, alpha: 1), in: context)
        let pixels = try XCTUnwrap(context.data).bindMemory(to: UInt8.self, capacity: width * height)
        let inked = (0..<height).filter { y in (0..<width).contains { pixels[y * width + $0] > 0 } }
        XCTAssertFalse(inked.isEmpty)
        XCTAssertTrue(inked.allSatisfy { (20..<40).contains($0) }, "\(inked)")
    }

    func testTheMapListsAFilesChangedDefinitionsUnderIt() {
        let link = "crates/relay/src/link.rs"
        let outline = { (word: String, name: String, added: UInt32, removed: UInt32) in
            ReviewOutlineEntry(
                word: word, name: name, scope: ["\(word) \(name)"], added: added, removed: removed, gone: false,
                target: "l/\(link)/0/1")
        }
        let head = { (path: String, entries: [ReviewOutlineEntry]) in
            ReviewFileHead(
                path: path, oldPath: nil, status: .modified, added: 1, removed: 0, binary: false, language: "",
                flags: [], folded: false, read: false, opened: false, changedSinceLast: false, inChange: true,
                comments: 0, outline: entries, scopes: [])
        }
        let heads = [
            head("Cargo.lock", []),
            head("apps/apple/Packages/AmuxCore/Sources/AmuxWords/LinkWords.swift", [outline("func", "label", 1, 0)]),
            head("crates/relay/src/greeting.rs", []),
            head("crates/relay/src/hello.rs", [outline("fn", "hello", 1, 0)]),
            head(link, [
                outline("struct", "Link", 1, 0),
                outline("async fn", "settled", 3, 0),
                outline("async fn", "reconnected", 5, 2),
            ]),
        ]
        let items = ReviewMap.items(heads) { $0.path == link }
        let drawn = items.map { item -> String in
            switch item {
            case .folder(let path): path + "/"
            case .file(let head, let open): (head.path as NSString).lastPathComponent + (open.map { $0 ? " ⌄" : " ›" } ?? "")
            case .definition(_, let entry): "\(entry.word) \(entry.name) +\(entry.added) −\(entry.removed)"
            }
        }
        XCTAssertEqual(drawn, [
            "Cargo.lock", "apps/apple/Packages/AmuxCore/Sources/AmuxWords/", "LinkWords.swift ›", "crates/relay/src/",
            "greeting.rs", "hello.rs ›", "link.rs ⌄", "struct Link +1 −0", "async fn settled +3 −0", "async fn reconnected +5 −2",
        ])
    }
}

/// Minimal test-only review page builder for layout/navigation unit tests.
private enum TestReview {
    struct File {
        var path: String
        var patch: String
        var folded = false
        var loading = false

        init(_ path: String, _ patch: String = "") {
            self.path = path
            self.patch = patch
        }

        func with(_ change: (inout File) -> Void) -> File {
            var copy = self
            change(&copy)
            return copy
        }
    }

    static func page(_ files: [File]) -> ReviewPage {
        ReviewPage(header: nil, banners: [], rows: files.flatMap(rows), empty: nil, toFetch: [], opening: false)
    }

    private static func rows(_ file: File) -> [ReviewRow] {
        let path = file.path
        var rows: [ReviewRow] = []
        var scopes: [CodeScope] = []
        var old: UInt32 = 1, new: UInt32 = 1
        var added: UInt32 = 0, removed: UInt32 = 0, comments: UInt32 = 0

        for written in file.patch.split(separator: "\n", omittingEmptySubsequences: false) where !written.isEmpty {
            let rest = String(written.dropFirst())
            switch written.first {
            case "#":
                let parts = rest.components(separatedBy: " | ").map { $0.trimmingCharacters(in: .whitespaces) }
                let labels = Array(parts.dropFirst()) + [parts[0]].filter { !$0.isEmpty }
                scopes.append(CodeScope(line: new, labels: labels))
            case "~":
                let hidden = UInt32(rest.split(separator: " ")[0])!
                let offered = ReviewBreak(
                    path: path, hidden: hidden, scope: scopes.last?.labels ?? [], all: nil, whole: nil, up: nil,
                    down: nil, loading: false)
                rows.append(ReviewRow(key: "b/\(path)/\(new)", of: .break(offered)))
                old += hidden
                new += hidden
            case "!":
                let parts = rest.components(separatedBy: " | ")
                let names = parts[0].split(separator: " ")
                guard case .line(var line)? = rows.last?.of else { continue }
                line.commented = true
                rows[rows.count - 1].of = .line(line)
                let at = line.newLine ?? line.oldLine ?? 1
                comments += 1
                let id = String(names[1])
                let state: ReviewCommentState = names[0] == "draft" ? .draft : .sent(round: UInt32(names[0])!)
                rows.append(ReviewRow(
                    key: "c/\(id)",
                    of: .comment(ReviewCommentRow(
                        id: Array(id.utf8), path: path, text: parts[1], state: state,
                        at: .lines(start: at, end: at), changedNear: false, scope: [], snippet: [], folded: false))))
            default:
                let kind: LineKind = written.first == "+" ? .added : written.first == "-" ? .removed : .context
                let line = ReviewCodeLine(
                    path: path, kind: kind, oldLine: kind == .added ? nil : old, newLine: kind == .removed ? nil : new,
                    text: rest, runs: rest.isEmpty ? [] : [ReviewRun(len: UInt32(rest.utf8.count), kind: .plain, changed: false)],
                    commented: false, extra: false, scope: scopes.isEmpty ? nil : UInt32(scopes.count - 1))
                let key = "l/\(path)/\(line.oldLine ?? 0)/\(line.newLine ?? 0)"
                if kind == .added { added += 1 } else if kind == .removed { removed += 1 }
                rows.append(ReviewRow(key: key, of: .line(line)))
                if kind != .added { old += 1 }
                if kind != .removed { new += 1 }
            }
        }

        let head = ReviewFileHead(
            path: path, oldPath: nil, status: .modified, added: added, removed: removed, binary: false, language: "",
            flags: [], folded: file.folded, read: false, opened: false, changedSinceLast: false, inChange: true,
            comments: comments, outline: [], scopes: scopes)
        let top = ReviewRow(key: "f/\(path)", of: .file(head))
        if file.folded { return [top] }
        if file.loading { return [top, ReviewRow(key: "w/\(path)", of: .loading(path: path))] }
        return [top] + rows
    }
}
