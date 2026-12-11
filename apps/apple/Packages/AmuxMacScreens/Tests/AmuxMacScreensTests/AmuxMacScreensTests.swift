import AmuxFeed
@testable import AmuxMacScreens
import AmuxValues
import AmuxWords
import Foundation
import XCTest

@MainActor
final class AmuxMacScreensTests: XCTestCase {
    // MARK: - ColumnLayout & MainWindowSize

    func testColumnLayoutDropsSidebarWhenWindowIsTooNarrowForTools() {
        let wide = ColumnLayout(width: 1280, sidebar: 260, inspector: 360)
        XCTAssertTrue(wide.showsSidebar)
        XCTAssertEqual(wide.sidebar, 260)
        XCTAssertEqual(wide.inspector, 360)

        let tight = ColumnLayout(
            width: ColumnLayout.centre + ColumnLayout.narrowestInspector + 10,
            sidebar: 260,
            inspector: 360)
        XCTAssertFalse(tight.showsSidebar)
        XCTAssertEqual(tight.sidebar, 0)
        XCTAssertGreaterThanOrEqual(tight.inspector, ColumnLayout.narrowestInspector)

        let noInspector = ColumnLayout(width: 720, sidebar: 260, inspector: 0)
        XCTAssertTrue(noInspector.showsSidebar)
        XCTAssertEqual(noInspector.inspector, 0)
    }

    func testMainWindowLeastSizeGrowsByInspectorWidthWhenToolsOpen() {
        let plain = MainWindowSize.least(tools: false)
        let withTools = MainWindowSize.least(tools: true)
        XCTAssertEqual(withTools.height, plain.height)
        XCTAssertEqual(withTools.width - plain.width, ColumnLayout.narrowestInspector, accuracy: 0.01)
    }

    // MARK: - Place back/forward history & panes

    func testPlaceHistorySkipsDeletedAgentsAndForgetsOnProfileSwitch() {
        let a = AgentKey(host: [1], agent: [1])
        let b = AgentKey(host: [1], agent: [2])
        let c = AgentKey(host: [1], agent: [3])
        var place = Place(agent: a)
        place.agent = b
        place.agent = c

        let live: Set<AgentKey> = [a, c]
        XCTAssertTrue(place.canGoBack(where: live.contains))
        XCTAssertFalse(place.canGoForward(where: live.contains))

        // B was deleted, so going back skips straight to A.
        place.goBack(where: live.contains)
        XCTAssertEqual(place.agent, a)
        XCTAssertTrue(place.canGoForward(where: live.contains))

        place.goForward(where: live.contains)
        XCTAssertEqual(place.agent, c)

        place.forgetHistory()
        XCTAssertFalse(place.canGoBack(where: live.contains))
        XCTAssertFalse(place.canGoForward(where: live.contains))
    }

    func testAFileOpensTheToolsAndLeavesThemAsTheyWere() {
        let a = AgentKey(host: [1], agent: [1])
        var place = Place(surface: .agents, agent: a)
        place.showFile()
        XCTAssertTrue(place.showsTools(native: false, file: true))
        XCTAssertEqual(place.shownTool(native: false, file: true), .file)
        place.closedFile()
        XCTAssertFalse(place.changes, "the file opened the tools, so closing it shuts them")

        place.showReview()
        place.showFile()
        place.closedFile()
        XCTAssertTrue(place.changes, "the review was open before the file, and still is")
        XCTAssertEqual(place.shownTool(native: false, file: false), .review)
    }

    func testATabClosedBehindAnotherLeavesThatOneShown() {
        let a = AgentKey(host: [1], agent: [1])
        var place = Place(surface: .agents, agent: a)
        place.showTerminal()
        place.showFile()
        place.closedTerminal()
        XCTAssertFalse(place.terminal)
        XCTAssertTrue(place.showsTools(native: false, file: true))
        XCTAssertEqual(place.shownTool(native: false, file: true), .file)

        place.showTerminal()
        place.closedFile()
        XCTAssertEqual(place.shownTool(native: false, file: false), .terminal)
    }

