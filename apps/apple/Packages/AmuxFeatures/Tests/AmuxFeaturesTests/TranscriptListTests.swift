import AmuxFixtures
import AmuxWords
import AmuxCore
import AmuxDesign
import SwiftUI
import UIKit
import XCTest
@testable import AmuxFeatures

/// The list's own behaviour, laid out in a collection view without a window.
@MainActor
final class TranscriptListTests: XCTestCase {
    func testAskingForRowsChangesNoHeight() throws {
        // UIKit asks for rows at moments of its own, among them while a
        // finger moves the list, ahead of the scroll callback that reads
        // where the reader is. A height changing there meets that callback
        // with the offset not yet answering it.
        let chat = StubChat(
            rows: (0..<200).map { row("m\($0)", UInt64($0)) }, hasOlder: false)
        let model = ChatModel(source: chat)
        let list = FeedCoordinator(
            model: model, environment: environment(), reported: ReportedElements())
        list.view.frame = CGRect(x: 0, y: 0, width: 390, height: 600)
        list.update(
            items: model.ids.map { .row($0) }, notices: [], environment: environment(),
            revision: model.revision, toNewest: model.toNewest, insets: EdgeInsets())
        list.view.layoutIfNeeded()
        let layout = try XCTUnwrap(list.view.collectionViewLayout as? FeedLayout)
        let before = layout.collectionViewContentSize.height

        _ = layout.layoutAttributesForElements(in: CGRect(x: 0, y: 0, width: 390, height: 600))

        XCTAssertEqual(layout.collectionViewContentSize.height, before)
    }

    func testATypeSizeChangeMeasuresTheRowsAgain() {
        // A hosted row takes the type size the screen carries in; when it
        // changes, in Settings or by the driving door, every cached height
        // is stale and the rows are measured again at the new size.
        let chat = StubChat(rows: (0..<10).map { row("m\($0)", UInt64($0)) }, hasOlder: false)
        let model = ChatModel(source: chat)
        let list = FeedCoordinator(
            model: model, environment: environment(), reported: ReportedElements())
        list.view.frame = CGRect(x: 0, y: 0, width: 390, height: 600)
        let items = model.ids.map { ListItem.row($0) }
        list.update(
            items: items, notices: [], environment: environment(), revision: model.revision,
            toNewest: model.toNewest, insets: EdgeInsets())
        list.view.layoutIfNeeded()
        let before = list.view.layoutAttributesForItem(at: IndexPath(item: 0, section: 0))!.frame.height

        list.update(
            items: items, notices: [], environment: environment(typeSize: .accessibility3),
            revision: model.revision, toNewest: model.toNewest, insets: EdgeInsets())
        list.view.layoutIfNeeded()
        let after = list.view.layoutAttributesForItem(at: IndexPath(item: 0, section: 0))!.frame.height

        XCTAssertGreaterThan(after, before, "the row kept its height at the old size")
    }

    func testARowLandingBelowMeasuresTheRowAboveAgain() {
        // A step's rail runs on into a step drawn below it, with a shorter
        // gap under it than a step that ends its run. The step above does
        // not change when one lands under it, but its height does.
        let chat = StubChat(rows: [row("p0", 0), step("s1", 1)], hasOlder: false)
        let model = ChatModel(source: chat)
        let list = FeedCoordinator(
            model: model, environment: environment(), reported: ReportedElements())
        list.view.frame = CGRect(x: 0, y: 0, width: 390, height: 600)
        list.update(
            items: model.ids.map { .row($0) }, notices: [], environment: environment(),
            revision: model.revision, toNewest: model.toNewest, insets: EdgeInsets())
        list.view.layoutIfNeeded()
        let alone = list.view.layoutAttributesForItem(at: IndexPath(item: 1, section: 0))!.frame.height

        model.apply(chat.land(step("s2", 2)))
        list.update(
            items: model.ids.map { .row($0) }, notices: [], environment: environment(),
            revision: model.revision, toNewest: model.toNewest, insets: EdgeInsets())
        list.view.layoutIfNeeded()
        let joined = list.view.layoutAttributesForItem(at: IndexPath(item: 1, section: 0))!.frame.height

        XCTAssertEqual(model.ids, ["p0", "s1", "s2"])
        XCTAssertEqual(joined, alone - (RowGrid.afterRun - RowGrid.inRun), "the step kept the gap of a run's end")
    }

