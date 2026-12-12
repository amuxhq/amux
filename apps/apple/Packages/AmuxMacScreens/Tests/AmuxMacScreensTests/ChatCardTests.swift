import AmuxValues
import AmuxWords
import XCTest

@testable import AmuxMacScreens

/// Where the chat's column goes to make room for the card, and when there
/// is none.
final class ChatColumnTests: XCTestCase {
    /// The chat's room in a window this wide, beside the fleet as it first
    /// is.
    private func room(_ window: CGFloat) -> CGFloat { window - Metrics.rail - Metrics.sidebar - Metrics.gap }

    func testAWideRoomKeepsTheColumnCentredBesideTheCard() {
        let wide = ChatColumn(room: room(1840), card: true)
        XCTAssertTrue(wide.showsCard)
        XCTAssertEqual(wide.width, Metrics.reading)
        XCTAssertEqual(wide.shift(in: room(1840)), 0, accuracy: 1)
    }

    func testTheColumnMovesLeftBeforeItNarrows() {
        let room: CGFloat = Metrics.reading + Metrics.gutter + ChatColumn.card + ChatColumn.inset + ChatColumn.gap
        let moved = ChatColumn(room: room, card: true)
        XCTAssertEqual(moved.width, Metrics.reading, "nothing is taken from the column while moving it is enough")
        XCTAssertEqual(moved.x, Metrics.gutter)
        let narrowed = ChatColumn(room: room - 40, card: true)
        XCTAssertEqual(narrowed.width, Metrics.reading - 40)
        XCTAssertEqual(narrowed.x, Metrics.gutter)
    }

    func testTheCardShowsAtTheWindowsFirstSize() {
        XCTAssertTrue(ChatColumn(room: room(MainWindowSize.first.width), card: true).showsCard)
    }

    func testTheCardGoesRatherThanTheColumnBecomingTooNarrowToRead() {
        let least = ChatColumn.narrowest + Metrics.gutter + ChatColumn.card + ChatColumn.inset + ChatColumn.gap
        let last = ChatColumn(room: least, card: true)
        XCTAssertTrue(last.showsCard)
        XCTAssertEqual(last.width, ChatColumn.narrowest)
        let without = ChatColumn(room: least - 1, card: true)
        XCTAssertFalse(without.showsCard)
        XCTAssertEqual(without, ChatColumn(room: least - 1, card: false), "the column takes its room back")
    }

    func testTheColumnNeverReachesTheCard() {
        for room in stride(from: CGFloat(300), through: 2400, by: 7) {
            let column = ChatColumn(room: room, card: true)
            guard column.showsCard else { continue }
            XCTAssertLessThanOrEqual(
                column.x + column.width + ChatColumn.gap, room - ChatColumn.inset - ChatColumn.card, "\(room)")
        }
    }

    func testWithNoCardTheColumnIsCentred() {
        let column = ChatColumn(room: 1000, card: false)
        XCTAssertEqual(column.width, Metrics.reading)
        XCTAssertEqual(column.x, 132)
        XCTAssertFalse(column.showsCard)
        XCTAssertEqual(ChatColumn(room: 500, card: false).width, 500 - 2 * Metrics.gutter)
    }
}

/// What the card lists for what the app holds about an agent.
final class ChatCardTests: XCTestCase {
    private func card(
        git: BranchView? = BranchView(name: "grand-falcon", base: "main"), here: Bool = true, native: Bool = false,
        overview: Overview? = nil, parent: FleetCard? = nil, children: [FleetCard] = [],
        terminals: [TerminalItem] = [], previews: Int = 0
    ) -> ChatCard? {
        ChatCard(
            git: git, folder: "/src/amux", here: here, native: native, changes: nil, overview: overview,
            family: FamilyHeader(parent: parent, children: children, attention: .working, needYou: 0),
            terminals: terminals, previews: (0..<previews).map { _ in (id: UUID(), title: "localhost:5173") })
    }

    private func overview(jobs: [JobRow] = [], servers: [ServerView] = [], tasks: TasksView? = nil) -> Overview {
        Overview(tasks: tasks, jobs: jobs, failedServers: servers)
    }

    private func job(_ kind: BackgroundKind) -> JobRow {
        JobRow(step: nil, command: "just test", startedAtMs: 0, kind: kind, stop: .offered(key: "job"))
    }

    private let server = ServerView(name: "linear", error: "connection refused", needsAuth: false)
    private let signedOut = ServerView(name: "drive", error: "", needsAuth: true)

