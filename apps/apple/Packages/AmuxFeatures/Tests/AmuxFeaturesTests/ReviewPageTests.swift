import AmuxCore
import AmuxDesign
import AmuxWords
import SwiftUI
import UIKit
import XCTest
@testable import AmuxFeatures

/// The phone's review page draws the shared page's rows as handed; what it
/// decides itself is which head each row is pinned under, what its file
/// menu says of a file, and the composer's one button beside the review's
/// chip.
@MainActor
final class ReviewPageTests: XCTestCase {
    private func head(_ path: String, added: UInt32 = 0, removed: UInt32 = 0, comments: UInt32 = 0) -> ReviewRow {
        ReviewRow(key: "f/\(path)", of: .file(ReviewFileHead(
            path: path,
            oldPath: nil,
            status: .modified,
            added: added,
            removed: removed,
            binary: false,
            language: "",
            flags: [],
            folded: false,
            changedSinceLast: false,
            inChange: true,
            comments: comments,
            outline: [])))
    }

    private func note(_ key: String) -> ReviewRow {
        ReviewRow(key: key, of: .loading(path: key))
    }

    /// Every row is pinned under the head of the file it follows, in page
    /// order, and a head with nothing under it, folded, still stands.
    func testRowsArePinnedUnderTheirFilesHeads() {
        let rows = [note("before"), head("a.rs"), note("a1"), note("a2"), head("b.rs"), head("c.rs"), note("c1")]
        let sections = ReviewSections(rows).all
        XCTAssertEqual(sections.map(\.head), [nil, 1, 4, 5])
        XCTAssertEqual(sections.map(\.rows), [[0], [2, 3], [], [6]])
        XCTAssertEqual(sections.map(\.id), ["above", "f/a.rs", "f/b.rs", "f/c.rs"])
        XCTAssertTrue(ReviewSections([]).all.isEmpty)
    }

    /// A drawn selection follows the finger through the lines of the file it
    /// began in: over another file's lines it holds at its file's last or
    /// first line, and over a comment between lines it holds where it was.
    func testADrawnSelectionStaysInTheFileItBeganIn() {
        let rows = [head("a.rs"), note("a1"), note("a2"), note("a3"), head("b.rs"), note("b1")]
        let file = SelectionDrag.file(of: 2, in: rows)
        XCTAssertEqual(file, 0..<4)
        XCTAssertEqual(SelectionDrag.file(of: 5, in: rows), 4..<6)
        // Lines 1 and 3 drawn with a comment between them; line 5 is the
        // next file's.
        let frames: [Int: CGRect] = [
            1: CGRect(x: 0, y: 100, width: 300, height: 20),
            3: CGRect(x: 0, y: 160, width: 300, height: 20),
            5: CGRect(x: 0, y: 240, width: 300, height: 20),
        ]
        XCTAssertEqual(SelectionDrag.line(at: 110, in: frames, within: nil), 1)
        XCTAssertEqual(SelectionDrag.line(at: 250, in: frames, within: nil), 5)
        XCTAssertEqual(SelectionDrag.line(at: 130, in: frames, within: nil), nil)
        XCTAssertEqual(SelectionDrag.line(at: 170, in: frames, within: file), 3)
        XCTAssertEqual(SelectionDrag.line(at: 130, in: frames, within: file), nil)
        XCTAssertEqual(SelectionDrag.line(at: 250, in: frames, within: file), 3)
        XCTAssertEqual(SelectionDrag.line(at: 40, in: frames, within: file), 1)
    }

    /// The list runs under a finger only in the bands at its edges, up at
    /// the top and down at the bottom, faster the deeper in, and at its
    /// fastest past the edge.
    func testTheListRunsUnderAFingerAtItsEdges() {
        let top: CGFloat = 100, bottom: CGFloat = 700
        XCTAssertEqual(SelectionDrag.speed(at: 400, top: top, bottom: bottom), 0)
        XCTAssertEqual(SelectionDrag.speed(at: top + SelectionDrag.edge, top: top, bottom: bottom), 0)
        let entering = SelectionDrag.speed(at: bottom - SelectionDrag.edge + 1, top: top, bottom: bottom)
        let deep = SelectionDrag.speed(at: bottom - 5, top: top, bottom: bottom)
        XCTAssertGreaterThan(entering, 0)
        XCTAssertGreaterThan(deep, entering)
        XCTAssertEqual(SelectionDrag.speed(at: bottom + 80, top: top, bottom: bottom), SelectionDrag.fastest)
        XCTAssertLessThan(SelectionDrag.speed(at: top + 10, top: top, bottom: bottom), 0)
        XCTAssertEqual(SelectionDrag.speed(at: top - 80, top: top, bottom: bottom), -SelectionDrag.fastest)
        // A list too short for two bands never runs.
        XCTAssertEqual(SelectionDrag.speed(at: 10, top: 0, bottom: 100), 0)
    }

