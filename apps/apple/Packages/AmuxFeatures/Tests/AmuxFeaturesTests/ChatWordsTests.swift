import AmuxFixtures
import AmuxCore
import AmuxWords
import XCTest

@testable import AmuxFeatures

final class ChatWordsTests: XCTestCase {
    private func row(_ kind: RowKind, attention: Bool = false, decision: Decision? = nil) -> Row {
        Row(
            id: "k", order: 1, atMs: 0, kind: kind, placement: .own, collapsed: false, attention: attention,
            decision: decision, group: nil, opens: nil, run: nil, turn: nil)
    }

    func testDurationsAndCountsReadTheWayTheVocabularyWritesThem() {
        XCTAssertEqual(ChatWords.duration(102_000), "1m 42s")
        XCTAssertEqual(ChatWords.duration(8_000), "8s")
        XCTAssertEqual(ChatWords.duration(3_300), "4s")
        XCTAssertEqual(ChatWords.duration(120), "1s")
        XCTAssertEqual(ChatWords.duration(0), "0s")
        XCTAssertEqual(ChatWords.duration(59_400), "1m")
        XCTAssertEqual(ChatWords.tokens(148_000), "148k")
        XCTAssertEqual(
            ChatWords.compaction(before: 148_000, after: 22_000, automatic: false),
            "Compacted · 148k → 22k")
        XCTAssertEqual(
            ChatWords.compaction(before: 248_000, after: 31_000, automatic: false, idle: true),
            "Compacted while idle · 248k → 31k")
        XCTAssertEqual(
            ChatWords.compaction(before: nil, after: nil, automatic: true, idle: true),
            "Compacted while idle")
        XCTAssertEqual(ChatWords.thinking(open: false, durationMs: 8_000), "Thought for 8s")
    }

    func testARunSaysWhatItDidAndThatItContinuesBelow() {
        let run = Run(
            first: "a", last: "b", steps: 6, live: false, openBelow: false, gapBelow: false, liveShown: false,
            unresolvedFailure: false, open: false, counts: RunCounts(commands: 0, edits: 0, reads: 4, searches: 2, lists: 0, fetches: 0, subagents: 0, other: 0, denied: 0), hidden: nil,
            recent: nil)
        XCTAssertEqual(ChatWords.run(run, counts: run.counts), "Read 4 files, searched 2 times")
        let open = Run(
            first: "a", last: "b", steps: 41, live: false, openBelow: true, gapBelow: false, liveShown: false,
            unresolvedFailure: false, open: false, counts: RunCounts(commands: 0, edits: 0, reads: 40, searches: 0, lists: 0, fetches: 0, subagents: 0, other: 1, denied: 0), hidden: nil,
            recent: nil)
        XCTAssertEqual(ChatWords.run(open, counts: open.counts), "Read 40+ files, used 1+ tools")
        // Cut by the running turn's unread earlier work: what it did, but no
        // numbers, since some of its steps sit in that work.
        let cut = Run(
            first: "a", last: "b", steps: 3, live: true, openBelow: false, gapBelow: true, liveShown: false,
            unresolvedFailure: false, open: false, counts: RunCounts(commands: 1, edits: 0, reads: 1, searches: 1, lists: 0, fetches: 0, subagents: 0, other: 0, denied: 0), hidden: nil,
            recent: nil)
        XCTAssertEqual(ChatWords.run(cut, counts: cut.counts), "Read files, ran commands, searched")
        let bare = Run(
            first: "a", last: "a", steps: 1, live: true, openBelow: false, gapBelow: true, liveShown: false,
            unresolvedFailure: false, open: false, counts: nil, hidden: nil, recent: nil)
        XCTAssertEqual(ChatWords.run(bare, counts: nil), "Took steps")
    }

    func testTheActivityLineNamesADescribedCommandInProseAndABareOneAsCode() {
        let command = { (description: String) in
            self.row(.command(
                command: "sleep 90\nmore", description: description, state: .running, outputHead: [],
                moreLines: 0, outputTrimmed: false, outputTail: [], outputLines: 0, durationMs: nil, exitCode: nil))
        }
        XCTAssertEqual(
            ChatWords.subject(of: command("Sleep for 90 seconds")), ChatWords.Subject("Sleep for 90 seconds", code: false))
        XCTAssertEqual(ChatWords.subject(of: command("")), ChatWords.Subject("sleep 90", code: true))
        XCTAssertEqual(
            ChatWords.subject(of: row(.explore(verb: .read, subject: "src/lib.rs", state: .running, result: ""))),
            ChatWords.Subject("src/lib.rs", code: true))
    }

    func testAnAgentThatCannotReopenItsConversationSaysSoByName() {
        XCTAssertEqual(
            ChatWords.endedForGood(provider: "OpenCode"), "Ended · OpenCode can’t reopen this conversation")
        XCTAssertEqual(
            ChatWords.settleEndsForGood(provider: "OpenCode"),
            "OpenCode can’t reopen this conversation, so settling ends it for good.")
    }

