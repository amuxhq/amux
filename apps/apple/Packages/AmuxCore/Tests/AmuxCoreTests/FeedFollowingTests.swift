@testable import AmuxFeed
import CoreGraphics
import XCTest

/// The rules every Apple chat list decides following by.
final class FeedFollowingTests: XCTestCase {
    func testAMoveTheListMadeItselfSaysNothingWhereverItLands() {
        for above: CGFloat in [0, 10, 300] {
            for reader in [false, true] {
                XCTAssertNil(FeedFollowing.moved(aboveBottom: above, readerMoving: reader, listMoving: true))
            }
        }
    }

    func testTheReaderBringingTheBottomWithinTheSlackFollowsAtOnce() {
        XCTAssertEqual(FeedFollowing.moved(aboveBottom: 0, readerMoving: true, listMoving: false), true)
        XCTAssertEqual(
            FeedFollowing.moved(aboveBottom: FeedFollowing.slack, readerMoving: true, listMoving: false), true)
        XCTAssertEqual(
            FeedFollowing.moved(aboveBottom: FeedFollowing.slack + 1, readerMoving: true, listMoving: false), false,
            "the reader's own move beyond the slack leaves the bottom")
    }

    func testAnyOtherMoveFollowsOnlyByLandingOnTheBottom() {
        XCTAssertEqual(FeedFollowing.moved(aboveBottom: 0, readerMoving: false, listMoving: false), true)
        XCTAssertEqual(FeedFollowing.moved(aboveBottom: 0.4, readerMoving: false, listMoving: false), true)
        XCTAssertNil(
            FeedFollowing.moved(aboveBottom: 10, readerMoving: false, listMoving: false),
            "within the slack is not landing, and only the reader leaves")
        XCTAssertNil(FeedFollowing.moved(aboveBottom: 500, readerMoving: false, listMoving: false))
    }

    func testTheBottomIsKeptOnlyForAFollowerNotMovingTheList() {
        XCTAssertTrue(FeedFollowing.keepsBottom(following: true, readerMoving: false))
        XCTAssertFalse(FeedFollowing.keepsBottom(following: true, readerMoving: true))
        XCTAssertFalse(FeedFollowing.keepsBottom(following: false, readerMoving: false))
    }

    func testAJumpIsAskedEachTimeTheCounterMovesAndNotOnTheFirstLook() {
        var following = FeedFollowing()
        XCTAssertFalse(following.jumpRequested(3), "the first look only learns the count")
        XCTAssertFalse(following.jumpRequested(3))
        XCTAssertTrue(following.jumpRequested(4))
        XCTAssertFalse(following.jumpRequested(4))
    }

    func testAReaderInHistoryKeepsTheirDistanceFromTheBottomWhenTheSpaceUnderTheRowsChanges() {
        XCTAssertEqual(
            FeedFollowing.offset(afterInsetGrew: 40, at: 100, top: -8, bottom: 900, following: false, touched: false),
            140)
        XCTAssertEqual(
            FeedFollowing.offset(afterInsetGrew: 40, at: 880, top: -8, bottom: 900, following: false, touched: false),
            900, "never past the bottom")
        XCTAssertEqual(
            FeedFollowing.offset(afterInsetGrew: -40, at: 10, top: -8, bottom: 900, following: false, touched: false),
            -8, "never past the top")
        XCTAssertNil(
            FeedFollowing.offset(afterInsetGrew: 40, at: 100, top: -8, bottom: 900, following: true, touched: false),
            "a follower is kept at the bottom by the layout pass")
        XCTAssertNil(
            FeedFollowing.offset(afterInsetGrew: 40, at: 100, top: -8, bottom: 900, following: false, touched: true),
            "rows under a finger stay with it")
    }

    func testOlderRowsAreAskedForByAReaderInHistoryOrAChatThatFits() {
        XCTAssertTrue(FeedFollowing.asksOlder(nearOldest: true, following: false, fits: false))
        XCTAssertTrue(FeedFollowing.asksOlder(nearOldest: true, following: true, fits: true))
        XCTAssertFalse(
            FeedFollowing.asksOlder(nearOldest: true, following: true, fits: false),
            "a follower passes the oldest rows only on the way to the bottom")
        XCTAssertFalse(FeedFollowing.asksOlder(nearOldest: false, following: false, fits: true))
    }
}

/// The stacking and place-holding arithmetic every Apple chat list places
/// its rows by.
final class FeedStackTests: XCTestCase {
    private func stack(_ items: [String]) -> FeedStack<String> {
        var stack = FeedStack<String>(estimate: 50, margin: 100)
        stack.set(items, width: 300)
        return stack
    }

    func testItemsStandAtTheEstimateUntilMeasuredAndStackInOrder() {
        var stack = stack(["a", "b", "c"])
        XCTAssertEqual(stack.height, 150)
        XCTAssertEqual(stack.frame(of: "b"), CGRect(x: 0, y: 50, width: 300, height: 50))
        let rect = CGRect(x: 0, y: 0, width: 300, height: 10)
        let height: (String) -> CGFloat? = { $0 == "a" ? 20 : 80 }
        XCTAssertTrue(stack.measure(around: rect, upward: false, by: height))
        stack.stackIfStale(width: 300)
        XCTAssertEqual(stack.frames.map(\.height), [20, 50, 50], "one item a call, the nearest")
        while stack.measure(around: rect, upward: false, by: height) { stack.stackIfStale(width: 300) }
        XCTAssertEqual(stack.frames.map(\.height), [20, 80, 80], "every item that comes within the margin")
        XCTAssertEqual(stack.height, 180)
        XCTAssertFalse(
            stack.measure(around: rect, upward: false) { _ in 1 },
            "a measured item is not measured again")
    }