    func testAProviderSubagentShowsTheToolsForAFileAlone() {
        let place = Place(surface: .agents, agent: AgentKey(host: [1], agent: [1]), changes: true)
        XCTAssertFalse(place.showsTools(native: true, file: false))
        XCTAssertTrue(place.showsTools(native: true, file: true))
        XCTAssertEqual(place.shownTool(native: true, file: true), .file, "it has no review to show")
    }

    func testPlaceShowsChangesHidesForNativeSubagentAndToggleSidebarReclaimsTools() {
        let a = AgentKey(host: [1], agent: [1])
        var place = Place(surface: .agents, agent: a, sidebar: true, changes: true)
        XCTAssertTrue(place.showsTools(native: false, file: false))
        XCTAssertFalse(place.showsTools(native: true, file: false))

        // When sidebar is requested but hidden by narrow layout (shown == false),
        // toggling closes changes so the sidebar comes back.
        place.toggleSidebar(shown: false)
        XCTAssertTrue(place.sidebar)
        XCTAssertFalse(place.changes)

        place.toggleSidebar(shown: true)
        XCTAssertFalse(place.sidebar)
    }

    // MARK: - SidebarOrder & FleetCardFace.since

    func testSidebarOrderHidesWorkingAgentsUnlessSelectedPinnedOrWorkingShown() {
        let working = makeRow(id: 1, name: "worker", state: .working, filing: .open)
        let pinnedWorking = makeRow(id: 2, name: "pinned", state: .working, filing: .pinned)
        let idle = makeRow(id: 3, name: "idle", state: .idle, filing: .open)
        let settled = makeRow(id: 4, name: "done", state: .exited(.finished), filing: .closed)

        let fleet = FleetContent(sections: [
            FleetSection(kind: .pinned, families: 1, foldedByDefault: false, rows: [pinnedWorking]),
            FleetSection(kind: .live, families: 2, foldedByDefault: false, rows: [working, idle]),
            FleetSection(kind: .closed, families: 1, foldedByDefault: true, rows: [settled]),
        ])

        let defaultOrder = SidebarOrder(fleet: fleet, place: Place(), searching: false, selected: nil)
        XCTAssertEqual(defaultOrder.rows.map(\.card.name), ["pinned", "idle"])
        XCTAssertEqual(defaultOrder.working.map(\.card.name), ["worker"])
        XCTAssertEqual(defaultOrder.step(1), pinnedWorking.card.agent)
        XCTAssertEqual(defaultOrder.step(-1), idle.card.agent)

        // Selected working agent stays visible so arrow keys still work.
        let selectedWorking = SidebarOrder(
            fleet: fleet, place: Place(), searching: false, selected: working.card.agent)
        XCTAssertEqual(selectedWorking.rows.map(\.card.name), ["pinned", "worker", "idle"])
        XCTAssertEqual(selectedWorking.step(1), idle.card.agent)

        // Settled tab lists only settled heads.
        let settledOrder = SidebarOrder(
            fleet: fleet, place: Place(settled: true), searching: false, selected: nil)
        XCTAssertEqual(settledOrder.rows.map(\.card.name), ["done"])
    }

    func testFleetRowSinceFormatsSecondsMinutesAndHours() {
        let now = Date(timeIntervalSince1970: 10_000)
        XCTAssertEqual(FleetCardFace.since(9_979_000, at: now), "21s")
        XCTAssertEqual(FleetCardFace.since(9_760_000, at: now), "4m")
        XCTAssertEqual(FleetCardFace.since(2_800_000, at: now), "2h")
        // Future timestamps clamp to 0s rather than printing negative ages.
        XCTAssertEqual(FleetCardFace.since(10_500_000, at: now), "0s")
    }

    // MARK: - PatchText & StepTail & ExploreVerb

