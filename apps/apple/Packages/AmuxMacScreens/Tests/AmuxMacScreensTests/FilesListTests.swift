import AmuxValues
import AmuxWords
import XCTest

@testable import AmuxMacScreens

/// The rows the Mac draws a device's folders in.
@MainActor
final class FilesListTests: XCTestCase {
    private func row(
        _ path: String, depth: UInt32 = 0, _ of: FolderRowOf, changed: LinesChanged? = nil,
        changedInside: Bool = false, ignored: Bool = false
    ) -> FolderRow {
        FolderRow(
            path: path, name: (path as NSString).lastPathComponent, depth: depth, of: of, ignored: ignored,
            repository: false, changed: changed, changedInside: changedInside)
    }

    func testAFolderIsMarkedAsHoldingAChangeOnlyWhileItIsClosed() throws {
        func crates(open: Bool) throws -> DrawnRow {
            let rows = FilesRows.tree([row("crates", .folder(open: open), changedInside: true)], on: "mac")
            return try XCTUnwrap(rows.first)
        }
        XCTAssertTrue(try crates(open: false).dot)
        XCTAssertFalse(try crates(open: true).dot, "what is in it says so now")
        XCTAssertEqual(try crates(open: true).open, true)

        let rows = FilesRows.tree(
            [
                row("Cargo.lock", .file(size: 10), changed: LinesChanged(added: 12, removed: 3)),
                row("target", .folder(open: false), ignored: true),
            ], on: "mac")
        XCTAssertEqual(rows[0].changed?.added, 12)
        XCTAssertEqual(rows[0].said, "Cargo.lock, 12 added, 3 removed")
        XCTAssertTrue(rows[1].quiet)
    }

    func testAFolderThatCannotBeReadSaysWhyUnderItsName() {
        let tree = [row("docs", .folder(open: true)), row("docs", depth: 1, .problem(problem: .notAllowed))]
        let rows = FilesRows.tree(tree, on: "box")
        XCTAssertEqual(rows[1].name.map(\.text), ["amux can’t read this folder on box."])
        XCTAssertEqual(rows[1].depth, 1)
        XCTAssertFalse(rows[1].stops)
        XCTAssertNil(FilesRows.whole(tree))
        XCTAssertEqual(FilesRows.whole([row("", .problem(problem: .offline))]), .offline)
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
}