    private func child(_ number: UInt8, _ state: RowState, family: Attention) -> FleetCard {
        FleetCard(
            agent: AgentKey(host: [1], agent: [number]), name: "agent-\(number)", handle: "agent-\(number)",
            kind: .claude, provider: "claude", providerName: "Claude", attention: family, state: state,
            exitCause: nil, branch: "main", folder: "/src/amux", repository: nil, phaseSinceMs: 0, host: "studio",
            hostReach: .online(.direct), place: "amux", placeAndDevice: "amux", familyAttention: family, members: 1,
            descendants: 0, backgroundJobs: 0, closeHeld: false, filing: .open, topLevel: false, native: false)
    }

    func testANewChatHasItsFirstRowsAndNoSections() throws {
        let card = try XCTUnwrap(card())
        XCTAssertEqual(card.head, .branch(name: "grand-falcon", base: "main"))
        XCTAssertTrue(card.reviews)
        XCTAssertEqual(card.folder, "/src/amux")
        XCTAssertEqual(card.sections, [])
    }

    func testASectionShowsOnlyWithSomethingInIt() throws {
        let tasks = TasksView(
            done: 1, total: 2, current: "Writing", entries: [
                TaskLine(subject: "Read", mark: .done), TaskLine(subject: "Write", mark: .current),
            ])
        let full = try XCTUnwrap(card(
            overview: overview(jobs: [job(.shell), job(.monitor)], tasks: tasks),
            children: [child(2, .working, family: .working)], terminals: [terminal()], previews: 1))
        XCTAssertEqual(full.sections, [.tasks, .background, .subagents, .tools])
        XCTAssertEqual(full.sections.map(full.count), ["1 of 2", "2", "1", "2"])
        XCTAssertEqual(try XCTUnwrap(card(previews: 1)).sections, [.tools])
        XCTAssertEqual(try XCTUnwrap(card(overview: overview(servers: [server]))).sections, [.background])
    }

    /// The provider's subagents are agents, so they are not listed again
    /// among its commands.
    func testAProvidersSubagentIsNotABackgroundCommand() throws {
        let card = try XCTUnwrap(card(overview: overview(jobs: [job(.subagent)])))
        XCTAssertEqual(card.sections, [])
    }

    func testOutsideGitTheFolderHeadsItAndNothingIsReviewed() throws {
        let card = try XCTUnwrap(card(git: nil))
        XCTAssertEqual(card.head, .folder("amux"))
        XCTAssertFalse(card.reviews)
    }

    func testOnAnotherDeviceThereIsNoEditorToOpenItsFolderIn() throws {
        XCTAssertNil(try XCTUnwrap(card(here: false)).folder)
        XCTAssertNil(card(git: nil, here: false), "a folder's name alone is no card")
        let sectioned = try XCTUnwrap(card(git: nil, here: false, children: [child(2, .working, family: .working)]))
        XCTAssertEqual(sectioned.head, .folder("amux"))
    }

    /// Its provider says nothing of its branch, and the folder's changes are
    /// its parent's to review.
    func testAProvidersOwnSubagentSaysWhereItWorksAndWhoStartedIt() throws {
        let parent = child(1, .working, family: .working)
        let card = try XCTUnwrap(card(git: nil, native: true, parent: parent))
        XCTAssertEqual(card.head, .folder("amux"))
        XCTAssertEqual(card.folder, "/src/amux")
        XCTAssertEqual(card.parent, parent)
        XCTAssertFalse(card.reviews)
        let elsewhere = try XCTUnwrap(self.card(git: nil, here: false, native: true, parent: parent))
        XCTAssertNil(elsewhere.folder)
        XCTAssertEqual(elsewhere.parent, parent, "its parent is worth a card by itself")
    }

    func testSubagentsThatEndedLeaveAndThoseWaitingComeFirst() throws {
        let card = try XCTUnwrap(card(children: [
            child(2, .working, family: .working),
            child(3, .exited(.finished), family: .exited),
            child(4, .exited(.failed("exit 1")), family: .exited),
            child(5, .needsYou, family: .needsYou),
            child(6, .exited(.ended), family: .exited),
            child(7, .hostAway, family: .working),
            child(8, .idle, family: .idle),
        ]))
        XCTAssertEqual(card.subagents.map(\.card.name), ["agent-5", "agent-2", "agent-4", "agent-7"])
        XCTAssertEqual(card.subagents.map(\.mark), [.waiting, nil, .failed, .away])
    }