    func testAFollowingListKeepsItsNewestRowAboveAStandingAreaThatGrows() {
        // The keyboard coming up, a notice appearing above the composer, a
        // taller card docking: the bottom inset grows while the reader
        // follows. The newest row must stay above it, not under it.
        let chat = StubChat(rows: (0..<40).map { row("m\($0)", UInt64($0)) }, hasOlder: false)
        let model = ChatModel(source: chat)
        let list = FeedCoordinator(
            model: model, environment: environment(), reported: ReportedElements())
        list.view.frame = CGRect(x: 0, y: 0, width: 390, height: 600)
        list.update(
            items: model.ids.map { .row($0) }, notices: [], environment: environment(),
            revision: model.revision, toNewest: model.toNewest, insets: EdgeInsets())
        list.view.layoutIfNeeded()
        XCTAssertEqual(list.view.contentOffset.y, list.view.bottomOffset, accuracy: 0.5)

        list.update(
            items: model.ids.map { .row($0) }, notices: [], environment: environment(),
            revision: model.revision, toNewest: model.toNewest,
            insets: EdgeInsets(top: 0, leading: 0, bottom: 300, trailing: 0))
        list.view.layoutIfNeeded()
        XCTAssertEqual(
            list.view.contentOffset.y, list.view.bottomOffset, accuracy: 0.5,
            "the newest row stayed where it was and is now under the standing area")
    }

    func testAJumpAFlickOverlapsStillFollows() {
        // The flick's own moves reach the model after the tap on the way
        // back and before the list acts on it. They turned following off
        // again, so the list went to the bottom with the arrow still over
        // it, until a second tap with the list at rest.
        let chat = StubChat(rows: (0..<40).map { row("m\($0)", UInt64($0)) }, hasOlder: false)
        let model = ChatModel(source: chat)
        let moving = environment(photographed: false, reducesMotion: false)
        let list = FeedCoordinator(model: model, environment: moving, reported: ReportedElements())
        list.view.frame = CGRect(x: 0, y: 0, width: 390, height: 600)
        let items = model.ids.map { ListItem.row($0) }
        list.update(
            items: items, notices: [], environment: moving, revision: model.revision,
            toNewest: model.toNewest, insets: EdgeInsets())
        list.view.layoutIfNeeded()
        model.reading(atNewest: false)
        list.view.contentOffset.y = 0

        model.jumpToNewest()
        model.reading(atNewest: false)
        list.update(
            items: items, notices: [], environment: moving, revision: model.revision,
            toNewest: model.toNewest, insets: EdgeInsets())
        list.view.layoutIfNeeded()

        XCTAssertEqual(list.view.contentOffset.y, list.view.bottomOffset, accuracy: 0.5)
        XCTAssertTrue(model.following, "at the newest row, where the jump took them")
    }

    func testGoingToTheNewestRowFromItLeavesTheBottomKept() {
        // A send asks for the newest row while the list already shows it.
        // The animated scroll this once was had nowhere to go, so UIKit
        // never said it had finished, and the list stopped keeping its
        // bottom for the rest of the visit: the keyboard then covered the
        // newest row.
        let chat = StubChat(rows: (0..<40).map { row("m\($0)", UInt64($0)) }, hasOlder: false)
        let model = ChatModel(source: chat)
        let moving = environment(photographed: false, reducesMotion: false)
        let list = FeedCoordinator(model: model, environment: moving, reported: ReportedElements())
        list.view.frame = CGRect(x: 0, y: 0, width: 390, height: 600)
        let items = model.ids.map { ListItem.row($0) }
        list.update(
            items: items, notices: [], environment: moving, revision: model.revision,
            toNewest: model.toNewest, insets: EdgeInsets())
        list.view.layoutIfNeeded()

        model.jumpToNewest()
        list.update(
            items: items, notices: [], environment: moving, revision: model.revision,
            toNewest: model.toNewest, insets: EdgeInsets())
        list.update(
            items: items, notices: [], environment: moving, revision: model.revision,
            toNewest: model.toNewest, insets: EdgeInsets(top: 0, leading: 0, bottom: 300, trailing: 0))
        list.view.layoutIfNeeded()

        XCTAssertTrue(model.following)
        XCTAssertEqual(
            list.view.contentOffset.y, list.view.bottomOffset, accuracy: 0.5,
            "the newest row is under the keyboard")
    }