    func testSettlingAsksWhenItCutsWorkOrEndsTheConversationForGood() {
        let warning = { (turn: SettleTurn?, jobs: UInt32, resumable: Bool, native: Bool) in
            SettleWarning(
                backgroundJobs: jobs, subagents: 0, resumable: resumable, providerSubagent: native, turn: turn)
        }
        let idle = warning(nil, 0, true, false)
        XCTAssertFalse(idle.asks, "a message undoes it")
        XCTAssertNil(ChatWords.closeCuts(name: "desk-1", idle))
        XCTAssertNil(ChatWords.settleEndsForGood(provider: "OpenCode", idle))

        let working = warning(.working, 2, true, false)
        XCTAssertTrue(working.asks)
        XCTAssertEqual(ChatWords.closeCuts(name: "desk-1", working), "desk-1 is working and has 2 background jobs.")

        let unresumable = warning(nil, 0, false, false)
        XCTAssertTrue(unresumable.asks)
        XCTAssertFalse(unresumable.cuts)
        XCTAssertEqual(
            ChatWords.settleEndsForGood(provider: "OpenCode", unresumable),
            "OpenCode can’t reopen this conversation, so settling ends it for good.")

        let native = warning(nil, 0, false, true)
        XCTAssertFalse(native.asks, "a provider's subagent goes with its parent")
    }

    func testARefusedStepFoldsAsDeniedNotAsWhatItWouldHaveDone() {
        let counts = { (commands: UInt32, denied: UInt32) in
            RunCounts(
                commands: commands, edits: 0, reads: 0, searches: 0, lists: 0, fetches: 0, subagents: 0,
                other: 0, denied: denied)
        }
        let run = { (steps: UInt32) in
            Run(
                first: "a", last: "b", steps: steps, live: false, openBelow: false, gapBelow: false, liveShown: false,
                unresolvedFailure: false, open: false, counts: nil, hidden: nil, recent: nil)
        }
        XCTAssertEqual(ChatWords.run(run(1), counts: counts(0, 1)), "Denied 1 step")
        XCTAssertEqual(ChatWords.run(run(3), counts: counts(1, 2)), "Ran 1 command, denied 2 steps")
    }

    func testADescribedCommandReadsAsTheAgentsWordsOverTheCommand() {
        XCTAssertEqual(ChatWords.described("Run the quick checks\nand more"), "Run the quick checks")
        XCTAssertNil(ChatWords.described("  "), "Codex says nothing of the kind")
        XCTAssertEqual(ChatWords.commandLine("just premerge\n| tail"), "$ just premerge")
        XCTAssertEqual(ChatWords.describedState(.running, decided: false), "running")
        XCTAssertNil(ChatWords.describedState(.failed, decided: false), "the exit code says it")
        XCTAssertNil(ChatWords.describedState(.succeeded, decided: false))
    }

    func testACallsVerbSaysWhetherItAsksRunsWasRefusedOrRan() {
        let words = { (phase: CallPhase, row: Row) in
            ChatWords.verb(phase, row, wants: "Wants to run", doing: "Running", done: "Ran")
        }
        XCTAssertEqual(words(.asking, row(.stopped, attention: true)), "Wants to run")
        // Announced and asking nobody, it reads as under way.
        XCTAssertEqual(words(.pending, row(.stopped)), "Running")
        XCTAssertEqual(words(.running, row(.stopped)), "Running")
        XCTAssertEqual(words(.succeeded, row(.stopped)), "Ran")
        let denied = Decision(outcome: .denied, elsewhere: false, granted: nil, note: "Use cargo clean")
        XCTAssertEqual(words(.denied, row(.stopped, decision: denied)), "Denied")
        let allowed = Decision(outcome: .allowed, elsewhere: false, granted: .session, note: nil)
        XCTAssertEqual(words(.succeeded, row(.stopped, decision: allowed)), "Allowed")
        XCTAssertEqual(words(.running, row(.stopped, decision: allowed)), "Running")
        XCTAssertEqual(words(.failed, row(.stopped, decision: allowed)), "Ran")
    }

    func testAVerbThatNamesTheOutcomeLeavesItOutOfTheMeta() {
        let allowed = Decision(outcome: .allowed, elsewhere: false, granted: .session, note: nil)
        XCTAssertEqual(
            ChatWords.meta(["12s"], row(.stopped, decision: allowed), verbPhase: .succeeded),
            "12s · this session")
        let denied = Decision(outcome: .denied, elsewhere: false, granted: nil, note: "Use cargo clean")
        XCTAssertEqual(
            ChatWords.meta([], row(.stopped, decision: denied), verbPhase: .denied, note: false), "")
        XCTAssertNil(ChatWords.state(.denied, decided: true), "the decision says it")
        XCTAssertEqual(ChatWords.state(.asking, decided: false), "waiting")
    }

    func testTheRailRunsBetweenGridRowsAndBreaksAtProse() {
        let tool = row(.background(command: "npm run dev", description: "", running: true, durationMs: nil))
        let prose = row(.prose(text: [.text(Markdown(words: "Done."))], streaming: false, workingNote: false))
        XCTAssertEqual(RailJoin.of(tool, next: tool), RailJoin(continues: true))
        XCTAssertEqual(RailJoin.of(tool, next: prose), RailJoin(continues: false))
        XCTAssertEqual(RailJoin.of(tool, next: nil), RailJoin(continues: false))
        XCTAssertEqual(RailJoin.of(prose, next: tool), .none)
        let line = row(.turnLine(turnLine(.completed)))
        XCTAssertEqual(RailJoin.of(tool, next: line), RailJoin(continues: false), "a turn's line closes the rail")
    }

