import AmuxCore
import AmuxPush
import AmuxValues
import AmuxWords
import Foundation
import XCTest

@testable import AmuxFeatures

/// A fleet row's second line and a chat's overview, in the words the
/// terminal uses for the same facts.
final class FleetWordsTests: XCTestCase {
    private let now = Date(timeIntervalSince1970: 1_790_000_000)
    private var nowMs: Int64 { Int64(now.timeIntervalSince1970 * 1_000) }

    private func said(_ line: SecondLine, provider: String = "Claude") -> String? {
        FleetWords.secondLine(line, provider: provider, now: now)?.text
    }

    private func asks(_ wants: Wants, more: UInt32 = 0) -> SecondLine {
        .said(.ask(key: "k", wants: wants, why: "", more: more))
    }

    func testAnAskSaysWhatItAsksAndHowManyMoreWait() {
        XCTAssertEqual(said(asks(.run(command: "cargo test\n--all"))), "Wants to run cargo test")
        XCTAssertEqual(
            said(asks(.change(path: "src/a.rs", files: 1, created: true), more: 2)),
            "Wants to create src/a.rs · 2 more")
        XCTAssertEqual(
            said(asks(.change(path: "src/a.rs", files: 1, created: nil))), "Wants to write src/a.rs")
        XCTAssertEqual(said(asks(.plan(title: ""))), "Has a plan for you to decide")
        XCTAssertEqual(said(asks(.question(text: "Which base?"))), "Which base?")
        XCTAssertEqual(
            said(asks(.other(server: "linear", text: "Sign in\nnow"))), "linear: Sign in")
        XCTAssertEqual(
            FleetWords.secondLine(asks(.plan(title: "")), provider: "Codex", now: now)?.ink, .ask)
    }

    /// Background jobs lead an idle or working line, as the terminal's row
    /// counts them, and never displace an ask.
    func testBackgroundJobsLeadTheLine() {
        func with(_ line: SecondLine, _ jobs: UInt32) -> String? {
            FleetWords.secondLine(line, provider: "Codex", now: now, backgroundJobs: jobs)?.text
        }
        XCTAssertEqual(with(.lastSaid("Started the server."), 1), "1 background job · Started the server.")
        XCTAssertEqual(with(.blank, 3), "3 background jobs running")
        let thinking = Activity(kind: .thinking, sinceMs: 0, turnSinceMs: 0)
        XCTAssertEqual(
            with(.step(AmuxValues.ActivityLine(activity: thinking, step: nil, subagents: nil)), 2),
            "2 background jobs · \(said(.step(AmuxValues.ActivityLine(activity: thinking, step: nil, subagents: nil)))!)")
        XCTAssertEqual(with(asks(.plan(title: "")), 2), "Has a plan for you to decide")
        XCTAssertEqual(with(.lastSaid("Done."), 0), "Done.")
    }

    func testAWorkingAgentNamesItsStep() {
        let running = Activity(kind: .running(key: "s1"), sinceMs: 0, turnSinceMs: 0)
        XCTAssertEqual(said(.step(AmuxValues.ActivityLine(activity: running, step: "npm test\nmore", subagents: nil))), "npm test")
        let thinking = Activity(kind: .thinking, sinceMs: 0, turnSinceMs: 0)
        XCTAssertEqual(said(.step(AmuxValues.ActivityLine(activity: thinking, step: nil, subagents: nil))), "Thinking")
    }