    func testInHistoryTheSpaceBelowKeepsTheReadersDistanceFromTheBottom() {
        // The keyboard coming up under a reader in history lifts the rows
        // they were reading, as it lifts the composer; going down, it
        // lowers them again.
        let chat = StubChat(rows: (0..<40).map { row("m\($0)", UInt64($0)) }, hasOlder: false)
        let model = ChatModel(source: chat)
        let list = FeedCoordinator(model: model, environment: environment(), reported: ReportedElements())
        list.view.frame = CGRect(x: 0, y: 0, width: 390, height: 600)
        let items = model.ids.map { ListItem.row($0) }
        list.update(
            items: items, notices: [], environment: environment(), revision: model.revision,
            toNewest: model.toNewest, insets: EdgeInsets())
        list.view.layoutIfNeeded()
        model.reading(atNewest: false)
        list.view.contentOffset.y = list.view.bottomOffset - 400
        list.view.layoutIfNeeded()
        let distance = list.view.bottomOffset - list.view.contentOffset.y

        for bottom: CGFloat in [300, 0] {
            list.update(
                items: items, notices: [], environment: environment(), revision: model.revision,
                toNewest: model.toNewest, insets: EdgeInsets(top: 0, leading: 0, bottom: bottom, trailing: 0))
            list.view.layoutIfNeeded()
            XCTAssertFalse(model.following)
            XCTAssertEqual(
                list.view.bottomOffset - list.view.contentOffset.y, distance, accuracy: 0.5,
                "with \(bottom) pt under the rows, the reader's rows moved within the screen")
        }
    }

    func testAMoveThatIsNotTheReadersFollowsOnlyByLandingOnTheBottom() {
        // UIKit putting a reader in history on the bottom, as it does when
        // the rows under them shrink, follows again. A move passing near it,
        // the status bar's animation to the top on its way out, does not:
        // following there would keep the bottom against the animation.
        let chat = StubChat(rows: (0..<40).map { row("m\($0)", UInt64($0)) }, hasOlder: false)
        let model = ChatModel(source: chat)
        let list = FeedCoordinator(model: model, environment: environment(), reported: ReportedElements())
        list.view.frame = CGRect(x: 0, y: 0, width: 390, height: 600)
        list.update(
            items: model.ids.map { .row($0) }, notices: [], environment: environment(),
            revision: model.revision, toNewest: model.toNewest, insets: EdgeInsets())
        list.view.layoutIfNeeded()
        model.reading(atNewest: false)
        list.view.contentOffset.y = list.view.bottomOffset - 400
        list.view.contentOffset.y = list.view.bottomOffset - 10
        XCTAssertFalse(model.following, "a move near the bottom followed")

        list.view.contentOffset.y = list.view.bottomOffset
        XCTAssertTrue(model.following, "the list is on its bottom and does not follow")
    }

    func testATappedTurnLineStaysWhereItIsThroughOpeningEachPageAndClosing() throws {
        try assertHeldThroughOpeningEachPageAndClosing("turn-line:1") { turnLine("turn-line:1", open: $0, loading: $1) }
    }

    func testTappedEarlierWorkStaysWhereItIsThroughOpeningEachPageAndClosing() throws {
        try assertHeldThroughOpeningEachPageAndClosing("earlier-work:1") { earlierWork("earlier-work:1", open: $0, loading: $1) }
    }