    private func turnLine(
        _ outcome: TurnEnding, durationMs: Int64? = 91_000, loading: Bool = false, unreachable: Bool = false,
        failed: Bool = false
    ) -> TurnLine {
        TurnLine(
            turn: 1, outcome: outcome, detail: "", open: false, loading: loading, unreachable: unreachable,
            failed: failed, answer: nil, durationMs: durationMs)
    }

    /// A turn's closing words go under the final message its line names,
    /// folded or opened; under the line when the turn left none, even
    /// opened with its steps after it; nowhere when it has no words.
    func testATurnsClosingWordsGoUnderTheFinalMessageItsLineNames() {
        func at(_ id: String, _ kind: RowKind) -> Row {
            Row(
                id: id, order: 1, atMs: 0, kind: kind, placement: .own, collapsed: false, attention: false,
                decision: nil, group: nil, opens: nil, run: nil, turn: nil)
        }
        func prompt(_ id: String) -> Row { at(id, .prompt(text: [], steered: false)) }
        func said(_ id: String) -> Row { at(id, .prose(text: [], streaming: false, workingNote: false)) }
        func line(answer: String?, detail: String = "Invalid API key") -> Row {
            var line = turnLine(.failed)
            line.detail = detail
            line.answer = answer
            return at("turn-line:1", .turnLine(line))
        }
        func under(_ rows: [Row]) -> [Int] {
            rows.indices.filter { place in TurnClosing.under(place: place) { rows[$0] } != nil }
        }
        XCTAssertEqual(under([prompt("p1"), line(answer: "a1"), said("a1"), prompt("p2")]), [2], "folded: under the answer")
        XCTAssertEqual(under([prompt("p1"), line(answer: nil), prompt("p2")]), [1], "no answer: under the line")
        XCTAssertEqual(under([prompt("p1"), line(answer: nil)]), [1], "the newest turn, no answer: under the line")
        XCTAssertEqual(
            under([prompt("p1"), line(answer: "a1"), said("w1"), said("w2"), said("a1"), prompt("p2"), said("l1")]), [4],
            "opened: under the answer, after the work")
        XCTAssertEqual(
            under([prompt("p1"), line(answer: nil), said("w1"), said("w2"), prompt("p2")]), [1],
            "opened, no answer: under the line, never its last step")
        XCTAssertEqual(under([prompt("p1"), line(answer: "a1", detail: ""), said("a1")]), [], "no words, nothing drawn")
        XCTAssertEqual(
            under([prompt("p1"), line(answer: "a1"), said("a1"), said("l1")]), [2], "a loose row after the turn is not the turn's")
    }

    /// A background job's end says how it went, as the terminal says it,
    /// not as a subagent.
    func testABackgroundJobsEndSaysHowItWent() {
        XCTAssertEqual(
            ChatWords.backgroundTask(.succeeded, "Run the nightly build"), "Background task finished: Run the nightly build")
        XCTAssertEqual(ChatWords.backgroundTask(.failed, ""), "Background task failed")
        XCTAssertEqual(ChatWords.backgroundTask(.cancelled, "soak\nmore"), "Background task stopped: soak")
    }

    /// The line says how the turn ended, as every client says it.
    func testTheTurnLineSaysHowEachTurnEnded() {
        XCTAssertEqual(ChatWords.turnLine(turnLine(.completed)), "Worked for 1m 31s")
        XCTAssertEqual(ChatWords.turnLine(turnLine(.stopped)), "Stopped after 1m 31s")
        XCTAssertEqual(ChatWords.turnLine(turnLine(.failed, durationMs: 40_000)), "Failed after 40s")
        XCTAssertEqual(ChatWords.turnLine(turnLine(.exited, durationMs: 180_000)), "Ended after 3m")
        XCTAssertEqual(ChatWords.turnLine(turnLine(.ended, durationMs: 180_000)), "Ended after 3m")
        XCTAssertEqual(ChatWords.turnLine(turnLine(.completed, durationMs: nil)), "Worked")
        XCTAssertNil(ChatWords.turnLineState(turnLine(.completed), host: "Studio"))
        XCTAssertEqual(ChatWords.turnLineState(turnLine(.completed, loading: true), host: "Studio"), "Loading…")
        XCTAssertEqual(
            ChatWords.turnLineState(turnLine(.completed, loading: true, unreachable: true), host: "Studio"),
            "Can’t reach Studio")
        XCTAssertEqual(
            ChatWords.turnLineState(turnLine(.completed, failed: true), host: "Studio"), "Couldn’t load this turn")
    }

    /// An opened step shows its output's end, the rest counted above it.
    func testAnOpenedStepCountsTheLinesAboveItsTail() {
        XCTAssertEqual(ChatWords.earlierLines(1), "… 1 earlier line")
        XCTAssertEqual(ChatWords.earlierLines(1_204), "… 1,204 earlier lines")
    }