    /// A parent waiting on its subagents says how they stand once one of
    /// them waits on the person, as its chat's activity line does, and
    /// that they work otherwise.
    func testAParentSaysASubagentWaitsOnYouAsItsChatDoes() {
        let waits = Activity(kind: .subagents(count: 3), sinceMs: 0, turnSinceMs: 0)
        func live(running: UInt32, needsYou: UInt32) -> GroupState {
            var parts: [StandingCount] = []
            if running > 0 { parts.append(StandingCount(standing: .running, count: running)) }
            if needsYou > 0 { parts.append(StandingCount(standing: .needsYou, count: needsYou)) }
            let total = running + needsYou
            return GroupState(
                agents: total, running: running, needsYou: needsYou, idle: 0, finished: 0,
                ended: 0, failed: 0, unknown: 0,
                summary: SubagentGroupSummary(
                    total: total, parts: parts, standing: needsYou > 0 ? .needsYou : .running))
        }
        XCTAssertEqual(
            said(.step(AmuxValues.ActivityLine(
                activity: waits, step: nil, subagents: live(running: 2, needsYou: 1)))),
            "3 subagents · 2 running · 1 waiting on you")
        XCTAssertEqual(
            said(.step(AmuxValues.ActivityLine(
                activity: waits, step: nil, subagents: live(running: 3, needsYou: 0)))),
            "3 subagents working")
    }

    func testAStuckAgentWarnsAndSaysWhenItCanGoOn() {
        let signedOut = FleetWords.secondLine(
            .said(.signedOut), provider: "Codex", now: now)
        XCTAssertEqual(signedOut?.text, "Signed out of Codex")
        XCTAssertEqual(signedOut?.ink, .warning)
        XCTAssertEqual(
            said(.said(.signedOut)), "Signed out of Claude")
        XCTAssertEqual(
            said(.said(.signedOut), provider: "OpenCode"), "Signed out of OpenCode",
            "any agent is named as its host names it")
        XCTAssertEqual(said(.said(.usageLimit(resetsAtMs: nil))), "Usage limit reached")
        XCTAssertEqual(
            said(.said(.usageLimit(resetsAtMs: nowMs - 1))), "Usage limit reached",
            "a reset already past is not promised")
        XCTAssertTrue(
            said(.said(.usageLimit(resetsAtMs: nowMs + 3_600_000)))?
                .hasPrefix("Usage limit reached · resets ") == true)
        let failed = FleetWords.secondLine(
            .said(.failed(message: "Connection refused\nretry")), provider: "Codex", now: now)
        XCTAssertEqual(failed?.text, "Connection refused")
        XCTAssertEqual(failed?.ink, .warning)
    }

    func testWhatTheStateWordAlreadySaysIsNotSaidAgain() {
        XCTAssertNil(said(.exited(.finished)))
        XCTAssertNil(said(.exited(.ended)))
        XCTAssertNil(said(.blank))
        XCTAssertNil(said(.lastSaid("")))
        let failed = FleetWords.secondLine(.exited(.failed("code 1")), provider: "Codex", now: now)
        XCTAssertEqual(failed?.text, "Code 1")
        XCTAssertEqual(failed?.ink, .error)
        XCTAssertEqual(said(.lastSaid("Done: the tests pass.")), "Done: the tests pass.")
    }

    func testTheOverviewWordsUsageAndChanges() {
        let near = UsageWindowView(
            label: .weekly(model: "Fable"),
            usedPercent: 83.6,
            resetsAtMs: nowMs + 4 * 86_400_000,
            state: .nearLimit)
        XCTAssertEqual(ChatWords.usageLabel(near.label), "Fable weekly limit")
        XCTAssertEqual(ChatWords.used(near), "84% used")
        XCTAssertEqual(
            ChatWords.usageDetail(near, now: now),
            "near · resets \(now.addingTimeInterval(4 * 86_400).formatted(.dateTime.weekday(.abbreviated)))")
        let unknown = UsageWindowView(label: .fiveHour, usedPercent: 10, resetsAtMs: nil, state: .unspecified)
        XCTAssertNil(ChatWords.usageDetail(unknown, now: now))
        XCTAssertEqual(ChatWords.comparison(.uncommitted, base: "main"), "Uncommitted")
        XCTAssertEqual(ChatWords.comparison(.onBranch, base: "main"), "vs main")
        XCTAssertEqual(ChatWords.counts(added: 25, removed: 8), "+25 \u{2212}8")
        XCTAssertEqual(ChatWords.counts(added: 0, removed: 12), "\u{2212}12")
        XCTAssertEqual(ChatWords.ran(since: nowMs - 14 * 60_000, now: now), "14m")
    }
}