    /// The reader taps a turn's folded row (a finished turn's line, or a
    /// running turn's earlier work) near the bottom of a chat they follow.
    /// Its work goes in below the row, page by page, then comes out again;
    /// the row never moves on screen, nor do the rows above it, and what
    /// came after it is pushed down.
    private func assertHeldThroughOpeningEachPageAndClosing(
        _ line: String, fold: (_ open: Bool, _ loading: Bool) -> Row
    ) throws {
        let chat = StubChat(
            rows: (0..<30).map { row("m\($0)", UInt64($0)) } + [fold(false, false), row("ans", 40)]
                + (41..<44).map { row("m\($0)", UInt64($0)) },
            hasOlder: false)
        let model = ChatModel(source: chat)
        let list = FeedCoordinator(model: model, environment: environment(), reported: ReportedElements())
        list.view.frame = CGRect(x: 0, y: 0, width: 390, height: 600)
        func update() {
            list.update(
                items: model.ids.map { .row($0) }, notices: [], environment: environment(),
                revision: model.revision, toNewest: model.toNewest, insets: EdgeInsets())
            list.view.layoutIfNeeded()
        }
        func top(_ id: String) -> CGFloat? {
            guard let index = model.ids.firstIndex(of: id),
                let frame = list.view.layoutAttributesForItem(at: IndexPath(item: index, section: 0))?.frame
            else { return nil }
            return frame.minY - list.view.contentOffset.y
        }
        update()
        XCTAssertTrue(model.following)
        let lineTop = try XCTUnwrap(top(line))
        XCTAssertLessThan(lineTop, 600, "the row is on screen")
        let aboveTop = try XCTUnwrap(top("m29"))
        let answerTop = try XCTUnwrap(top("ans"))
        let turn = try XCTUnwrap(model.cell(for: line).row?.foldedTurn, "the row folds a turn")

        model.toggleTurn(turn, at: line)
        let first = (0..<10).map { row("w\($0)", UInt64(31 + $0)) }
        model.apply(chat.splice([fold(true, true)] + first, inserted: first.map(\.id), after: line))
        update()
        XCTAssertEqual(top(line) ?? .nan, lineTop, accuracy: 0.5, "opening moved the row")
        XCTAssertEqual(top("m29") ?? .nan, aboveTop, accuracy: 0.5, "opening moved the row above")
        XCTAssertGreaterThan(top("ans") ?? .nan, answerTop, "what came after is pushed down")

        let second = (10..<20).map { row("w\($0)", UInt64(31 + $0)) }
        model.apply(chat.splice([fold(true, false)] + second, inserted: second.map(\.id), after: "w9"))
        update()
        XCTAssertEqual(model.ids.firstIndex(of: "w19").map { $0 + 1 }, model.ids.firstIndex(of: "ans"))
        XCTAssertEqual(top(line) ?? .nan, lineTop, accuracy: 0.5, "a later page moved the row")
        XCTAssertEqual(top("m29") ?? .nan, aboveTop, accuracy: 0.5, "a later page moved the row above")

        model.toggleTurn(turn, at: line)
        model.apply(chat.splice([fold(false, false)], removed: (first + second).map(\.id), after: line))
        update()
        XCTAssertEqual(top(line) ?? .nan, lineTop, accuracy: 0.5, "closing moved the row")
        XCTAssertEqual(top("m29") ?? .nan, aboveTop, accuracy: 0.5, "closing moved the row above")
    }

    /// A row's headline is one VoiceOver element, and what the row shows
    /// under it is read as elements of its own, in order. A row read as one
    /// element whole says its headline and never its plan, its output or
    /// its answers.
    func testVoiceOverReadsWhatARowShowsUnderItsHeadline() throws {
        let plan = kind("plan", .ask(.plan(
            title: "Move the journal", body: Markdown(words: "Copy it to the new store."),
            verdict: .open, mode: "", modeName: "", note: nil, writing: false)))
        XCTAssertEqual(try read(plan), [
            "Plan proposed, Move the journal", "Move the journal\nCopy it to the new store.",
        ])

        let command = kind("cmd", .command(
            command: "just fast", description: "", state: .succeeded, exitCode: 0, outputTrimmed: false,
            outputTail: ["48 passed", "0 failed"], outputLines: 2, durationMs: nil))
        XCTAssertEqual(try read(command), ["Ran, just fast"], "a folded row says more than it shows")
        XCTAssertEqual(try read(command, opened: true), ["Ran, just fast", "48 passed\n0 failed"])

        let question = QuestionView(
            header: "Palette", question: "Which palette?", multiSelect: false, options: [], allowOther: true,
            secret: false)
        let replied = kind("q", .ask(.questions(
            questions: [question], answers: [], skipped: 0, reply: "Show me both first.", resolution: .replied)))
        XCTAssertEqual(try read(replied), ["Replied instead", "Replied: Show me both first."])
    }