    func testADecisionIsMetaWithScopeNoteAndWhereItWasAnswered() {
        let allowed = Decision(outcome: .allowed, elsewhere: false, granted: .session, note: nil)
        XCTAssertEqual(ChatWords.meta(["12s"], row(.stopped, decision: allowed)), "12s · allowed · this session")
        let denied = Decision(outcome: .denied, elsewhere: false, granted: nil, note: "Use cargo clean\nplease")
        XCTAssertEqual(
            ChatWords.meta([], row(.stopped, decision: denied), verbPhase: .denied),
            "“Use cargo clean”")
        let elsewhere = Decision(outcome: .allowed, elsewhere: true, granted: nil, note: nil)
        XCTAssertEqual(ChatWords.decision(elsewhere), "allowed · in the terminal")
    }

    func testADecidedPermissionSaysWhatWasGranted() {
        let always = Decision(
            outcome: .allowed, elsewhere: false,
            granted: .claude(subjects: ["cargo test"], directories: [], mode: "", modeName: "", destination: .project),
            note: nil)
        XCTAssertEqual(ChatWords.decision(always), "allowed · always cargo test in this project")
        let switched = Decision(
            outcome: .allowed, elsewhere: false,
            granted: .claude(subjects: [], directories: [], mode: "acceptEdits", modeName: "Accept edits", destination: .session),
            note: nil)
        XCTAssertEqual(ChatWords.decision(switched), "allowed · switched to Accept edits")
        let prefix = Decision(outcome: .allowed, elsewhere: false, granted: .commandPrefix(words: ["curl", "-s"]), note: nil)
        XCTAssertEqual(ChatWords.decision(prefix), "allowed · commands starting with curl -s")
        let hosts = Decision(outcome: .allowed, elsewhere: false, granted: .networkHosts(hosts: ["example.com"]), note: nil)
        XCTAssertEqual(ChatWords.decision(hosts), "allowed · network access to example.com")
    }

    func testPermissionsAndModesAreWordedFromTheCatalogue() {
        func permission(
            _ value: String, _ name: String, custom: Bool = false, unlisted: Bool = false,
            neverAsks: Bool = false, settable: Bool = true
        ) -> PermissionChoice {
            PermissionChoice(
                value: value, displayName: name, custom: custom, current: false, unlisted: unlisted,
                normal: false, neverAsks: neverAsks, settable: settable)
        }
        XCTAssertEqual(ChatWords.permission(permission("acceptEdits", "Accept edits")), "Accept edits")
        XCTAssertEqual(ChatWords.permission(permission("", "", custom: true)), "Custom")
        XCTAssertEqual(ChatWords.permissionDetail(permission("auto", "Auto")), "")
        XCTAssertEqual(ChatWords.permissionDetail(permission("full", "Full", neverAsks: true)), "Acts without asking")
        XCTAssertEqual(ChatWords.permissionDetail(permission("odd", "odd", unlisted: true)), "Reported by the agent")
        XCTAssertEqual(ChatWords.permissionDetail(permission("auto", "Auto", settable: false)), "Can’t be picked from here")
        XCTAssertEqual(
            ChatWords.mode(ModeChoice(value: "plan", displayName: "Plan", current: true, unlisted: false, normal: false, settable: true)),
            "Plan")
        let switching = Choice(
            outcome: .allowAlways(subjects: [], directories: [], mode: "acceptEdits", modeName: "Accept edits", scope: .session),
            primary: false, takesNote: false)
        XCTAssertEqual(ChatWords.choice(switching), "Switch to Accept edits")
        XCTAssertEqual(ChatWords.scopeRow(switching).title, "Switch to Accept edits")
    }

    func testChoicesAreStatedAsOutcomes() {
        let always = Choice(
            outcome: .allowAlways(subjects: ["cargo test"], directories: [], mode: "", modeName: "", scope: .project),
            primary: false, takesNote: false)
        XCTAssertEqual(ChatWords.choice(always), "Always allow cargo test in this project")
        XCTAssertEqual(
            ChatWords.choice(Choice(outcome: .allowSimilar(prefix: ["curl", "-s"]), primary: false, takesNote: false)),
            "Allow commands starting with curl -s")
        XCTAssertEqual(
            ChatWords.choice(Choice(outcome: .deny, primary: false, takesNote: true)), "Deny…")
        XCTAssertEqual(
            ChatWords.choice(Choice(outcome: .allowNetwork(hosts: ["localhost"]), primary: false, takesNote: false)),
            "Allow network access to localhost")
    }

