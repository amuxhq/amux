import AmuxCore
import AmuxDesign
import AmuxFixtures
import AmuxWords
import SwiftUI
import UIKit
import XCTest
@testable import AmuxFeatures

/// The phone's review page: where its rows land on a page a third as wide
/// as a window, how a finger picks lines, and the composer's one button
/// beside the review's chip.
@MainActor
final class ReviewPageTests: XCTestCase {
    /// The page laid out as on a phone.
    private func feed(
        _ page: ReviewPage, above: (() -> AnyView)? = nil, reported: ReportedElements = ReportedElements()
    ) -> (feed: ReviewFeedView, session: ReviewSession, hands: ReviewHands) {
        let session = ChatModel(source: PerfReviewSource(initialPage: page, allFileRows: [:])).openReviewPage()
        let hands = ReviewHands()
        let feed = ReviewFeedView(env: Self.env(reports: true))
        feed.frame = CGRect(x: 0, y: 0, width: 393, height: 700)
        update(feed, session, hands, above: above, signature: 1, reported: reported)
        return (feed, session, hands)
    }

    private static func env(reports: Bool = false, size: CGFloat = 13) -> ReviewHostEnvironment {
        ReviewHostEnvironment(
            design: .app, dynamicTypeSize: .large, size: size, reportsElements: reports, reportedPrefix: "review.",
            reportsGeometry: reports)
    }

    private func update(
        _ feed: ReviewFeedView, _ session: ReviewSession, _ hands: ReviewHands, above: (() -> AnyView)?, signature: Int,
        reported: ReportedElements, size: CGFloat = 13
    ) {
        feed.update(
            session: session, env: Self.env(reports: true, size: size), aboveSignature: signature, footHeight: 0,
            hands: hands, reported: reported, touches: ReviewTouches(), above: above)
        feed.layoutIfNeeded()
    }

    func testEveryKindOfRowIsLaidOutAndReportedOnce() {
        let reported = ReportedElements()
        let file = StillReview.File(
            StillReview.link, """
            @ 1 1
            +let one = 1;
            ! draft c1 | Several words
            ~ 60 fn 80
             let two = 2;
            """)
        let picture = StillReview.File("a.png").with { $0.noLines = .binary }
        let (feed, session, hands) = feed(
            StillReview.page([file, picture], rounds: 1, sinceFiles: 1), above: { AnyView(Text("Above")) }, reported: reported)
        XCTAssertEqual(feed.index.sections.map(\.path), [StillReview.link, "a.png"])
        XCTAssertGreaterThan(feed.index.sections[0].top, 0, "what stands above has its room")
        for index in session.page.rows.indices {
            XCTAssertGreaterThan(feed.index.frame(ofGlobalRow: index, width: 393)?.height ?? 0, 10, "row \(index)")
        }
        update(feed, session, hands, above: { AnyView(Text("Above, longer")) }, signature: 2, reported: reported)

        let names = reported.elements.map(\.identifier)
        for name in ["review.file", "review.comment", "review.break"] {
            XCTAssertTrue(names.contains(name), "expected \(name) in \(names)")
        }
        XCTAssertFalse(names.contains { $0.hasPrefix("review.review.") }, "the prefix filters, and is not added")
    }

    /// A file gone to lands under the bar with its head at the top, and the
    /// head then stays there while its lines are read.
    func testGoingToAFilePutsItsHeadAtTheTop() throws {
        let lines = (1...80).map { "+let line = \($0);" }.joined(separator: "\n")
        let page = StillReview.page(["a.rs", "b.rs", "c.rs"].map { StillReview.File($0, "@ 1 1\n" + lines) })
        let (feed, _, hands) = feed(page)
        hands.go(to: "f/b.rs")
        feed.layoutIfNeeded()
        let top = try XCTUnwrap(feed.index.sectionTop(forPath: "b.rs"))
        XCTAssertEqual(feed.contentOffset.y, top, accuracy: 1)
        XCTAssertEqual(hands.reading, "b.rs")
        XCTAssertEqual(feed.index.stickyHeader(forViewportMinY: top + 300)?.file.path, "b.rs")
    }

    /// Two fingers set another size: the line at the top is still the one
    /// read.
    func testAnotherSizeKeepsTheLineAtTheTop() throws {
        let lines = (1...200).map { "+let line = \($0);" }.joined(separator: "\n")
        let page = StillReview.page([StillReview.File("a.rs", "@ 1 1\n" + lines)])
        let (feed, session, hands) = feed(page)
        feed.setContentOffset(CGPoint(x: 0, y: 2_000), animated: false)
        let read = try XCTUnwrap(feed.index.lineRead(atY: 2_000)).line.newLine
        update(feed, session, hands, above: nil, signature: 1, reported: ReportedElements(), size: 20)
        XCTAssertEqual(try XCTUnwrap(feed.index.lineRead(atY: feed.contentOffset.y + 1)).line.newLine, read)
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
}