    /// A prompt is read with what stands under it: how far it has got while
    /// it is on its way, and why its turn ended where nothing came after it.
    func testVoiceOverReadsWhatStandsUnderAPrompt() throws {
        var prompt = kind("p", .prompt(text: [.text(Markdown(words: "Deploy it."))], steered: true))
        XCTAssertEqual(try read(prompt), ["Deploy it., steered"])

        prompt.kind = .prompt(text: [.text(Markdown(words: "Deploy it."))], steered: false)
        prompt.closing = TurnClosing(words: "Claude exited", failed: true)
        XCTAssertEqual(try read(prompt), ["Deploy it.", "Claude exited"])

        let landing = FeedLanding(id: "chat.landing", text: [.text(Markdown(words: "Deploy it."))], state: "May not have arrived")
        let list = drawn([], landings: [landing])
        XCTAssertEqual(try read(list), ["Deploy it., May not have arrived"])
    }

    /// Steps in a run stand 30 points apart, under the 44 a thumb needs, so
    /// each answers in the gaps around it: a touch between two goes to the
    /// nearer one, and one on words that can be selected stays with them.
    func testATouchInTheGapBetweenStepsGoesToTheNearerOne() throws {
        let steps = ["a", "b"].map { id in
            kind(id, .command(
                command: id, description: "", state: .succeeded, exitCode: 0, outputTrimmed: false,
                outputTail: ["out"], outputLines: 1, durationMs: nil))
        }
        let list = drawn([row("said", 0)] + steps)
        let view = list.view
        let lines = try steps.indices.map { index in
            try XCTUnwrap((view.cellForItem(at: IndexPath(item: index + 1, section: 0)) as? IOSFeedCell)?.headlines.first)
        }
        let (first, second) = (
            lines[0].convert(lines[0].bounds, to: view), lines[1].convert(lines[1].bounds, to: view))
        XCTAssertLessThan(first.height, 44, "the step is drawn tall enough that nothing here is tried")
        for line in lines { XCTAssertGreaterThanOrEqual(line.target.height, 44) }

        let gap = (first.maxY + second.minY) / 2
        func hit(_ y: CGFloat) -> UIView? { view.hitTest(CGPoint(x: 200, y: y), with: nil) }
        XCTAssertIdentical(hit(first.midY), lines[0])
        XCTAssertIdentical(hit(gap - 2), lines[0])
        XCTAssertIdentical(hit(gap + 2), lines[1])
        XCTAssertIdentical(hit(second.maxY + 8), lines[1])

        let said = try XCTUnwrap(view.cellForItem(at: IndexPath(item: 0, section: 0)))
        let words = said.convert(said.bounds, to: view)
        XCTAssertFalse(hit(words.minY + 4) is IOSRowHeadline, "a touch on a message presses the step under it")
    }

    private func kind(_ id: String, _ kind: RowKind) -> Row {
        var made = step(id, 1)
        made.kind = kind
        return made
    }

    private func drawn(_ rows: [Row], opened: Bool = false, landings: [FeedLanding] = []) -> FeedCoordinator {
        let model = ChatModel(source: StubChat(rows: rows, hasOlder: false))
        if opened { for row in rows { model.toggle(row.id) } }
        let list = FeedCoordinator(model: model, environment: environment(), reported: ReportedElements())
        list.view.frame = CGRect(x: 0, y: 0, width: 390, height: 600)
        list.update(
            items: model.ids.map { .row($0) } + landings.map { .landing($0.id) }, notices: [],
            landings: landings, environment: environment(),
            revision: model.revision, toNewest: model.toNewest, insets: EdgeInsets())
        list.view.layoutIfNeeded()
        return list
    }

    /// What VoiceOver stops at in the one row drawn, in order, as it walks:
    /// into containers, and never into an element.
    private func read(_ row: Row, opened: Bool = false) throws -> [String] {
        try read(drawn([row], opened: opened))
    }

    private func read(_ list: FeedCoordinator) throws -> [String] {
        func walk(_ node: NSObject) -> [String] {
            if let view = node as? UIView, view.isHidden || view.accessibilityElementsHidden { return [] }
            // The system makes elements of words once something reads the
            // screen, which nothing does here.
            if let text = node as? UITextView { return [text.text] }
            if let words = node as? UILabel { return [words.text ?? ""] }
            if node.isAccessibilityElement { return [node.accessibilityLabel ?? ""] }
            let children = node.accessibilityElements as? [NSObject] ?? (node as? UIView)?.subviews ?? []
            return children.flatMap(walk)
        }
        return walk(try XCTUnwrap(list.view.cellForItem(at: IndexPath(item: 0, section: 0))))
    }