    func testTheActivityLineNamesWhatIsHappeningAndForHowLong() {
        XCTAssertEqual(
            ChatWords.activity(.running(key: "k"), elapsedMs: 12_400, subject: "cargo test"),
            "Running cargo test · 12s")
        XCTAssertEqual(ChatWords.activity(.working, elapsedMs: 24_000, subject: nil), "Working · 24s")
        XCTAssertEqual(ChatWords.activity(.thinking, elapsedMs: 24_000, subject: nil), "Thinking")
        XCTAssertEqual(ChatWords.activity(.subagents(count: 3), elapsedMs: 5_000, subject: nil), "3 subagents working")
        // One of them waiting on the person: how they stand, as their group's row says it.
        let waiting = GroupState(
            agents: 3, running: 2, needsYou: 1, idle: 0, finished: 0, ended: 0, failed: 0, unknown: 0)
        XCTAssertEqual(
            ChatWords.activity(.subagents(count: 3), elapsedMs: 5_000, subject: nil, subagents: waiting),
            "3 subagents · 2 running · 1 waiting on you")
        let working = GroupState(
            agents: 3, running: 3, needsYou: 0, idle: 0, finished: 0, ended: 0, failed: 0, unknown: 0)
        XCTAssertEqual(
            ChatWords.activity(.subagents(count: 3), elapsedMs: 5_000, subject: nil, subagents: working),
            "3 subagents working")
        XCTAssertEqual(ChatWords.activity(.compacting, elapsedMs: 5_000, subject: nil), "Compacting")
        XCTAssertEqual(
            ChatWords.activity(.retrying(attempt: 2, maxAttempts: 10, retryAtMs: nil), elapsedMs: 0, subject: nil),
            "Retrying · attempt 2 of 10")
        XCTAssertEqual(
            ChatWords.activity(
                .retrying(attempt: 2, maxAttempts: 10, retryAtMs: 20_000), elapsedMs: 1_000, subject: nil,
                sinceMs: 10_000),
            "Retrying · attempt 2 of 10 · in 9s")
    }

    /// The line draws its subject in mono and its time at the right end, so
    /// the parts come apart.
    func testTheActivityLineComesInWordsSubjectAndTime() {
        let parts = ChatWords.activityParts(.running(key: "k"), elapsedMs: 12_400, subject: "cargo test")
        XCTAssertEqual(parts.words, "Running")
        XCTAssertEqual(parts.subject, "cargo test")
        XCTAssertEqual(parts.time, "12s")
        XCTAssertNil(ChatWords.activityParts(.running(key: "k"), elapsedMs: 0, subject: "").subject)
    }

    /// The dock's head names the task in progress, else the next one to do.
    func testTheTaskChipNamesTheTaskInProgress() {
        let tasks = TasksView(done: 1, total: 3, current: "Splitting the lexer", entries: [
            TaskLine(subject: "Read the parser", mark: .done),
            TaskLine(subject: "Split the lexer", mark: .current),
            TaskLine(subject: "Run the tests", mark: .todo),
        ])
        XCTAssertEqual(ChatWords.headTask(tasks), "Split the lexer")
        var waiting = tasks
        waiting.entries[1].mark = .done
        XCTAssertEqual(ChatWords.headTask(waiting), "Run the tests")
    }

    func testTheEmptyFieldSaysReplyOrWhySendingWaits() {
        XCTAssertEqual(
            ChatWords.placeholder(.send, host: "Studio", reach: .online(.direct), working: false),
            "Reply")
        XCTAssertEqual(
            ChatWords.placeholder(.send, host: "Studio", reach: .online(.direct), working: true),
            "Queue a message")
        XCTAssertEqual(
            ChatWords.placeholder(.waiting(.detached), host: "Studio", reach: .away, working: false),
            "Studio is out of reach · your draft is kept")
        XCTAssertEqual(
            ChatWords.placeholder(.resume, host: "Studio", reach: .online(.direct), working: false),
            "Reply")
    }

    /// A settled agent's head says what the person did, unless it failed.
    func testASettledAgentsHeadSaysSettledUnlessItFailed() {
        XCTAssertEqual(ChatWords.exited(.ended), "Stopped")
        XCTAssertEqual(ChatWords.exited(.finished), "Finished")
        XCTAssertEqual(ChatWords.exited(.ended, settled: true), "Settled")
        XCTAssertEqual(ChatWords.exited(.finished, settled: true), "Settled")
        XCTAssertEqual(ChatWords.exited(.failed("claude exited: exit code 1"), settled: true), "Claude exited: exit code 1")
    }

    func testAReachedLimitIsNamedWithItsResetInAComposerThatStillSends() {
        let now = Date(milliseconds: 1_800_000_000_000)
        let nowMs: Int64 = 1_800_000_000_000
        let usage = UsageView(blocked: true, windows: [
            UsageWindowView(label: .fiveHour, state: .blocked, resetsAtMs: nowMs + 7_200_000, usedPercent: 100),
            UsageWindowView(label: .weekly(model: nil), state: .ok, resetsAtMs: nowMs + 259_200_000, usedPercent: 64),
        ], credits: nil)
        let reached = ChatWords.limitReached(usage, now: now)
        XCTAssertTrue(reached.hasPrefix("5-hour limit reached · resets "), reached)
        XCTAssertEqual(
            ChatWords.placeholder(
                .send, host: "Studio", reach: .online(.direct), working: false, limit: reached),
            reached, "the limit is said where the next message is typed")
        var past = usage
        past.windows[0].resetsAtMs = nowMs - 1
        XCTAssertEqual(ChatWords.limitReached(past, now: now), "5-hour limit reached", "a reset already past is not promised")
        XCTAssertEqual(
            ChatWords.limitReached(UsageView(blocked: true, windows: [], credits: nil), now: now), "Usage limit reached")
    }

    func testAWindowOfUnknownUseReadsADashAndIsNeverTheFullest() {
        let now = Date(milliseconds: 1_800_000_000_000)
        let known = UsageWindowView(label: .fiveHour, state: .nearLimit, resetsAtMs: nil, usedPercent: 60)
        let unknown = UsageWindowView(label: .named("overage"), state: .unspecified, resetsAtMs: nil, usedPercent: nil)
        XCTAssertEqual(ChatWords.used(unknown), "—")
        XCTAssertEqual(
            ChatWords.limitReached(UsageView(blocked: true, windows: [unknown, known], credits: nil), now: now),
            "5-hour limit reached")
    }

