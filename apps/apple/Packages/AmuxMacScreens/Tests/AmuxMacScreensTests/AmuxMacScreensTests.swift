import AmuxFeed
@testable import AmuxMacScreens
import AmuxReview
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

    // MARK: - Tool tabs

    func testTabsHugTheirTitlesThenTheWidestGiveWayFirst() {
        XCTAssertEqual(TabRow.widths([90, 120], in: 400), [90, 120], "no wider than their titles")
        XCTAssertEqual(TabRow.widths([90, 340], in: 400), [90, 200], "nor than the widest a tab goes")
        XCTAssertEqual(TabRow.widths([90, 200, 200], in: 398), [90, 150, 150], "short titles stay whole")
        XCTAssertEqual(TabRow.widths([200, 200], in: 100), [104, 104], "never narrower than a title reads at")
        XCTAssertEqual(TabRow.widths([90, 200], in: 100), [90, 104], "nor wider than its own")
        XCTAssertEqual(TabRow.widths([], in: 100), [])
    }

    func testACrowdedStripScrollsNoFurtherThanTheOpenTabNeeds() {
        // Ten tabs take 1076 points; 264 show two and a bit.
        let ten = [CGFloat](repeating: 104, count: 10)
        XCTAssertEqual(TabRow.offset(showing: 9, of: ten, in: 264, from: 0), 812, "the last, to the end")
        XCTAssertEqual(TabRow.offset(showing: 4, of: ten, in: 264, from: 0), 272, "its far edge comes into view")
        XCTAssertEqual(TabRow.offset(showing: 4, of: ten, in: 264, from: 300), 300, "one in view stays put")
        XCTAssertEqual(TabRow.offset(showing: 0, of: ten, in: 264, from: 812), 0)
        XCTAssertEqual(TabRow.offset(showing: 9, of: ten, in: 444, from: 812), 632, "a wider strip leaves no gap")
        XCTAssertEqual(TabRow.widths([90, 200, 200], in: 300), [90, 104, 104], "each at its narrowest once it scrolls")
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

    // MARK: - Devices, tilde

    private func host(place: DevicePlace = .paired, reach: Reach = .online(.direct)) -> HostView {
        let line: DeviceLine = switch place {
        case .thisDevice: .thisDevice
        case .ready: .onAccount
        case .ignored: .notAround
        case .paired:
            switch reach {
            case .online(.local): .local
            case .online(.direct): .direct
            case .online(.relay): .relayed
            case .online(.ssh): .ssh
            case .online(.unspecified): .online
            case .away: .away
            case .offline(.revoked): .unpaired
            case .offline(.signedOut): .signedOut
            case .offline(.plain): .offline
            }
        }
        return HostView(
            hostId: [1], name: "box", place: place, line: line, fresh: false, pairedAtMs: nil, lastSeenMs: nil,
            introducedBy: nil, unpairOthers: [], reach: reach, link: 0, platform: .macos, version: nil,
            lastDialError: nil, addrs: [], signedIn: nil, current: true, providers: [])
    }

    /// Every device list on the Mac says the same of one.
    func testTheMacSaysHowADeviceStands() {
        let now = Date()
        XCTAssertEqual(DeviceWords.status(host(place: .thisDevice), now: now), "This Mac")
        XCTAssertEqual(
            DeviceWords.status(host(reach: .offline(.revoked)), now: now), "Unpaired this Mac")
        XCTAssertEqual(DeviceWords.status(host(reach: .away), now: now), "Online, needs Pro")
    }

    func testTildeAbbreviatesHomeDirectoryOnlyOnSegmentBoundaries() {
        let home = FileManager.default.homeDirectoryForCurrentUser.path
        XCTAssertEqual(tilde(home), "~")
        XCTAssertEqual(tilde(home + "/source/amux"), "~/source/amux")
        XCTAssertEqual(tilde(home + "2/other"), home + "2/other")
        XCTAssertEqual(tilde("/var/tmp"), "/var/tmp")
    }

    // MARK: - Selectable text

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