    func testNewClosingWordsUnderAnAnswerMeasureItAgain() {
        // A chat read again whole can give a finished turn other closing
        // words, which its answer carries and draws under it. The answer's
        // height moves with the words, in the open list and in the next
        // list made for the chat, which starts from the heights kept with
        // the chat.
        let line = Row(
            id: "turn-line:1",
            order: 1,
            atMs: 0,
            kind: .turnLine(TurnLine(
                turn: 1,
                durationMs: 91_000,
                outcome: .exited,
                work: true,
                open: false,
                loading: false,
                unreachable: false,
                failed: false)),
            run: nil,
            placement: .own,
            decision: nil,
            attention: false,
            opens: nil,
            group: nil,
            closing: nil)
        func answer(_ words: String) -> Row {
            var answer = row("a1", 2)
            answer.closing = TurnClosing(words: words, failed: false)
            return answer
        }
        let long = Array(repeating: "Claude exited: exit code 1 after the process was killed", count: 4)
            .joined(separator: ", ")
        let chat = StubChat(rows: [row("p0", 0), line, answer("Claude exited")], hasOlder: false)
        let model = ChatModel(source: chat)
        func answerHeight(_ list: FeedCoordinator, in model: ChatModel) -> CGFloat {
            list.view.frame = CGRect(x: 0, y: 0, width: 390, height: 600)
            list.update(
                items: model.ids.map { .row($0) }, notices: [], environment: environment(),
                revision: model.revision, toNewest: model.toNewest, insets: EdgeInsets())
            list.view.layoutIfNeeded()
            return list.view.layoutAttributesForItem(at: IndexPath(item: 2, section: 0))!.frame.height
        }
        func list(_ model: ChatModel) -> FeedCoordinator {
            FeedCoordinator(model: model, environment: environment(), reported: ReportedElements())
        }
        let fresh = ChatModel(source: StubChat(rows: [row("p0", 0), line, answer(long)], hasOlder: false))
        let measured = answerHeight(list(fresh), in: fresh)
        let open = list(model)
        XCTAssertLessThan(answerHeight(open, in: model), measured)

        model.apply(chat.splice([answer(long)], after: nil))
        XCTAssertEqual(
            answerHeight(list(model), in: model), measured, "the next list took the height kept for other words")
        XCTAssertEqual(answerHeight(open, in: model), measured, "the open list kept the height for other words")
    }

    func testHeightsKeptWithTheChatAreOnlyOfRowsItHolds() {
        // The heights outlive every list that draws the chat, and a long
        // chat drops its oldest rows as it goes.
        let kept = MeasuredRows()
        let environment = environment()
        let join = RailJoin.none
        for id in ["m0", "m1", "m2"] {
            kept.keep(40, of: id, width: 390, environment: environment, revision: 1, join: join)
        }
        kept.keep(only: [.notice("n"), .row("m1"), .row("m2"), .row("m3"), .landing("l")])
        func height(_ id: String) -> CGFloat? {
            kept.height(of: id, width: 390, environment: environment, revision: 1, join: join)
        }
        XCTAssertNil(height("m0"), "a row the chat dropped kept its height")
        XCTAssertEqual(height("m1"), 40)
        XCTAssertEqual(height("m2"), 40)
    }

    func testALongReplyIsPlacedAsTallAsItsCellDrawsIt() {
        // The turn's caption is drawn over the last lines of a long reply on
        // the phone: the reply's row is placed at the height it was measured
        // at, so a cell that draws taller runs under the row below it.
        let numbers = (1...400).map(String.init).joined(separator: "\n")
        let markdown = "Here is the list:\n\n- one thing\n- another thing, longer, that wraps onto a second line on a phone\n\nOr something else."
        for (name, text) in [("numbers", numbers), ("markdown", markdown)] {
            // Drawn as photographed, as the measurer measures: the row's
            // final shape, which the live cell reaches once it has parsed.
            do {
                let photographed = true
                let rows = [prose("r", 0, text), step("s", 1)]
                let chat = StubChat(rows: rows, hasOlder: false)
                let model = ChatModel(source: chat)
                let list = FeedCoordinator(
                    model: model, environment: environment(photographed: photographed),
                    reported: ReportedElements())
                let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 402, height: 874))
                window.addSubview(list.view)
                window.isHidden = false
                list.view.frame = window.bounds
                list.update(
                    items: model.ids.map { .row($0) }, notices: [],
                    environment: environment(photographed: photographed), revision: model.revision,
                    toNewest: model.toNewest, insets: EdgeInsets())
                list.view.scrollToItem(at: IndexPath(item: 0, section: 0), at: .top, animated: false)
                list.view.layoutIfNeeded()
                let placed = list.view.layoutAttributesForItem(at: IndexPath(item: 0, section: 0))!.frame
                guard let cell = list.view.cellForItem(at: IndexPath(item: 0, section: 0)) else {
                    XCTFail("\(name): the reply's cell was not drawn"); continue
                }
                let drawn = cell.contentView.systemLayoutSizeFitting(
                    CGSize(width: placed.width, height: UIView.layoutFittingCompressedSize.height),
                    withHorizontalFittingPriority: .required, verticalFittingPriority: .fittingSizeLevel
                ).height
                XCTAssertEqual(
                    placed.height, drawn, accuracy: 1,
                    "\(name), photographed \(photographed): the reply is placed \(placed.height) tall but its cell draws \(drawn)")
                window.isHidden = true
            }
        }
    }
}