    func testSigningInIsAskedForOnTheAgentsHostInItsOwnWords() {
        XCTAssertEqual(ChatWords.needsSignIn("Claude"), "Claude needs you to sign in")
        XCTAssertEqual(
            ChatWords.signInSteps("Run claude and sign in with /login.", host: "desk"),
            "Run claude and sign in with /login on desk.")
        XCTAssertEqual(ChatWords.needsSignIn("Codex"), "Codex needs you to sign in")
        XCTAssertEqual(ChatWords.signInSteps("Run codex login.", host: "desk"), "Run codex login on desk.")
        // An ACP agent's own words, shown as the host gives them.
        XCTAssertEqual(
            ChatWords.signInSteps("Run opencode auth login in the terminal", host: "desk"),
            "Run opencode auth login in the terminal on desk.")
        XCTAssertEqual(ChatWords.signInSteps("", host: "desk"), "Sign it in on desk.")
        // After a sentence that already named the host.
        XCTAssertEqual(ChatWords.signInStepsThere("Run codex login."), "Run codex login there.")
        XCTAssertEqual(ChatWords.signInStepsThere(""), "Sign it in there.")
    }

    /// The notice stands above a composer that still sends, so it ends
    /// saying that sending is how to try again.
    func testTheSignInNoticeEndsSayingSendingTriesAgain() {
        let failed = SignInView(
            state: .failed, account: "ada@example.com", message: "OAuth token has expired.",
            providerName: "Claude", hint: "Run claude and sign in with /login.")
        XCTAssertEqual(
            ChatWords.signInDetail(failed, host: "desk"),
            """
            Sign-in failed · ada@example.com
            OAuth token has expired.
            Run claude and sign in with /login on desk.
            Signed in elsewhere? Send a message to try again.
            """)
        let signedOut = SignInView(
            state: .signedOut, account: "", message: "", providerName: "Codex", hint: "Run codex login.")
        XCTAssertEqual(
            ChatWords.signInDetail(signedOut, host: "desk"),
            "Signed out\nRun codex login on desk.\nSigned in elsewhere? Send a message to try again.")
    }

    /// OpenCode and the fake agent name their sign-in command between
    /// backticks; it is drawn as code, never with the backticks showing.
    func testAnAgentsBacktickedCommandIsDrawnAsCode() {
        let drawn = ChatWords.withCode("Run `opencode auth login` in the terminal on desk.")
        XCTAssertEqual(String(drawn.characters), "Run opencode auth login in the terminal on desk.")
        let code = drawn.runs.filter { $0.inlinePresentationIntent == .code }
            .map { String(drawn[$0.range].characters) }
        XCTAssertEqual(code, ["opencode auth login"])
        XCTAssertEqual(ChatWords.withoutCodeMarks("Run `a` then `b`."), "Run a then b.")
        // Words with no span are as written, and a span never closed keeps
        // its backtick.
        XCTAssertEqual(ChatWords.withoutCodeMarks("Run codex login."), "Run codex login.")
        XCTAssertEqual(ChatWords.withoutCodeMarks("a `b` c `d"), "a b c `d")
    }

    func testAQueuedPromptSaysWhetherItWasSteered() {
        let queued = QueuedRow(
            inputId: [1], text: [], steered: false, canWithdraw: true, canSendNow: true,
            fromAgent: nil)
        XCTAssertEqual(ChatWords.queued(queued), "queued")
        var steered = queued
        steered.steered = true
        XCTAssertEqual(ChatWords.queued(steered), "steered")
        XCTAssertEqual(ChatWords.underway(.mayNotHaveArrived, host: "Studio"), "may not have arrived")
        XCTAssertEqual(ChatWords.underway(.sending(waiting: true), host: "Studio"), "waiting for Studio…")
    }

    func testASecretAnswerIsNeverShown() {
        XCTAssertEqual(ChatWords.answer(AnswerView(picked: [], hidden: true, skipped: false, note: nil, other: nil)), "answered (hidden)")
        XCTAssertEqual(
            ChatWords.answer(AnswerView(picked: ["macOS"], hidden: false, skipped: false, note: nil, other: "BSD")), "macOS, “BSD”")
    }

    func testAQuestionLeftUnansweredReadsSkipped() {
        let left = AnswerView(picked: [], hidden: false, skipped: true, note: "later", other: nil)
        XCTAssertEqual(ChatWords.answer(left), "Skipped")
    }

    private func field(
        _ name: String, _ kind: FormFieldKind, required: Bool = false, initial: FormValue = .text("")
    ) -> FormField {
        FormField(name: name, title: name, description: "", required: required, kind: kind, initial: initial)
    }

    private var asked: [FormField] {
        [
            field("repo", .text(maxLength: nil, minLength: nil), required: true),
            field("count", .number(integer: true, maximum: nil, minimum: 1)),
            field("assign", .toggle, initial: .toggle(true)),
        ]
    }

