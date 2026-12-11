import AmuxFixtures
import AmuxValues
import Foundation
import XCTest

@testable import AmuxCore
@testable import AmuxWords

final class UsageWordsTests: XCTestCase {
    private let now = Date(timeIntervalSince1970: 1_790_000_000)

    private func after(minutes: Double) -> Date { now.addingTimeInterval(minutes * 60) }

    private func limit(
        _ minutes: UInt32, scope: String = "", resets: Double? = nil, empties: Double? = nil
    ) -> LimitView {
        LimitView(
            minutes: minutes, scope: scope, leftPercent: 29, standing: .fine,
            resetsAtMs: resets.map { Int64(after(minutes: $0).timeIntervalSince1970 * 1_000) },
            pace: empties.map {
                PaceView(
                    evenLeftPercent: 37, emptiesAtMs: Int64(after(minutes: $0).timeIntervalSince1970 * 1_000))
            })
    }

    private func used(_ tokens: UInt64, micros: UInt64? = nil, unpriced: Bool = false) -> UsedView {
        UsedView(
            tokens: tokens, outputTokens: 0, cachedPercent: nil, costMicros: micros, unpriced: unpriced, workMs: 0)
    }

    func testAWindowIsNamedByItsLengthAndTheModelsItHolds() {
        XCTAssertEqual(UsageWords.window(limit(300)), "5-hour")
        XCTAssertEqual(UsageWords.window(limit(10_080)), "Weekly")
        XCTAssertEqual(UsageWords.window(limit(10_080, scope: "Opus")), "Opus weekly")
        XCTAssertEqual(UsageWords.window(limit(0, scope: "Opus")), "Opus")
        XCTAssertEqual(UsageWords.window(limit(43_200)), "30-day")
    }

    /// The clock, the day and the date are the reader's own, so each is
    /// checked against the system's way of writing it.
    func testAResetIsSaidByTheClockThenTheDayThenTheDate() {
        let soon = after(minutes: 60)
        XCTAssertEqual(
            UsageWords.resets(limit(300, resets: 60), now: now),
            "Resets \(soon.formatted(date: .omitted, time: .shortened))")
        let later = after(minutes: 2 * 1_440)
        XCTAssertEqual(
            UsageWords.moment(later, now: now), later.formatted(.dateTime.weekday(.abbreviated).hour().minute()))
        let far = after(minutes: 10 * 1_440)
        XCTAssertEqual(UsageWords.moment(far, now: now), far.formatted(.dateTime.day().month(.abbreviated)))
        XCTAssertNil(UsageWords.resets(limit(300), now: now))
    }

    func testPaceIsSaidOnlyWhenTheWindowEmptiesBeforeItResets() {
        let at = after(minutes: 60).formatted(date: .omitted, time: .shortened)
        XCTAssertEqual(
            UsageWords.pace(limit(300, resets: 110, empties: 60), now: now),
            "Empty around \(at) at this pace, 50 min before it resets")
        XCTAssertNil(UsageWords.pace(limit(300, resets: 110), now: now))
    }

    func testCountsAreShort() {
        XCTAssertEqual(
            [940, 12_300, 999_600, 4_000_000, 348_000_000, 2_000_000_000].map(UsageWords.tokens),
            ["940", "12K", "1M", "4M", "348M", "2B"])
    }

    func testTimeWorkedNamesOnlyTheUnitsItHas() {
        XCTAssertEqual(
            [0, 20_000, 720_000, 3_600_000, 112_320_000].map(UsageWords.working),
            ["0 m", "<1 m", "12 m", "1 h", "31 h 12 m"])
    }

    func testAModelWithNoPriceIsNeverWorthNothing() {
        XCTAssertEqual(UsageWords.cost(used(1, micros: 411_700_000)), "$412")
        XCTAssertEqual(UsageWords.cost(used(1, micros: 900)), "<$0.01")
        XCTAssertEqual(UsageWords.cost(used(1, unpriced: true)), "Not priced")
        XCTAssertEqual(UsageWords.cost(used(0)), "—")
        XCTAssertEqual(UsageWords.costNote(used(1, micros: 1, unpriced: true)), "Some isn’t priced")
        XCTAssertNil(UsageWords.costNote(used(1, unpriced: true)))
    }

    func testNothingUsedIsSaidOnlyWhenADeviceAnswered() {
        func activity(missing: [String]) -> ActivityView {
            let none = ActivitySummary(used: used(0), bars: [], providers: [], models: [], repositories: [], agents: [])
            return ActivityView(range: .week, all: none, accounts: [], devices: 2, missing: missing)
        }
        XCTAssertEqual(UsageWords.nothingUsed(activity(missing: ["desk"])), "Nothing used in the last 7 days")
        XCTAssertEqual(
            UsageWords.nothingUsed(activity(missing: ["desk", "studio"])), "None of your devices answered")
    }