private func environment(
    typeSize: DynamicTypeSize = .large, photographed: Bool = true, reducesMotion: Bool = true
) -> CellEnvironment {
    CellEnvironment(
        design: .app, photographed: photographed, reducesMotion: reducesMotion, reducesTransparency: true,
        reportsElements: false, reportedPrefix: nil,
        reportsGeometry: false, dynamicTypeSize: typeSize, codeHighlighting: .plain, chatHost: "")
}

private func row(_ id: String, _ order: UInt64) -> Row {
    Row(
        id: id,
        order: order,
        atMs: 0,
        kind: .prose(text: [.text(Markdown(words: id))], streaming: false, workingNote: false),
        run: nil,
        placement: .own,
        decision: nil,
        attention: false,
        opens: nil,
        group: nil,
        closing: nil)
}

private func prose(_ id: String, _ order: UInt64, _ text: String) -> Row {
    Row(
        id: id,
        order: order,
        atMs: 0,
        kind: .prose(text: [.text(Markdown(words: text))], streaming: false, workingNote: false),
        run: nil,
        placement: .own,
        decision: nil,
        attention: false,
        opens: nil,
        group: nil,
        closing: nil)
}

/// A finished turn's line.
private func turnLine(_ id: String, open: Bool = false, loading: Bool = false) -> Row {
    Row(
        id: id,
        order: 30,
        atMs: 0,
        kind: .turnLine(TurnLine(
            turn: 1,
            durationMs: 91_000,
            outcome: .completed,
            work: true,
            open: open,
            loading: loading,
            unreachable: false,
            failed: false)),
        run: nil,
        placement: .own,
        decision: nil,
        attention: false,
        opens: nil,
        group: nil,
        closing: nil)
}

/// A running turn's earlier work, folded to its row.
private func earlierWork(_ id: String, open: Bool = false, loading: Bool = false) -> Row {
    Row(
        id: id,
        order: 30,
        atMs: 0,
        kind: .earlierWork(turn: 1, open: open, loading: loading, unreachable: false, failed: false),
        run: nil,
        placement: .own,
        decision: nil,
        attention: false,
        opens: nil,
        group: nil,
        closing: nil)
}

/// A step on the rail: a finished background command.
private func step(_ id: String, _ order: UInt64) -> Row {
    Row(
        id: id,
        order: order,
        atMs: 0,
        kind: .background(command: id, description: "", running: false, durationMs: nil),
        run: nil,
        placement: .own,
        decision: nil,
        attention: false,
        opens: nil,
        group: nil,
        closing: nil)
}

/// A chat that holds its rows and answers nothing else.
private final class StubChat: ChatSource, @unchecked Sendable {
    private(set) var ordered: [Row]
    let hasOlder: Bool

    init(rows: [Row], hasOlder: Bool) {
        ordered = rows
        self.hasOlder = hasOlder
    }

    /// A row arriving after the newest, as the delta that hands it over.
    func land(_ row: Row) -> ChatDelta {
        let after = ordered.last?.id
        ordered.append(row)
        return ChatDelta(
            chat: 0,
            keys: .splices([Splice(after: after, removed: [], inserted: [row.id])]),
            rows: [row],
            frame: nil,
            ask: nil,
            overview: nil,
            settings: nil,
            agents: nil,
            review: nil,
            keptDraft: nil)
    }