    /// The file menu says what a file changed and its comments, leaving out
    /// what is nothing.
    func testTheFileMenuSaysWhatAFileChanged() {
        func summary(_ row: ReviewRow) -> String {
            guard case .file(let head) = row.of else { return "" }
            return ReviewWords.fileSummary(head)
        }
        XCTAssertEqual(summary(head("a.rs", added: 3, removed: 4, comments: 1)), "+3 \u{2212}4 · 1 comment")
        XCTAssertEqual(summary(head("a.rs", added: 2)), "+2")
        XCTAssertEqual(summary(head("a.rs", comments: 2)), "2 comments")
        XCTAssertEqual(summary(head("a.rs")), "")
    }

    /// The review's chip goes with or without words, so while the agent
    /// works a composer holding only the chip queues it rather than offering
    /// to interrupt.
    func testTheChipAloneSendsRatherThanInterrupts() {
        XCTAssertEqual(ComposerBox.primary(hasMessage: true, working: true), .send)
        XCTAssertEqual(ComposerBox.primary(hasMessage: false, working: true), .interrupt)
        XCTAssertEqual(ComposerBox.primary(hasMessage: false, working: false), .send)
    }

    /// A sent review names its round for good by its review and the input
    /// that sent it, so two sends are two rounds, even carrying the same
    /// comments, and a review started over is another.
    func testASentReviewNamesItsRoundByItsReviewAndInput() {
        let one = SentRound(sent: SentReviewRef(reviewId: [1], round: 1, inputId: [7]), text: "")
        let same = SentRound(sent: SentReviewRef(reviewId: [1], round: 3, inputId: [7]), text: "x")
        let next = SentRound(sent: SentReviewRef(reviewId: [1], round: 1, inputId: [8]), text: "")
        let over = SentRound(sent: SentReviewRef(reviewId: [2], round: 1, inputId: [7]), text: "")
        XCTAssertEqual(one.id, same.id)
        XCTAssertNotEqual(one.id, next.id, "another input is another message")
        XCTAssertNotEqual(one.id, over.id)
    }

    func testIOSLayoutIndexStickyHeadersAndFileClampedDrag() {
        let theme = IOSFeedTheme.of(design: .app, dynamicTypeSize: .large)
        let metrics = IOSReviewLayoutIndex.Metrics.make(theme: theme, width: 393)
        var index = IOSReviewLayoutIndex(metrics: metrics)

        func makeLine(_ path: String, _ n: UInt32) -> ReviewRow {
            ReviewRow(
                key: "l/\(path)/\(n)",
                of: .line(ReviewCodeLine(
                    path: path, kind: .added, oldLine: nil, newLine: n, text: "let x = \(n);",
                    runs: [], commented: false, extra: false)))
        }

        let secAHead = head("a.rs", added: 10)
        guard case .file(let headA) = secAHead.of else { return XCTFail() }
        let secARows = [secAHead] + (1...10).map { makeLine("a.rs", $0) }

        let secBHead = head("b.rs", added: 5)
        guard case .file(let headB) = secBHead.of else { return XCTFail() }
        let secBRows = [secBHead] + (1...5).map { makeLine("b.rs", $0) }

        let sections = [
            ReviewFileSection(path: "a.rs", head: headA, rows: secARows, rowOffset: 0, revision: 1),
            ReviewFileSection(path: "b.rs", head: headB, rows: secBRows, rowOffset: secARows.count, revision: 1),
        ]
        index.sync(sections: sections)

        XCTAssertEqual(index.sections.count, 2)
        XCTAssertEqual(index.sectionTop(forPath: "a.rs"), 0)
        let bTop = index.sectionTop(forPath: "b.rs")!
        XCTAssertGreaterThan(bTop, 100)

        // Sticky header pins at viewport minY while inside section A.
        let midA = bTop * 0.5
        let stickyMid = index.stickyHeader(forViewportMinY: midA)
        XCTAssertEqual(stickyMid?.file.path, "a.rs")
        XCTAssertEqual(stickyMid?.y, midA)

        // Sticky header clamps above section B when B's header approaches.
        let nearB = bTop - 10
        let stickyNear = index.stickyHeader(forViewportMinY: nearB)
        XCTAssertEqual(stickyNear?.file.path, "a.rs")
        XCTAssertEqual(stickyNear?.y, bTop - index.sections[0].headHeight)

        // Dragging past section A's bottom clamps to A's last line (global index 10), never B's lines.
        XCTAssertEqual(index.codeLine(atY: bTop + 50, withinSection: 0), 10)
        // Dragging above section A clamps to A's first code line (global index 1).
        XCTAssertEqual(index.codeLine(atY: -20, withinSection: 0), 1)
        XCTAssertEqual(index.topFilePath(forViewportMinY: bTop + 5), "b.rs")
    }