    func testPatchTextSplitsIndentExpandingTabsAndDropsRunPrefix() {
        let split = PatchText.split("\t  let x = 1")
        XCTAssertEqual(split.indent, String(repeating: "\u{00A0}", count: 6))
        XCTAssertEqual(split.code, "let x = 1")

        let runs = [
            CodeRun(text: "    ", kind: .plain),
            CodeRun(text: "fn", kind: .keyword),
            CodeRun(text: " main()", kind: .plain),
        ]
        XCTAssertEqual(
            PatchText.dropping(4, from: runs),
            [CodeRun(text: "fn", kind: .keyword), CodeRun(text: " main()", kind: .plain)])
        XCTAssertEqual(
            PatchText.dropping(5, from: runs),
            [CodeRun(text: "n", kind: .keyword), CodeRun(text: " main()", kind: .plain)])
    }

    func testStepTailAndExploreVerbHelpers() {
        XCTAssertEqual(StepTail(lines: ["a", "b"], total: 10, trimmed: true).earlier, 8)
        XCTAssertEqual(StepTail(lines: ["a", "b"], total: 1, trimmed: false).earlier, 0)
        XCTAssertEqual(ExploreVerb.read.symbol, .fileText)
        XCTAssertEqual(ExploreVerb.search.symbol, .search)
        XCTAssertEqual(ExploreVerb.list.symbol, .folder)
        XCTAssertEqual(ExploreVerb.fetch.symbol, .globe)
        XCTAssertEqual(ExploreVerb.webSearch.symbol, .globe)
    }

    // MARK: - HostWords, tilde, FileSection

    func testHostWordsReachOnlineAndSymbols() {
        let local = makeHost(local: true, reach: .online(.direct), group: .thisDevice, platform: .macos)
        XCTAssertTrue(HostWords.online(local))
        XCTAssertEqual(HostWords.reach(local), "This Mac")
        XCTAssertEqual(HostWords.symbol(local), .laptop)

        let linuxRevoked = makeHost(local: false, reach: .offline(.revoked), group: .offline, platform: .linux)
        XCTAssertFalse(HostWords.online(linuxRevoked))
        XCTAssertEqual(HostWords.reach(linuxRevoked), "Unpaired · pair again to reconnect")
        XCTAssertEqual(HostWords.symbol(linuxRevoked), .server)

        let phoneAway = makeHost(local: false, reach: .away, group: .away, platform: .ios)
        XCTAssertFalse(HostWords.online(phoneAway))
        XCTAssertEqual(HostWords.reach(phoneAway), "Online · needs Pro")
        XCTAssertEqual(HostWords.symbol(phoneAway), .phone)
    }

    func testTildeAbbreviatesHomeDirectoryOnlyOnSegmentBoundaries() {
        let home = FileManager.default.homeDirectoryForCurrentUser.path
        XCTAssertEqual(tilde(home), "~")
        XCTAssertEqual(tilde(home + "/source/amux"), "~/source/amux")
        XCTAssertEqual(tilde(home + "2/other"), home + "2/other")
        XCTAssertEqual(tilde("/var/tmp"), "/var/tmp")
    }

    func testFileSectionGroupsRowsByFileHeaderAndComputesRange() {
        let fileA = ReviewRow(
            key: "f/a.rs",
            of: .file(ReviewFileHead(
                path: "a.rs",
                oldPath: nil,
                status: .modified,
                added: 1,
                removed: 0,
                binary: false,
                language: "rust",
                flags: [],
                folded: false,
                changedSinceLast: false,
                inChange: true,
                comments: 0,
                outline: [])))
        let hunkA = ReviewRow(
            key: "h/a.rs/1",
            of: .hunk(ReviewHunkHead(path: "a.rs", oldCommit: "main", oldStart: 1, newStart: 1, scope: [])))
        let fileB = ReviewRow(
            key: "f/b.rs",
            of: .file(ReviewFileHead(
                path: "b.rs",
                oldPath: nil,
                status: .added,
                added: 2,
                removed: 0,
                binary: false,
                language: "rust",
                flags: [],
                folded: false,
                changedSinceLast: false,
                inChange: true,
                comments: 0,
                outline: [])))

        let rows = [fileA, hunkA, fileB]
        let sections = FileSection.of(rows)
        XCTAssertEqual(sections.count, 2)
        XCTAssertEqual(sections[0].head, 0)
        XCTAssertEqual(sections[0].rows.map(\.id), ["h/a.rs/1"])
        XCTAssertEqual(sections[1].head, 2)
        XCTAssertTrue(sections[1].rows.isEmpty)
        XCTAssertEqual(FileSection.range(of: 1, in: rows), 0..<2)
        XCTAssertEqual(FileSection.range(of: 2, in: rows), 2..<3)
    }