    /// The feed's rows changing in the middle: `rows` handed over again,
    /// and `removed` going and `inserted` landing after `after`.
    func splice(_ rows: [Row], inserted: [String] = [], removed: [String] = [], after: String?) -> ChatDelta {
        ordered.removeAll { removed.contains($0.id) }
        for row in rows {
            if let at = ordered.firstIndex(where: { $0.id == row.id }) { ordered[at] = row }
        }
        let at = after.flatMap { id in ordered.firstIndex { $0.id == id } }.map { $0 + 1 } ?? 0
        ordered.insert(contentsOf: rows.filter { inserted.contains($0.id) }, at: at)
        return ChatDelta(
            chat: 0,
            keys: .splices([Splice(after: after, removed: removed, inserted: inserted)]),
            rows: rows,
            frame: nil,
            ask: nil,
            overview: nil,
            settings: nil,
            agents: nil,
            review: nil,
            keptDraft: nil)
    }

    func opening() -> ChatDelta {
        ChatDelta(
            chat: 0,
            keys: .reload(ordered.map(\.id)),
            rows: [],
            frame: frame(),
            ask: AskMoved(card: nil),
            overview: nil,
            settings: nil,
            agents: nil,
            review: nil,
            keptDraft: nil)
    }

    func follow(_ following: Bool) {}
    func rows(for keys: [String]) -> [Row] {
        let wanted = Set(keys)
        return ordered.filter { wanted.contains($0.id) }
    }
    private func frame() -> ChatFrame {
        ChatFrame(
            agent: AgentKey(host: [1], agent: [2]),
            name: "a",
            provider: ProviderLabel(provider: "claude", name: "Claude"),
            capabilities: Capabilities(
                stopsJob: true, resumable: true, sendsNow: true, images: true,
                passesUnknownCommands: true),
            phase: .idle,
            exit: nil,
            composer: ComposerView(mode: .send, activity: nil),
            controls: ControlsSummary(model: nil, effort: nil, permission: nil, mode: nil),
            changes: nil,
            git: nil,
            signIn: nil,
            connection: .live,
            caughtUp: true,
            hasOlder: hasOlder,
            arrivalsHeld: false,
            queue: [],
            underway: [],
            refused: [],
            askInput: nil,
            ended: nil,
            reviewChip: nil)
    }
    func send(_ draft: Draft) async -> Result<SendOutcome, RuntimeFailure> { .failure(RuntimeFailure("stub")) }
    func answer(_ ask: String, choice: Int, note: String?) async -> ActOutcome? { nil }
    func answer(_ ask: String, responses: [QuestionResponse]) async -> ActOutcome? { nil }
    func replyInstead(_ ask: String, text: String, soFar: [QuestionResponse]) async -> ActOutcome? { nil }
    func toggleRun(_ member: String) {}
    func toggleGroup(_ member: String) {}
    func toggleTurn(_ turn: UInt64) {}
    func answerForm(_ ask: String, values: [FormValue]) async -> ActOutcome? { nil }
    func withdraw(_ input: [UInt8]) async -> ActOutcome? { nil }
    func draft(of input: [UInt8]) -> Draft? { nil }
    func sendNow(_ input: [UInt8]) async -> ActOutcome? { nil }
    func resend(_ input: [UInt8]) async -> SendOutcome? { nil }
    func discard(_ input: [UInt8]) {}
    func interrupt() async -> ActOutcome? { nil }
    func stopJob(_ key: String) async -> ActOutcome? { nil }
    func change(_ setting: SettingChange) async -> ActOutcome? { nil }
    func resume(with draft: Draft) async -> ActOutcome? { nil }
    func pageOlder() async -> PageOutcome? { nil }
    func attachmentRefusal(name: String, mime: String, size: Int) -> String? { nil }
    func putBlob(_ data: Data, name: String, mime: String) async -> Result<BlobRef, RuntimeFailure> {
        .failure(RuntimeFailure("stub"))
    }
    func blob(_ hash: [UInt8]) -> Data? { nil }
    func readFile(_ link: FileLink) async -> Result<FilePage, RuntimeFailure> { .failure(RuntimeFailure("no")) }
    func openOverview() async -> Result<Overview, RuntimeFailure> { .failure(RuntimeFailure("no")) }
}