    func testAFoldedHeadingKeepsItsMostUrgentMark() throws {
        let waiting = child(5, .needsYou, family: .needsYou)
        let failed = child(4, .exited(.failed("exit 1")), family: .exited)
        let working = child(2, .working, family: .working)
        XCTAssertEqual(try XCTUnwrap(card(children: [failed, waiting])).urgent(.subagents), .waiting)
        XCTAssertEqual(try XCTUnwrap(card(children: [working, failed])).urgent(.subagents), .failed)
        XCTAssertNil(try XCTUnwrap(card(children: [working])).urgent(.subagents))
        XCTAssertEqual(
            try XCTUnwrap(card(overview: overview(jobs: [job(.shell)], servers: [server]))).urgent(.background), .server)
        XCTAssertNil(try XCTUnwrap(card(overview: overview(jobs: [job(.shell)]))).urgent(.background))
    }

    /// A server only waiting to be signed in to is listed, but is no alarm.
    func testAServerNeedingSignInIsListedBelowAFailureWithoutAlarm() throws {
        let alone = try XCTUnwrap(card(overview: overview(servers: [signedOut])))
        XCTAssertEqual(alone.sections, [.background])
        XCTAssertEqual(alone.count(.background), "")
        XCTAssertNil(alone.urgent(.background))
        let both = try XCTUnwrap(card(overview: overview(servers: [signedOut, server])))
        XCTAssertEqual(both.servers.map(\.name), ["linear", "drive"])
        XCTAssertEqual(both.urgent(.background), .server)
    }

    private func terminal(
        _ state: TerminalRunState = .prompt, command: String = "", exit: Int32? = nil
    ) -> TerminalItem {
        TerminalItem(
            id: "a", name: "zsh", state: state, command: command, exitCode: exit, lastLine: "", cwd: "/src/amux",
            views: 1, runningSinceMs: 0, usedAtMs: 0)
    }

    func testATerminalSaysItsCommandAndOnlyHowItEnded() {
        let running = ChatCard.Terminal(terminal(.running, command: "npm run dev"))
        XCTAssertEqual(running.words, "npm run dev")
        XCTAssertNil(running.end)
        let idle = ChatCard.Terminal(terminal())
        XCTAssertEqual(idle.words, "zsh")
        XCTAssertNil(idle.end)
        XCTAssertEqual(ChatCard.Terminal(terminal(command: "just fast", exit: 101)).end, .failed)
        XCTAssertEqual(ChatCard.Terminal(terminal(command: "just fast", exit: 0)).end, .exited)
    }

    func testFoldsAreKeptByNameAndForgetWhatTheyDoNotKnow() {
        var folds = CardFolds(rawValue: "subagents,gone,tasks")
        XCTAssertTrue(folds.contains(.tasks))
        XCTAssertTrue(folds.contains(.subagents))
        folds.toggle(.tasks)
        folds.toggle(.tools)
        XCTAssertEqual(folds.rawValue, "subagents,tools")
        XCTAssertEqual(CardFolds(rawValue: folds.rawValue), folds)
    }
}

/// The tool window at full width, and the terminal the card asks for.
final class WideToolsTests: XCTestCase {
    private let first = AgentKey(host: [1], agent: [1])
    private let second = AgentKey(host: [1], agent: [2])

    func testFullWidthIsEachChatsOwnAndEndsWhenTheToolsShut() {
        var place = Place(agent: first, tool: .review)
        place.toolsWide = true
        place.agent = second
        XCTAssertFalse(place.toolsWide)
        place.show(.review)
        XCTAssertFalse(place.toolsWide, "the tools open beside the chat")
        place.agent = first
        XCTAssertTrue(place.toolsWide)
        place.toolsOpen = false
        place.toolsOpen = true
        XCTAssertFalse(place.toolsWide)
    }

    func testThereIsNoFullWidthWithoutTheTools() {
        var place = Place(agent: first)
        place.toolsWide = true
        XCTAssertFalse(place.toolsWide)
    }

    func testAtFullWidthTheToolsTakeTheChatsRoomAndTheSidebarKeepsItsOwn() {
        let beside = ColumnLayout(width: 1222, sidebar: 256, inspector: 520)
        let wide = ColumnLayout(width: 1222, sidebar: 256, inspector: 520, wide: true)
        XCTAssertTrue(wide.wide)
        XCTAssertEqual(wide.sidebar, beside.sidebar)
        XCTAssertEqual(wide.inspector, 1222 - 256)
        XCTAssertFalse(ColumnLayout(width: 1222, sidebar: 256, inspector: 0, wide: true).wide)
    }