    /// Hosting a visible comment card, a gap row, and an `above` section must
    /// measure and lay out cleanly without triggering Swift exclusivity traps,
    /// and driving-door reporting must publish the hosted rows without
    /// duplicating prefixes.
    func testIOSFeedViewHostsCommentsGapsAndAboveWithoutExclusivityTrap() {
        let headRow = head("a.rs", added: 1, comments: 1)
        let lineRow = ReviewRow(
            key: "l/a.rs/1",
            of: .line(ReviewCodeLine(
                path: "a.rs", kind: .added, oldLine: nil, newLine: 1, text: "let x = 1;",
                runs: [], commented: true, extra: false)))
        let commentRow = ReviewRow(
            key: "c/0102",
            of: .comment(ReviewCommentRow(
                id: [1, 2], path: "a.rs", text: "Multi-line\ncomment\nbody for height measurement",
                state: .draft, at: .lines(start: 1, end: 1), changedNear: false, scope: [], snippet: [], folded: false)))
        let gapRow = ReviewRow(
            key: "g/a.rs/0",
            of: .gap(ReviewGap(
                path: "a.rs",
                hidden: 20,
                up: ReviewContextAsk(path: "a.rs", commit: "5555", start: 2, end: 12, definition: nil),
                down: ReviewContextAsk(path: "a.rs", commit: "5555", start: 12, end: 22, definition: nil),
                loading: false)))
        let page = ReviewPage(
            header: ReviewHeader(
                baseBranch: "main",
                baseCommit: "bbbb",
                snapshot: "5555",
                view: .all,
                comparedWith: "bbbb",
                comparedBase: "",
                views: [ReviewViewTab(view: .all, files: 1), ReviewViewTab(view: .sinceLast, files: 1)],
                rounds: 1,
                files: 1,
                added: 1,
                removed: 0,
                drafts: 1,
                sent: 0,
                discardDrafts: true,
                startOver: false),
            banners: [],
            rows: [headRow, lineRow, commentRow, gapRow],
            empty: nil,
            toFetch: [],
            opening: false)

        let source = PerfReviewSource(initialPage: page, allFileRows: ["a.rs": page.rows])
        let model = ChatModel(source: source)
        let session = model.openReviewPage()
        let theme = IOSFeedTheme.of(design: .app, dynamicTypeSize: .large)
        let env = ReviewHostEnvironment(
            design: .app,
            dynamicTypeSize: .large,
            reportsElements: true,
            reportedPrefix: "review.",
            reportsGeometry: true)
        let reported = ReportedElements()
        let visibleFile = IOSReviewVisibleFile()

        let feed = IOSReviewFeedView(theme: theme, env: env)
        feed.frame = CGRect(x: 0, y: 0, width: 393, height: 852)
        feed.update(
            session: session,
            theme: theme,
            env: env,
            hasAbove: true,
            aboveSignature: 1,
            footHeight: 0,
            visibleFile: visibleFile,
            reported: reported,
            onTapLine: { _ in },
            onCommentOnFile: { _ in },
            onEditComment: { _ in },
            buildAbove: { AnyView(Text("Above")) })
        feed.layoutIfNeeded()

        // Re-updating with a new aboveSignature must refresh without crashing.
        feed.update(
            session: session,
            theme: theme,
            env: env,
            hasAbove: true,
            aboveSignature: 2,
            footHeight: 0,
            visibleFile: visibleFile,
            reported: reported,
            onTapLine: { _ in },
            onCommentOnFile: { _ in },
            onEditComment: { _ in },
            buildAbove: { AnyView(Text("Above Updated")) })
        feed.layoutIfNeeded()

        let ids = Set(reported.elements.map(\.identifier))
        XCTAssertTrue(ids.contains("review.views"), "expected review.views in \(ids)")
        XCTAssertTrue(ids.contains("review.file"), "expected review.file in \(ids)")
        XCTAssertTrue(ids.contains("review.comment"), "expected review.comment in \(ids)")
        XCTAssertTrue(ids.contains("review.gap"), "expected review.gap in \(ids)")
        XCTAssertTrue(ids.contains("review.gap.up"), "expected review.gap.up in \(ids)")
        XCTAssertTrue(ids.contains("review.gap.down"), "expected review.gap.down in \(ids)")
        XCTAssertFalse(ids.contains { $0.hasPrefix("review.review.") }, "prefix must filter, not double-prepend")
    }
}
