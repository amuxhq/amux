import AmuxFixtures
import AmuxValues
import AmuxWords
import XCTest

@testable import AmuxMacScreens

/// A look through a repository as the Mac lists it.
@MainActor
final class FilesListTests: XCTestCase {
    private func names(_ rows: [DrawnRow]) -> [String] {
        rows.map { String(repeating: "  ", count: $0.depth) + $0.name.map(\.text).joined() }
    }

    func testTheTreeSaysWhatChangedInAFolderUntilItIsOpen() throws {
        let look = StillLook.relay()
        let model = look.model()
        model.begin()
        func crates() throws -> DrawnRow {
            try XCTUnwrap(FilesRows.tree(XCTUnwrap(model.tree).rows, on: "mac").first { $0.name.first?.text == "crates" })
        }
        XCTAssertTrue(try crates().dot)
        model.toggle(look.top + "/crates")
        XCTAssertFalse(try crates().dot, "what is in it says so now")
        XCTAssertEqual(try crates().open, true)
        let rows = FilesRows.tree(try XCTUnwrap(model.tree).rows, on: "mac")
        XCTAssertEqual(
            names(Array(rows.drop { $0.name.first?.text != "crates" }.prefix(5))),
            ["crates", "  app-bridge", "  relay", "  ui-view", "  wire"])
        XCTAssertEqual(try XCTUnwrap(rows.first { $0.name.first?.text == "Cargo.lock" }).changed?.added, 12)
        XCTAssertTrue(try XCTUnwrap(rows.first { $0.name.first?.text == "target" }).quiet)
    }

    func testAFolderThatCannotBeReadSaysWhyUnderItsName() throws {
        let look = StillLook.relay()
        look.problems["docs"] = .notAllowed
        let model = look.model()
        model.begin()
        model.toggle(look.top + "/docs")
        let rows = FilesRows.tree(try XCTUnwrap(model.tree).rows, on: "box")
        let at = try XCTUnwrap(rows.firstIndex { $0.name.first?.text == "docs" })
        XCTAssertEqual(rows[at + 1].name.map(\.text), ["amux can’t read this folder on box."])
        XCTAssertEqual(rows[at + 1].depth, 1)
        XCTAssertFalse(rows[at + 1].stops)
        XCTAssertNil(FilesRows.whole(model.tree))

        look.problems[""] = .offline
        model.toggle(look.top + "/docs")
        XCTAssertEqual(FilesRows.whole(model.tree), .offline)
    }

    func testASearchListsFilesThenTheLinesInThem() throws {
        let look = StillLook.relay()
        let model = look.model()
        model.begin()
        model.search("")
        XCTAssertEqual(
            FilesRows.found(try XCTUnwrap(model.found), on: "mac").filter { $0.shape == .heading }.map(\.said),
            ["Changed by this agent", "Opened lately"])

        model.search("settled")
        let rows = FilesRows.found(try XCTUnwrap(model.found), on: "mac")
        let group = try XCTUnwrap(rows.firstIndex { $0.shape == .group })
        XCTAssertEqual(rows[group].name.map(\.text), ["link.rs"])
        XCTAssertEqual(rows[group].number, "2")
        XCTAssertEqual(rows[group + 1].number, "35")
        XCTAssertEqual(rows[group + 1].name.filter(\.lit).map(\.text), ["settled"])

        model.search("zebra")
        XCTAssertEqual(FilesRows.found(try XCTUnwrap(model.found), on: "mac").map(\.said), ["Nothing matches."])
    }

    func testTheArrowsStepOverWhatCannotBeOpened() {
        let rows: [DrawnRow] = [
            .heading("Files"), DrawnRow(id: "a"), DrawnRow(id: "b"), .note("Nothing here"), DrawnRow(id: "c"),
        ]
        XCTAssertEqual(rows.step(from: nil, by: 1), "a")
        XCTAssertEqual(rows.step(from: "b", by: 1), "c")
        XCTAssertEqual(rows.step(from: "c", by: 1), "c")
        XCTAssertEqual(rows.step(from: "a", by: -1), "a")
    }

    /// A file named in the chat takes the place of the one shown, and opens
    /// with the folders out of its way.
    func testATabShowsOneFileAtATime() {
        let tab = FilesTab(StillLook.relay().model())
        XCTAssertEqual(tab.title, "Files")
        tab.open(FileLink(path: "Cargo.toml"))
        tab.floating = true
        let reading = tab.reading
        tab.open(FileLink(path: "crates/relay/src/link.rs", line: 12))
        XCTAssertEqual(tab.title, "link.rs")
        XCTAssertFalse(tab.floating)
        XCTAssertFalse(tab.reading === reading, "with no place in it yet")
    }

    func testRecentFoldersSpanTheDevicesInReachNewestFirst() {
        func device(_ id: UInt8, _ folders: [(String, Int64)], reach: Reach = .online(.direct)) -> DevicePlaces {
            DevicePlaces(
                host: .fixture([id], "box", reach: reach),
                recent: folders.map { Directory(path: $0.0, name: $0.0, repository: nil, lastUsedMs: $0.1) })
        }
        let recent = PlacePicker.recent([
            device(1, [("/a", 10), ("/b", 30)]), device(2, [("/c", 20)]), device(3, [("/d", 40)], reach: .offline(.plain)),
        ])
        XCTAssertEqual(recent.map(\.directory.path), ["/b", "/c", "/a"])
    }
}