    /// The phone holds values and words problems; whether the form can go is
    /// the shared view's check, reached through the bridge.
    func testTheSharedCheckGatesSubmitAndAChangedFieldSaysWhy() throws {
        let entries = FormEntry.entries(asked)
        XCTAssertEqual(entries.map(\.value), [.text(""), .text(""), .toggle(true)])
        let untouched = try XCTUnwrap(Bridge.formProblems(asked, entries.map(\.value)))
        XCTAssertEqual(untouched, [FormProblem(field: 0, problem: .required)])
        XCTAssertNil(FormEntry.shown(untouched, at: 0, of: entries[0]), "a required field says so on its label")
        var filled = entries
        filled[0].value = .text("ada/amux")
        filled[1].value = .text("0")
        let low = try XCTUnwrap(Bridge.formProblems(asked, filled.map(\.value)))
        XCTAssertEqual(FormEntry.shown(low, at: 1, of: filled[1]), .belowMinimum(minimum: 1))
        filled[1].value = .text("3")
        XCTAssertEqual(Bridge.formProblems(asked, filled.map(\.value)), [])
    }

    func testAFormDrawnAgainRestoresTheValuesItKept() {
        var typed = FormEntry.entries(asked)
        typed[0].value = .text("ada/amux")
        typed[2].value = .toggle(false)
        let kept = typed.map(\.value)
        XCTAssertEqual(FormEntry.entries(asked, kept: kept), typed, "drawn again, it holds what was typed")
        XCTAssertEqual(FormEntry.entries(asked, kept: nil), FormEntry.entries(asked), "a new form starts as written")
        XCTAssertEqual(
            FormEntry.entries(asked, kept: [.text("ada/amux")]).map(\.value), [.text(""), .text(""), .toggle(true)],
            "values kept for another shape of form are not this one's")
    }

    func testEveryFieldProblemHasWords() {
        let problems: [FieldProblem] = [
            .required, .notANumber, .notWholeNumber, .belowMinimum(minimum: 1), .aboveMaximum(maximum: 2.5),
            .tooShort(minLength: 1), .tooLong(maxLength: 80), .tooFew(minItems: 2), .tooMany(maxItems: 3),
        ]
        for problem in problems {
            XCTAssertFalse(ChatWords.fieldProblem(problem).isEmpty, "\(problem)")
        }
        XCTAssertEqual(ChatWords.fieldProblem(.tooShort(minLength: 1)), "At least 1 character")
        XCTAssertEqual(ChatWords.fieldProblem(.aboveMaximum(maximum: 2.5)), "At most 2.5")
    }

    func testEveryNameProblemHasWords() {
        for problem in AgentNameProblem.allCases {
            XCTAssertFalse(ChatWords.nameProblem(problem).isEmpty, "\(problem)")
        }
    }

    func testTheReviewSaysHowMuchChangedAndWhatASentReviewCarries() {
        XCTAssertEqual(ChatWords.changes(files: 1, added: 18, removed: 2), "1 file, 18 added, 2 removed")
        XCTAssertEqual(ChatWords.changes(files: 4, added: 0, removed: 28), "4 files, 0 added, 28 removed")
        XCTAssertEqual(ChatWords.commentOn(lines: 1), "Comment on 1 line")
        XCTAssertEqual(ChatWords.commentOn(lines: 5), "Comment on 5 lines")
        let sent = SentReviewRef(reviewId: [1], round: 1, inputId: [7])
        XCTAssertEqual(
            ChatWords.chip(.sentReview(comments: 2, review: sent, text: "src/lib.rs:4")), "Review · 2 comments")
        // A sent prompt is heard whole, the review's chip among its words.
        XCTAssertEqual(
            ChatWords.spoken(of: [
                .text("Please check against "),
                .attachment(.sentReview(comments: 2, review: sent, text: "src/lib.rs:4")),
            ]),
            "Please check against, Review · 2 comments")
    }

    /// The chip says the model by the one name the view gives it, its
    /// effort, and only a permission or mode other than the normal one.
    func testTheModelChipSaysTheSummaryTheViewHandsOver() {
        let permission = PermissionChoice(
            value: "acceptEdits", displayName: "Accept edits", custom: false, current: true,
            unlisted: false, normal: false, neverAsks: false, settable: true)
        let plan = ModeChoice(
            value: "plan", displayName: "Plan", current: true, unlisted: false, normal: false,
            settable: true)
        let summary = ControlsSummary(effort: "high", mode: nil, model: "Sonnet 5", permission: nil)
        let chip = ChatWords.chip(summary)
        XCTAssertEqual(chip?.model, "Sonnet 5")
        XCTAssertEqual(chip?.detail, "high")
        XCTAssertEqual(chip?.unusual, [])
        var unusual = summary
        unusual.permission = permission
        unusual.mode = plan
        XCTAssertEqual(ChatWords.chip(unusual)?.unusual, ["Accept edits", "Plan"])
        var custom = permission
        custom.custom = true
        custom.value = ""
        custom.displayName = ""
        XCTAssertEqual(ChatWords.permission(custom), "Custom")
        XCTAssertNil(ChatWords.chip(ControlsSummary(effort: nil, mode: nil, model: nil, permission: nil)))
    }