    // MARK: - Fixtures

    private func makeRow(id: UInt8, name: String, state: RowState, filing: Filing) -> FleetRow {
        let attention: Attention = switch state {
        case .needsYou: .needsYou
        case .working: .working
        case .starting: .starting
        case .idle: .idle
        case .exited: .exited
        default: .idle
        }
        let card = FleetCard(
            agent: AgentKey(host: [1], agent: [id]),
            name: name,
            handle: name,
            kind: .claude,
            provider: "claude",
            providerName: "Claude",
            attention: attention,
            state: state,
            exitCause: nil,
            branch: "main",
            folder: "/src/amux",
            repository: nil,
            phaseSinceMs: 1_000,
            host: "desk",
            hostReach: .online(.direct),
            children: 0,
            familyAttention: attention,
            members: 1,
            descendants: 0,
            backgroundJobs: 0,
            closeHeld: false,
            filing: filing,
            topLevel: true,
            native: false)
        return FleetRow(
            card: card,
            depth: 0,
            expanded: false,
            secondLine: .blank,
            loud: nil)
    }

    private func makeHost(local: Bool, reach: Reach, group: HostGroup, platform: Platform) -> HostView {
        HostView(
            hostId: [1],
            name: "box",
            local: local,
            trusted: true,
            candidate: false,
            reach: reach,
            group: group,
            link: 0,
            platform: platform,
            version: "0.10.0",
            lastDialError: nil,
            addrs: [],
            through: nil,
            relayOnly: false,
            pairingOpen: false,
            signedIn: true,
            current: true,
            providers: [])
    }

    @MainActor
    func testSelectableTextViewPreservesSelectionAcrossAppendFailAndRollingTail() {
        let tv = MacSelectableTextView()
        let grey = NSColor.secondaryLabelColor
        let red = NSColor.systemRed

        // Multi-span update (e.g. code highlighting where char 0 stays plain) must not be skipped.
        let plain = NSAttributedString(string: "  let x = 1", attributes: [.foregroundColor: grey])
        tv.setAttributedText(plain)
        let coloured = NSMutableAttributedString(string: "  let x = 1", attributes: [.foregroundColor: grey])
        coloured.addAttribute(.foregroundColor, value: red, range: NSRange(location: 2, length: 3))
        tv.setAttributedText(coloured)
        XCTAssertEqual(tv.storage.attribute(.foregroundColor, at: 2, effectiveRange: nil) as? NSColor, red)

        // Running command with selection: append + failure color change re-tints existing text and keeps selection.
        tv.setAttributedText(NSAttributedString(string: "line1\nline2", attributes: [.foregroundColor: grey]))
        tv.setSelectedRange(NSRange(location: 6, length: 5)) // "line2"
        tv.setAttributedText(
            NSAttributedString(string: "line1\nline2\nerr", attributes: [.foregroundColor: red]),
            preservingSelection: true)
        XCTAssertEqual(tv.selectedRange(), NSRange(location: 6, length: 5))
        XCTAssertEqual(tv.storage.attribute(.foregroundColor, at: 0, effectiveRange: nil) as? NSColor, red)

        // Rolling tail drops "line1\n": selection shifts up onto "line2".
        tv.setAttributedText(
            NSAttributedString(string: "line2\nerr\nline4", attributes: [.foregroundColor: red]),
            preservingSelection: true)
        XCTAssertEqual(tv.selectedRange(), NSRange(location: 0, length: 5))

        // Rolling tail drops the selected line "line2\n": selection clears instead of highlighting wrong text.
        tv.setAttributedText(
            NSAttributedString(string: "err\nline4\nline5", attributes: [.foregroundColor: red]),
            preservingSelection: true)
        XCTAssertEqual(tv.selectedRange().length, 0)
    }
}