    func testTheAxisEndsOnARoundStepAtOrAboveTheTallestBar() {
        func part(_ provider: String, _ millions: UInt64) -> ProviderPart {
            ProviderPart(provider: provider, providerName: provider, colour: 0, used: used(millions * 1_000_000))
        }
        let midnight = Int64(Calendar.current.startOfDay(for: now).timeIntervalSince1970 * 1_000)
        let chart = UsageChart(
            ActivitySummary(
                used: used(150_000_000),
                bars: [
                    ActivityBar(startsAtMs: midnight - 86_400_000, parts: [part("claude", 60), part("codex", 27)]),
                    ActivityBar(startsAtMs: midnight, parts: [part("claude", 63), part("codex", 0)]),
                ],
                providers: [part("claude", 123), part("codex", 27)], models: [], repositories: [], agents: []),
            range: .week)
        XCTAssertEqual(chart.ticks.map(\.label), ["0", "25M", "50M", "75M", "100M"])
        XCTAssertEqual(chart.bars[0].parts.map(\.share), [0.6, 0.27])
        XCTAssertEqual(chart.bars[1].parts.count, 1, "a provider with nothing in a bar has no part in it")
        XCTAssertEqual(UsageWords.bar(chart.bars[0]), "\(chart.bars[0].title): 87M tokens. claude 60M, codex 27M")
    }
}

/// Answers the page as a profile would, saying what was asked of it.
private final class Devices: UsageSource, @unchecked Sendable {
    private let lock = NSLock()
    private let fixtures = UsageFixtures(now: Date(timeIntervalSince1970: 1_790_000_000))
    private var view: UsageView
    private var ranges: [ActivityRange] = []
    private var refreshes = 0
    private var credits: [String] = []
    let redeeming = AsyncStream<Void>.makeStream()

    init() { view = fixtures.nearlyOut }

    var asked: [ActivityRange] { lock.withLock { ranges } }
    var refreshed: Int { lock.withLock { refreshes } }
    var redeemed: [String] { lock.withLock { credits } }
    var codex: UsageAccount { fixtures.nearlyOut.accounts[1] }

    func totalsMoved() { lock.withLock { view.activityMark += 1 } }

    func usage() -> UsageView? { lock.withLock { view } }

    func activity(_ range: ActivityRange, zone: String) async -> Result<ActivityView, RuntimeFailure> {
        lock.withLock { ranges.append(range) }
        return .success(fixtures.page(fixtures.nearlyOut, range: range).activity!)
    }

    func refreshLimits() async -> Result<Nothing, RuntimeFailure> {
        lock.withLock { refreshes += 1 }
        return .success(Nothing())
    }

    func redeemReset(account: [UInt8], credit: String) async -> Result<ResetRedeemed, RuntimeFailure> {
        lock.withLock { credits.append(credit) }
        for await _ in redeeming.stream { break }
        return .success(.reset)
    }
}

@MainActor
final class UsageStoreTests: XCTestCase {
    private let devices = Devices()
    private lazy var store: UsageStore = {
        let store = UsageStore(zone: { "UTC" })
        store.attach(devices)
        return store
    }()

    private func settled() async {
        while store.asking { await Task.yield() }
    }

    func testTheLimitsAskNothingOfAnyoneUntilAPageIsOpen() async {
        store.read()
        XCTAssertNotNil(store.usage)
        XCTAssertFalse(store.asking)

        store.opened()
        await settled()
        XCTAssertEqual(devices.asked, [.week])
        XCTAssertEqual(store.activity?.range, .week)
        while devices.refreshed == 0 { await Task.yield() }
        XCTAssertEqual(devices.refreshed, 1)
    }

    func testAnOpenPageAsksAgainWhenADeviceSaysItsTotalsMoved() async {
        store.opened()
        await settled()
        store.read()
        XCTAssertFalse(store.asking, "nothing moved")

        devices.totalsMoved()
        store.read()
        await settled()
        XCTAssertEqual(devices.asked.count, 2)

        store.closed()
        devices.totalsMoved()
        store.read()
        XCTAssertFalse(store.asking, "no page shows it")
    }

    func testARangeAnsweredBeforeShowsWhileItIsAskedAgain() async {
        store.opened()
        await settled()
        store.range = .today
        XCTAssertNil(store.activity)
        await settled()
        store.range = .week
        XCTAssertEqual(store.activity?.range, .week)
        XCTAssertTrue(store.asking)
        await settled()
        XCTAssertEqual(devices.asked, [.week, .today, .week])
    }

    func testOneResetIsRedeemedAtATime() async {
        let codex = devices.codex
        let first = Task { await store.redeem(codex.resets[0], of: codex) }
        while devices.redeemed.isEmpty { await Task.yield() }
        XCTAssertTrue(store.redeeming)
        if case .success = await store.redeem(codex.resets[0], of: codex) {
            XCTFail("a second redeems while the first is under way")
        }
        devices.redeeming.continuation.yield()
        let outcome = await first.value
        XCTAssertEqual(try? outcome.get(), .reset)
        XCTAssertEqual(devices.redeemed, ["first"])
        XCTAssertFalse(store.redeeming)
    }
}