    func testATerminalOnTheCardOpensTheTerminalTabOnIt() {
        var place = Place(agent: first)
        place.show(terminal: "a2")
        XCTAssertTrue(place.toolsOpen)
        XCTAssertEqual(place.tab, .terminal)
        XCTAssertEqual(place.openingTerminal, "a2")
    }

    /// Opening a chat at full width shows its question only where the agent
    /// itself asks: one it started asks in a chat of its own.
    func testOnlyTheAgentsOwnQuestionWaitsInItsChat() {
        func row(_ state: RowState, memberAsks: Bool) -> FleetRow {
            FleetRow(
                card: FleetCard(
                    agent: first, name: "a", handle: "a", kind: .claude, provider: "claude", providerName: "Claude",
                    attention: .needsYou, state: state, exitCause: nil, branch: "main", folder: "/src", repository: nil,
                    phaseSinceMs: 0, host: "studio", hostReach: .online(.direct), place: "src", placeAndDevice: "src",
                    familyAttention: .needsYou, members: 1, descendants: 0, backgroundJobs: 0, closeHeld: false,
                    filing: .open, topLevel: true, native: false),
                secondLine: .lastSaid("Which?"), memberAsks: memberAsks)
        }
        XCTAssertTrue(row(.needsYou, memberAsks: false).waitsOnYou)
        XCTAssertFalse(row(.needsYou, memberAsks: true).waitsOnYou)
        XCTAssertFalse(row(.working, memberAsks: false).waitsOnYou)
    }
}

/// Which app the agent's folder opens in.
final class FolderAppsTests: XCTestCase {
    private let code = FolderApp(id: "com.microsoft.VSCode", name: "Visual Studio Code", url: URL(filePath: "/A/Code.app"))
    private let zed = FolderApp(id: "dev.zed.Zed", name: "Zed", url: URL(filePath: "/A/Zed.app"))

    func testTheFirstFoundIsUsedUntilOneIsPicked() {
        XCTAssertEqual(FolderApps(editors: [code, zed]).chosen, code)
        XCTAssertEqual(FolderApps(editors: [code, zed], picked: zed.id).chosen, zed)
    }

    func testAnEditorThatIsGoneGivesWayToTheFirstFound() {
        XCTAssertEqual(FolderApps(editors: [code], picked: zed.id).chosen, code)
    }

    func testFinderIsUsedWithNoEditorAndOffersNoneForFiles() {
        XCTAssertEqual(FolderApps().chosen, .finder)
        XCTAssertNil(FolderApps().editor)
        let picked = FolderApps(editors: [code], picked: FolderApp.finder.id)
        XCTAssertEqual(picked.chosen, .finder)
        XCTAssertNil(picked.editor)
        XCTAssertEqual(picked.all, [code, .finder])
    }
}

/// The review's files as its list shows them.
final class ReviewFilesTests: XCTestCase {
    private func head(_ path: String) -> ReviewRow {
        ReviewRow(
            key: "f/\(path)",
            of: .file(ReviewFileHead(
                path: path, oldPath: nil, status: .modified, added: 1, removed: 0, binary: false, language: "",
                flags: [], folded: false, changedSinceLast: false, inChange: true, comments: 0, outline: [])))
    }

    func testFilesAreUnderTheirFoldersInThePagesOrder() {
        let files = ReviewFiles(["Cargo.lock", "src/link.rs", "src/session.rs", "tests/link.rs"].map(head))
        XCTAssertEqual(files.folders.map(\.path), ["", "src", "tests"])
        XCTAssertEqual(files.folders.map { $0.files.map(\.name) }, [["Cargo.lock"], ["link.rs", "session.rs"], ["link.rs"]])
        XCTAssertEqual(files.count, 4)
        XCTAssertEqual(Set(files.folders.map(\.id)).count, 3)
    }

    @MainActor
    func testTheRowPickedStaysLitUntilThePersonScrolls() async throws {
        let following = FollowedFile()
        following.top = "f/a"
        XCTAssertEqual(following.current, "f/a")
        following.hold("f/c")
        following.moved()
        following.top = "f/b"
        XCTAssertEqual(following.current, "f/c", "a short file near the end can't reach the top")
        try await Task.sleep(for: .milliseconds(350))
        following.moved()
        XCTAssertEqual(following.current, "f/b")
    }
}