    /// Measured nearest first, restacked after each, the items measured
    /// are the ones that fill the rect and its margin once measured, not
    /// all those that stood near at the estimate.
    func testItemsAreMeasuredNearestFirstUntilTheyFillTheRect() {
        var stack = stack((0..<10).map(String.init))
        while true {
            let bottom = CGRect(x: 0, y: stack.height - 200, width: 300, height: 200)
            guard stack.measure(around: bottom, upward: true, by: { _ in 200 }) else { break }
            stack.stackIfStale(width: 300)
        }
        let measured = (0..<10).map(String.init).filter(stack.measured)
        XCTAssertEqual(measured, ["8", "9"], "at the estimate, six stood within 300 points of the bottom")
    }

    /// A resize deep in history leaves a screen of rows to measure one at
    /// a time; each measurement moves only the rows below it, where
    /// building every held row's frame again after each made a screen of
    /// rows cost as many passes over the whole chat.
    func testMeasuringMovesTheRowsBelowWithoutStackingAgain() {
        let items = (0..<1000).map(String.init)
        var stack = stack(items)
        stack.forgetAll()
        stack.stackIfStale(width: 300)
        let before = stack.stackings
        let rect = CGRect(x: 0, y: 20_000, width: 300, height: 600)
        let height: (String) -> CGFloat? = { CGFloat(20 + Int($0)! % 7 * 13) }
        var measurements = 0
        while stack.measure(around: rect, upward: false, by: height) {
            measurements += 1
            stack.stackIfStale(width: 300)
        }
        XCTAssertGreaterThan(measurements, 10)
        XCTAssertEqual(stack.stackings, before, "no measurement stacked the rows again")

        var fresh = FeedStack<String>(estimate: 50, margin: 100)
        fresh.set(items, width: 300)
        for item in items where stack.measured(item) {
            _ = fresh.measure(around: fresh.frame(of: item)!, upward: false) { $0 == item ? height(item) : nil }
        }
        fresh.stack(width: 300)
        XCTAssertEqual(stack.frames, fresh.frames, "the rows stand where stacking them whole puts them")
        XCTAssertEqual(stack.height, fresh.height)
    }

    func testOnlyItemsNearTheRectAreMeasured() {
        var stack = stack((0..<10).map(String.init))
        let rect = CGRect(x: 0, y: 400, width: 300, height: 50)
        while stack.measure(around: rect, upward: false, by: { _ in 50 }) { stack.stackIfStale(width: 300) }
        let measured = (0..<10).map(String.init).filter(stack.measured)
        XCTAssertEqual(measured, ["6", "7", "8", "9"], "from 300 to 550, the rect and its margin")
    }

    func testForgettingAHeightStandsTheItemAtTheEstimateAgain() {
        var stack = stack(["a", "b"])
        let rect = CGRect(x: 0, y: 0, width: 300, height: 100)
        while stack.measure(around: rect, upward: false, by: { _ in 10 }) { stack.stackIfStale(width: 300) }
        stack.forget("a")
        stack.stackIfStale(width: 300)
        XCTAssertEqual(stack.frames.map(\.height), [50, 10])
        stack.forgetAll()
        stack.stackIfStale(width: 300)
        XCTAssertEqual(stack.height, 100)
    }

    func testANewWidthStacksAgain() {
        var stack = stack(["a"])
        stack.stackIfStale(width: 500)
        XCTAssertEqual(stack.frame(of: "a")?.width, 500)
    }

    func testTheItemsMeetingARectAreFoundBySearching() {
        let stack = stack((0..<100).map(String.init))
        XCTAssertEqual(stack.firstIndex(endingAtOrBelow: 1_025), 20)
        XCTAssertEqual(stack.indices(meeting: CGRect(x: 0, y: 1_025, width: 300, height: 100)), [20, 21, 22])
        XCTAssertEqual(stack.firstIndex(endingAtOrBelow: 99_999), 100)
    }

    func testThePlaceHeldIsTheFirstItemInViewThatHolds() {
        let stack = stack(["notice", "a", "b", "c"])
        let held = stack.hold(offset: 40, top: 48, bottom: 140) { $0 != "notice" }
        XCTAssertEqual(held?.item, "a", "the notice crossing the top is passed over")
        XCTAssertEqual(held?.below, 10)
        XCTAssertNil(stack.hold(offset: 0, top: 1_000, bottom: 1_100) { _ in true })
    }

    /// A page landing above the reader, and rows above them taking their
    /// measured heights, leave the row they read where it was on screen.
    func testAHeldPlaceIsRestoredThroughAPageAndCorrectionsAbove() {
        var stack = stack(["c", "d", "e"])
        let held = stack.hold(offset: 60, top: 60, bottom: 160) { _ in true }
        XCTAssertEqual(held?.item, "d")
        XCTAssertEqual(held?.below, -10, "it starts above the top of the view")
        stack.set(["a", "b", "c", "d", "e"], width: 300)
        let offset = stack.restoring(held!, at: 60)
        XCTAssertEqual(offset, 160, "two estimated rows landed above")
        _ = stack.measure(around: CGRect(x: 0, y: 0, width: 300, height: 1), upward: false) { _ in 20 }
        stack.stackIfStale(width: 300)
        XCTAssertEqual(stack.restoring(held!, at: 160), stack.frame(of: "d")!.minY - held!.below)
        XCTAssertNil(stack.restoring(held!, at: stack.frame(of: "d")!.minY - held!.below), "already there")
        stack.set(["a"], width: 300)
        XCTAssertNil(stack.restoring(held!, at: 0), "a row gone holds nothing")
    }
}
