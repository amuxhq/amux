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

/// The tool window at full width.
final class WideToolsTests: XCTestCase {
    func testAtFullWidthTheToolsTakeTheChatsRoomAndTheSidebarKeepsItsOwn() {
        let beside = ColumnLayout(width: 1222, sidebar: 256, inspector: 520)
        let wide = ColumnLayout(width: 1222, sidebar: 256, inspector: 520, wide: true)
        XCTAssertTrue(wide.wide)
        XCTAssertEqual(wide.sidebar, beside.sidebar)
        XCTAssertEqual(wide.inspector, 1222 - 256)
        XCTAssertFalse(ColumnLayout(width: 1222, sidebar: 256, inspector: 0, wide: true).wide)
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

/// What the review's list lights while its page is read.
final class FollowedFileTests: XCTestCase {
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
