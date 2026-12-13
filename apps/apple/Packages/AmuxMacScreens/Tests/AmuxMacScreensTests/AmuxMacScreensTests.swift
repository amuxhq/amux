import AmuxFeed
@testable import AmuxMacScreens
import AmuxReview
import AmuxFixtures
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

    func testTheToolsOpenOnThePageThatListsThemNotOnAReview() {
        var place = Place(agent: AgentKey(host: [1], agent: [1]))
        place.toolsOpen.toggle()
        XCTAssertTrue(place.showsTools)
        XCTAssertEqual(place.tabs, [])
        XCTAssertNil(place.tab, "with no tab, the window lists the tools")
    }

    func testEachToolOpensInOneTabAfterTheLast() {
        let page = UUID()
        var place = Place(agent: AgentKey(host: [1], agent: [1]))
        place.show(.review)
        place.show(.browser(page))
        place.show(.file)
        XCTAssertEqual(place.tabs, [.review, .browser(page), .file])
        XCTAssertEqual(place.tab, .file)

        place.show(.review)
        XCTAssertEqual(place.tabs, [.review, .browser(page), .file], "the review has its tab already")
        XCTAssertEqual(place.tab, .review)
    }

    func testAskingForTheTerminalGivesItTheKeyboard() {
        let terminal = Tool.terminal(UUID())
        var place = Place(agent: AgentKey(host: [1], agent: [1]))
        place.show(terminal)
        XCTAssertTrue(place.showsTerminal)
        XCTAssertTrue(place.focusingTerminal)
        place.show(.review)
        XCTAssertFalse(place.showsTerminal)
        XCTAssertFalse(place.focusingTerminal, "another tool asked for before the terminal showed")
        place.select(terminal)
        XCTAssertTrue(place.focusingTerminal)
    }

    func testEveryTerminalHasATabAndEveryAgentKeepsItsOwn() {
        let (one, two) = (AgentKey(host: [1], agent: [1]), AgentKey(host: [1], agent: [2]))
        let (first, second) = (Tool.terminal(UUID()), Tool.terminal(UUID()))
        var place = Place(agent: one)
        place.show(first)
        place.show(second)
        XCTAssertEqual(place.tabs, [first, second])
        XCTAssertEqual(place.tab, second)

        place.agent = two
        place.show(.newTab)
        XCTAssertEqual(place.withTools, [one], "a new tab has nothing open in it")
        XCTAssertEqual(place.tabs(of: one), [first, second])
        place.agent = one
        XCTAssertTrue(place.showsTools)
        XCTAssertEqual(place.tab, second)

        place.agent = two
        place.forgetTools(of: one)
        XCTAssertEqual(place.withTools, [])
        place.agent = one
        XCTAssertFalse(place.showsTools)
    }

    func testEveryTabClosesAndTheLastShutsTheWindow() {
        let page = UUID()
        var place = Place(agent: AgentKey(host: [1], agent: [1]))
        for tab in [Tool.review, .file, .browser(page)] { place.show(tab) }

        place.select(.review)
        place.close(.review)
        XCTAssertEqual(place.tabs, [.file, .browser(page)])
        XCTAssertEqual(place.tab, .file, "the tab after it")
        place.close(.browser(page))
        XCTAssertEqual(place.tab, .file, "closing another leaves the one showing")
        place.show(.review)
        place.close(.review)
        XCTAssertEqual(place.tab, .file, "with none after it, the one before")

        place.close(.file)
        XCTAssertFalse(place.showsTools)
        place.toolsOpen = true
        XCTAssertNil(place.tab, "opened again, it lists the tools")
    }

    func testANewTabGivesWayToTheToolOpenedFromIt() {
        var place = Place(agent: AgentKey(host: [1], agent: [1]), tool: .review)
        place.show(.newTab)
        place.show(.newTab)
        XCTAssertEqual(place.tabs, [.review, .newTab], "one new tab at a time")
        place.show(.file)
        XCTAssertEqual(place.tabs, [.review, .file])

        place.show(.newTab)
        place.show(.review)
        XCTAssertEqual(place.tabs, [.review, .file], "a tool already open shows, and the new tab goes")
        XCTAssertEqual(place.tab, .review)

        place.show(.newTab)
        place.select(.file)
        XCTAssertEqual(place.tabs, [.review, .file, .newTab], "going to another tab leaves it")
    }

    func testTabsHugTheirTitlesThenTheWidestGiveWayFirst() {
        XCTAssertEqual(TabRow.widths([90, 120], in: 400), [90, 120], "no wider than their titles")
        XCTAssertEqual(TabRow.widths([90, 340], in: 400), [90, 200], "nor than the widest a tab goes")
        XCTAssertEqual(TabRow.widths([90, 200, 200], in: 398), [90, 150, 150], "short titles stay whole")
        XCTAssertEqual(TabRow.widths([200, 200], in: 100), [104, 104], "never narrower than a title reads at")
        XCTAssertEqual(TabRow.widths([], in: 100), [])
    }

    func testACrowdedStripScrollsNoFurtherThanTheOpenTabNeeds() {
        // Ten tabs take 1076 points; 264 show two and a bit.
        XCTAssertEqual(TabRow.offset(showing: 9, of: 10, in: 264, from: 0), 812, "the last, to the end")
        XCTAssertEqual(TabRow.offset(showing: 4, of: 10, in: 264, from: 0), 272, "its far edge comes into view")
        XCTAssertEqual(TabRow.offset(showing: 4, of: 10, in: 264, from: 300), 300, "one in view stays put")
        XCTAssertEqual(TabRow.offset(showing: 0, of: 10, in: 264, from: 812), 0)
        XCTAssertEqual(TabRow.offset(showing: 9, of: 10, in: 444, from: 812), 632, "a wider strip leaves no gap")
        XCTAssertEqual(TabRow.widths([90, 200, 200], in: 320), [104, 104, 104], "all one width once it scrolls")
    }

    func testAProviderSubagentHasToolsOnceThereIsOneToShow() {
        var place = Place(agent: AgentKey(host: [1], agent: [1]))
        XCTAssertTrue(place.offersTools(native: false, previews: false, terminals: false))
        XCTAssertFalse(place.offersTools(native: true, previews: false, terminals: false), "it has no folder to review")
        XCTAssertTrue(place.offersTools(native: true, previews: true, terminals: false))
        XCTAssertTrue(place.offersTools(native: true, previews: false, terminals: true))
        place.show(.file)
        XCTAssertTrue(place.offersTools(native: true, previews: false, terminals: false))
    }

    func testToggleSidebarReclaimsTools() {
        var place = Place(agent: AgentKey(host: [1], agent: [1]), tool: .review)
        // When sidebar is requested but hidden by narrow layout (shown == false),
        // toggling closes the tools so the sidebar comes back.
        place.toggleSidebar(shown: false)
        XCTAssertTrue(place.sidebar)
        XCTAssertFalse(place.toolsOpen)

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
        XCTAssertEqual(defaultOrder.step(1), .agent(pinnedWorking.card.agent), "down from New Agent, the first")
        XCTAssertEqual(defaultOrder.step(-1), .newAgent, "which nothing is above")
        let first = SidebarOrder(
            fleet: fleet, place: Place(agent: pinnedWorking.card.agent), searching: false,
            selected: pinnedWorking.card.agent)
        XCTAssertEqual(first.step(-1), .newAgent, "up from the first, New Agent")

        // Selected working agent stays visible so arrow keys still work.
        let selectedWorking = SidebarOrder(
            fleet: fleet, place: Place(agent: working.card.agent), searching: false, selected: working.card.agent)
        XCTAssertEqual(selectedWorking.rows.map(\.card.name), ["pinned", "worker", "idle"])
        XCTAssertEqual(selectedWorking.step(1), .agent(idle.card.agent))

        // Settled tab lists only settled heads.
        let settledOrder = SidebarOrder(
            fleet: fleet, place: Place(settled: true), searching: false, selected: nil)
        XCTAssertEqual(settledOrder.rows.map(\.card.name), ["done"])
        XCTAssertEqual(settledOrder.step(-1), .agent(settled.card.agent), "with no way to New Agent among them")
    }

    func testTheNewAgentRowSaysWhatWaitsOnOneLine() {
        XCTAssertNil(NewAgentRow.line(Draft(parts: [.text(" \n")])), "spaces are nothing written")
        let log = BlobRef(hash: [1], name: "run.log", mime: "text/plain", size: 3)
        XCTAssertEqual(
            NewAgentRow.line(Draft(parts: [.text("Read "), .attachment(.file(log)), .text("\nand say why")])),
            "Read run.log and say why")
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

    // MARK: - Devices, tilde, FileSection

    func testADeviceOutOfReachSaysWhyNothingStartsThere() {
        let mac = HostView.fixture([1], "box", place: .thisDevice)
        XCTAssertNil(HostWords.unstartable(mac))
        XCTAssertEqual(HostWords.symbol(mac), .laptop)

        let unpaired = HostView.fixture([1], "box", reach: .offline(.revoked), platform: .linux)
        XCTAssertEqual(HostWords.unstartable(unpaired), "box is unpaired. Pair it again to start agents there.")
        XCTAssertEqual(HostWords.symbol(unpaired), .server)
        XCTAssertFalse(HostWords.present(unpaired))

        let found = HostView.fixture([1], "box", place: .ready, platform: .ios, addrs: ["10.0.0.9:7"])
        XCTAssertTrue(HostWords.present(found))
        XCTAssertEqual(HostWords.symbol(found), .phone)
    }

    /// Every device list on the Mac says the same of one.
    func testTheMacSaysHowADeviceStands() {
        let now = Date()
        XCTAssertEqual(DeviceWords.status(.fixture([1], "box", place: .thisDevice), now: now), "This Mac")
        XCTAssertEqual(
            DeviceWords.status(.fixture([1], "box", reach: .offline(.revoked)), now: now), "Unpaired this Mac")
        XCTAssertEqual(DeviceWords.status(.fixture([1], "box", reach: .away), now: now), "Online, needs Pro")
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

    /// Numbers and signs are drawn glyph by glyph, apart from the code's
    /// lines, and land on the row's baseline in a context whose y runs down.
    func testReviewGutterGlyphsAreDrawnOnTheirRow() throws {
        let font = CTFontCreateUIFontForLanguage(.userFixedPitch, 12, nil)!
        let glyphs = ReviewGlyphTable(monoFont: font, codeHeight: 20, hunkHeight: 20)
        let (width, height) = (100, 60)
        func inkedRows(_ draw: (CGContext) -> Void) throws -> [Int] {
            let ctx = try XCTUnwrap(CGContext(
                data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: width,
                space: CGColorSpaceCreateDeviceGray(), bitmapInfo: CGImageAlphaInfo.none.rawValue))
            ctx.translateBy(x: 0, y: CGFloat(height))
            ctx.scaleBy(x: 1, y: -1)
            draw(ctx)
            let pixels = try XCTUnwrap(ctx.data).bindMemory(to: UInt8.self, capacity: width * height)
            return (0..<height).filter { y in (0..<width).contains { pixels[y * width + $0] > 0 } }
        }
        let white = CGColor(gray: 1, alpha: 1)
        // The second of three rows.
        let baselineY = 20 + glyphs.codeBaselineOffset
        let number = try inkedRows {
            glyphs.drawNumber(147, rightEdge: 60, baselineY: baselineY, color: white, in: $0)
        }
        let sign = try inkedRows {
            glyphs.drawGlyph(glyphs.plusGlyph, x: 60, baselineY: baselineY, color: white, in: $0)
        }
        for rows in [number, sign] {
            XCTAssertFalse(rows.isEmpty)
            XCTAssertTrue(rows.allSatisfy { (20..<40).contains($0) }, "\(rows)")
        }
    }

    func testReviewLayoutIndexIncrementalPatchHitTestAndStickyHeader() {
        func head(_ path: String, folded: Bool = false) -> ReviewRow {
            ReviewRow(
                key: "f/\(path)",
                of: .file(ReviewFileHead(
                    path: path, oldPath: nil, status: .modified, added: 3, removed: 0,
                    binary: false, language: "rust", flags: [], folded: folded,
                    changedSinceLast: false, inChange: true, comments: 0, outline: [])))
        }
        func line(_ path: String, _ n: UInt32) -> ReviewRow {
            ReviewRow(
                key: "l/\(path)/\(n)",
                of: .line(ReviewCodeLine(
                    path: path, kind: .added, oldLine: nil, newLine: n,
                    text: "let x = \(n);", runs: [], commented: false, extra: false)))
        }
        func comment(_ id: UInt8, _ path: String) -> ReviewRow {
            ReviewRow(
                key: "c/\(id)",
                of: .comment(ReviewCommentRow(
                    id: [id], path: path, text: "Check this", state: .draft,
                    at: .lines(start: 1, end: 1), changedNear: false, scope: [], snippet: [], folded: false)))
        }

        let secA = ReviewSectionSnapshot(
            path: "a.rs", rowOffset: 0, rows: [head("a.rs"), line("a.rs", 1), line("a.rs", 2), line("a.rs", 3)],
            revision: 1)
        let secB = ReviewSectionSnapshot(
            path: "b.rs", rowOffset: 4, rows: [head("b.rs"), line("b.rs", 1), comment(1, "b.rs"), line("b.rs", 2)],
            revision: 1)

        var index = ReviewLayoutIndex()
        index.sync(sections: [secA, secB], showNothingSince: false, writerAfterGlobal: nil)

        // Section A: 34 + 3*18 = 88. Section B starts at 88: 34 + 18 + 68 + 18 = 138. Total: 226 + 12 = 238.
        XCTAssertEqual(index.sections.count, 2)
        XCTAssertEqual(index.sections[0].top, 0)
        XCTAssertEqual(index.sections[0].height, 88)
        XCTAssertEqual(index.sections[1].top, 88)
        XCTAssertEqual(index.sections[1].height, 138)
        XCTAssertEqual(index.totalHeight, 238)

        // Hit-testing lines vs head vs comment.
        XCTAssertNil(index.line(atY: 10, withinSection: nil), "head is not a code line")
        XCTAssertEqual(index.line(atY: 35, withinSection: nil)?.globalIndex, 1)
        XCTAssertEqual(index.line(atY: 75, withinSection: nil)?.globalIndex, 3)
        // Inside section B: comment spans 88+52..88+120 (140..<208).
        XCTAssertNil(index.line(atY: 160, withinSection: nil), "comment is not a code line")
        XCTAssertNil(index.line(atY: 160, withinSection: 1), "drag over comment holds where it was")
        // Clamping within section A when dragging above or below.
        XCTAssertEqual(index.line(atY: 5, withinSection: 0)?.globalIndex, 1)
        XCTAssertEqual(index.line(atY: 200, withinSection: 0)?.globalIndex, 3)

        // Sticky header: none at y=0, pinned at y=40, pushed up at y=70 (88 - 34 = 54).
        XCTAssertNil(index.stickyHeader(forViewportMinY: 0))
        let stickyMid = index.stickyHeader(forViewportMinY: 40)
        XCTAssertEqual(stickyMid?.file.path, "a.rs")
        XCTAssertEqual(stickyMid?.y, 40)
        let stickyPush = index.stickyHeader(forViewportMinY: 70)
        XCTAssertEqual(stickyPush?.file.path, "a.rs")
        XCTAssertEqual(stickyPush?.y, 54)

        // Dynamic comment height reflow updates section B and totalHeight cleanly.
        XCTAssertTrue(index.setMeasuredHeight(100, forKey: "c/1", inSection: 1).changed)
        XCTAssertEqual(index.sections[1].height, 170)
        XCTAssertEqual(index.totalHeight, 270)

        // Incremental single-file fold of section A shifts section B up without touching B's revision.
        let secAFolded = ReviewSectionSnapshot(path: "a.rs", rowOffset: 0, rows: [head("a.rs", folded: true)], revision: 2)
        let secBShifted = ReviewSectionSnapshot(path: "b.rs", rowOffset: 1, rows: secB.rows, revision: 1)
        index.sync(sections: [secAFolded, secBShifted], showNothingSince: false, writerAfterGlobal: nil)
        XCTAssertEqual(index.sections[0].height, 34)
        XCTAssertEqual(index.sections[1].top, 34)
        XCTAssertEqual(index.sections[1].rowOffset, 1)
        XCTAssertEqual(index.sections[1].height, 170)
        XCTAssertEqual(index.totalHeight, 216)
    }

    func testReviewScrollAnchorFallbackAndPriorityOrder() {
        func head(_ path: String) -> ReviewRow {
            ReviewRow(
                key: "f/\(path)",
                of: .file(ReviewFileHead(
                    path: path, oldPath: nil, status: .modified, added: 5, removed: 0,
                    binary: false, language: "rust", flags: [], folded: false,
                    changedSinceLast: false, inChange: true, comments: 0, outline: [])))
        }
        func line(_ path: String, _ n: UInt32) -> ReviewRow {
            ReviewRow(
                key: "l/\(path)/\(n)",
                of: .line(ReviewCodeLine(
                    path: path, kind: .added, oldLine: nil, newLine: n,
                    text: "let x = \(n);", runs: [], commented: false, extra: false)))
        }
        func loading(_ path: String) -> ReviewRow {
            ReviewRow(key: "load/\(path)", of: .loading(path: path))
        }

        // Before batch arrival: a.rs and b.rs are both showing loading placeholders.
        var index = ReviewLayoutIndex()
        index.sync(
            sections: [
                ReviewSectionSnapshot(path: "a.rs", rowOffset: 0, rows: [head("a.rs"), loading("a.rs")], revision: 1),
                ReviewSectionSnapshot(path: "b.rs", rowOffset: 2, rows: [head("b.rs"), loading("b.rs")], revision: 1),
                ReviewSectionSnapshot(path: "c.rs", rowOffset: 4, rows: [head("c.rs"), loading("c.rs")], revision: 1),
            ],
            showNothingSince: false,
            writerAfterGlobal: nil)

        // Priority order: viewing b.rs (index 1) requests b.rs FIRST, then c.rs (lookahead), then a.rs (lookbehind).
        let priority = ReviewPriorityOrder.prioritizedPaths(
            visibleRange: 1..<2,
            sectionPaths: index.sections.map(\.path),
            toFetch: ["a.rs", "b.rs", "c.rs"])
        XCTAssertEqual(priority, ["b.rs", "c.rs", "a.rs"])

        // Reader is scrolled directly onto b.rs's loading row (y = b.top + 34 + 5).
        let loadingY = index.sections[1].top + 34 + 5
        let anchor = index.captureAnchor(atViewportMinY: loadingY)
        XCTAssertEqual(anchor?.rowKey, "load/b.rs")
        XCTAssertEqual(anchor?.fileHeadKey, "f/b.rs")

        // Now a.rs expands with 10 lines AND b.rs's loading row disappears (replaced by code lines).
        let aRows = [head("a.rs")] + (1...10).map { line("a.rs", $0) }
        let bRows = [head("b.rs")] + (1...5).map { line("b.rs", $0) }
        index.sync(
            sections: [
                ReviewSectionSnapshot(path: "a.rs", rowOffset: 0, rows: aRows, revision: 2),
                ReviewSectionSnapshot(path: "b.rs", rowOffset: aRows.count, rows: bRows, revision: 2),
                ReviewSectionSnapshot(path: "c.rs", rowOffset: aRows.count + bRows.count, rows: [head("c.rs"), loading("c.rs")], revision: 1),
            ],
            showNothingSince: false,
            writerAfterGlobal: nil)

        // Anchor falls back cleanly to b.rs's file head instead of losing the reader's place.
        let resolvedY = index.resolveAnchor(anchor!)
        XCTAssertEqual(resolvedY, index.sections[1].top)
        // Key-based lookup resolves c.rs's head to its new global row index after earlier files expanded.
        XCTAssertEqual(index.location(ofKey: "f/c.rs")?.globalIndex, aRows.count + bRows.count)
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
            place: "amux", placeAndDevice: "amux",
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
            secondLine: .blank, memberAsks: false)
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