    func testAContextNearItsEndIsSaidOnTheModelPillAndOnlyThen() {
        let summary = ControlsSummary(effort: "high", mode: nil, model: "Sonnet 5", permission: nil)
        let full = ContextView(usedTokens: 184_000, nearFull: true, percent: 92, windowTokens: 200_000)
        XCTAssertEqual(ChatWords.chip(summary, context: full)?.unusual, ["92% context"])
        var roomy = full
        roomy.nearFull = false
        XCTAssertEqual(ChatWords.chip(summary, context: roomy)?.unusual, [])
        XCTAssertEqual(ChatWords.contextUsed(full), "184k of 200k tokens")
    }

    /// Where only the agent's own commands change the model and effort,
    /// the phone says so, naming the commands the view hands over.
    func testTypedChangesNameTheAgentsCommands() {
        let typed = Changeability(
            model: .byTyping("/model"), effort: .byTyping("/effort"), permission: .cycle, mode: .notOffered)
        XCTAssertEqual(
            ChatWords.byTyping(typed),
            "To change the model or effort, type /model <name> or /effort <level> in the composer.")
        let picked = Changeability(model: .pick, effort: .pick, permission: .pick, mode: .notOffered)
        XCTAssertNil(ChatWords.byTyping(picked))
        XCTAssertEqual(ChatWords.lines(1), "1 line")
        XCTAssertEqual(ChatWords.lines(3), "3 lines")
    }

    /// An edit's ask says whether it creates the file (docs/CLIENT.md: the
    /// ask's `created` is there "so it reads 'Wants to create'"); the
    /// terminal's card and the phone's own row both say it, the card does not.
    func testAnEditCardThatCreatesItsFileSaysSo() {
        let card = { (created: Bool?) in
            AskCard(
                kind: .codex, key: "ask:1", itemKey: "", position: 1, count: 1,
                body: .edit(
                    path: "/work/notes.txt", files: 1, added: 1, removed: 0, patch: [], reason: "",
                    created: created, line: 1),
                choices: [], questionNote: false, questionSkip: false, questionReply: false, replyInstead: false,
                stopsTurn: false, defaultToNo: false, state: .open)
        }
        XCTAssertEqual(ChatWords.headline(card(false)), "Wants to edit a file")
        XCTAssertTrue(
            ChatWords.headline(card(true)).contains("create"),
            "a new file's card reads \(ChatWords.headline(card(true)))")
    }

    // MARK: - Subagents

    /// How a subagent stands reads from its fleet row whenever the fleet
    /// holds it, the call's own state only in its place.
    func testASubagentStandsAsItsFleetRowSays() {
        let opened = { (phase: PhaseView) in
            OpenedAgent(agent: AgentKey(host: [1], agent: [2]), name: "Survey", kind: .claudeSdk, phase: phase)
        }
        XCTAssertEqual(AgentStanding.of(opened(.working), call: .succeeded).words, "running")
        XCTAssertEqual(AgentStanding.of(opened(.needsYou), call: .running).words, "waiting on you")
        XCTAssertEqual(AgentStanding.of(opened(.exited(cause: .finished)), call: .running).words, "done")
        XCTAssertEqual(AgentStanding.of(opened(.exited(cause: .ended)), call: .failed).words, "stopped")
        XCTAssertEqual(AgentStanding.of(opened(.exited(cause: .failed("code 1"))), call: .succeeded).words, "failed")
        XCTAssertEqual(AgentStanding.of(nil, call: .succeeded).words, "done")
        XCTAssertEqual(AgentStanding.of(nil, call: .pending).words, "running")
    }

    /// "4 subagents · 2 running · 1 waiting on you · 1 done", leaving out
    /// what the fleet does not hold, and its mark taking the person first.
    func testAGroupSaysWhatItsSubagentsComeTo() {
        let state = GroupState(
            agents: 4, running: 2, needsYou: 1, idle: 0, finished: 1, ended: 0, failed: 0, unknown: 0)
        XCTAssertEqual(ChatWords.subagentGroup(4), "4 subagents")
        XCTAssertEqual(ChatWords.subagentGroup(1), "1 subagent")
        XCTAssertEqual(ChatWords.subagentGroupState(state), "2 running · 1 waiting on you · 1 done")
        XCTAssertEqual(ChatWords.subagentGroupStanding(state), .needsYou)
        let ended = GroupState(
            agents: 3, running: 0, needsYou: 0, idle: 0, finished: 1, ended: 1, failed: 0, unknown: 1)
        XCTAssertEqual(ChatWords.subagentGroupState(ended), "1 done · 1 stopped")
        XCTAssertEqual(ChatWords.subagentGroupStanding(ended), .done)
    }

    /// A subagent's composer names its provider and has no placeholder to
    /// show, since there is no field.
    func testASubagentsComposerNamesWhoRunsIt() {
        XCTAssertEqual(ChatWords.nativeRunner("Claude"), "Claude runs this subagent")
        XCTAssertEqual(ChatWords.nativeRunner("Codex"), "Codex runs this subagent")
        XCTAssertEqual(ChatWords.nativeRunner(nil), "Its provider runs this subagent")
        XCTAssertEqual(
            ChatWords.placeholder(.native(stop: .unavailable), host: "desk", reach: .online(.direct), working: true), "")
    }
}
