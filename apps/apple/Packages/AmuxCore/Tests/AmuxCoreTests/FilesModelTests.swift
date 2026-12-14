import AmuxFixtures
import AmuxValues
import AmuxWords
import XCTest

/// A look through a device's files as a screen holds it, and a folder
/// chosen on one.
@MainActor
final class FilesModelTests: XCTestCase {
    func testTheFolderALookStartsAtIsListedOnceHoweverOftenItIsShown() {
        final class Counted: FilesSource {
            var begun = 0
            func begin() { begun += 1 }
            func toggle(_ path: String) {}
            func look(_ path: String) {}
            func browse(_ path: String) {}
            func refresh() async {}
            func search(_ words: String?, from path: String?) {}
            func showAllFound(_ path: String) {}
            func read(_ link: FileLink, fromTop: Bool) async -> FileAnswer { .problem(.gone) }
            func save(_ path: String, to destination: URL) async -> FilesProblem? { nil }
            func choose(_ words: String, inside: String?) {}
            func stopChoosing() {}
        }
        let source = Counted()
        let model = FilesModel(source: source)
        model.begin()
        model.begin()
        XCTAssertEqual(source.begun, 1)
    }

    func testPagesOfFoldersAreKeptByThePathEachWasAskedForAs() throws {
        let look = StillLook.relay()
        let model = look.model()
        model.browse("")
        model.browse(look.top + "/crates/relay")
        XCTAssertEqual(try XCTUnwrap(model.folders[""]).path, look.top)
        let relay = try XCTUnwrap(model.folders[look.top + "/crates/relay"])
        XCTAssertEqual(relay.crumbs.map(\.name), ["amux", "crates", "relay"])
        XCTAssertEqual(relay.rows.map(\.name), ["src", "tests", "Cargo.toml"], "a page lists one folder, not those in it")
        XCTAssertEqual(model.isInRepository(relay.path + "/src"), true)
        XCTAssertNil(model.isInRepository("/never/listed"))
    }

    func testClosingASearchTakesItsResultsWithIt() {
        let model = StillLook.relay().model()
        model.search("link")
        XCTAssertEqual(model.found?.words, "link")
        model.search(nil)
        XCTAssertNil(model.found)
    }

    /// A device out of reach takes nothing off the page it was read from.
    func testAFileThatCannotBeReadAgainStaysAsItWas() async {
        var answers: [FileAnswer] = [
            .page(FilePage(
                path: "/a/b.rs", name: "b.rs", place: "b.rs", crumbs: [], size: 4, cut: false, scopes: [],
                body: .text(text: "one\n"))),
            .problem(.gone),
        ]
        let file = OpenFile(FileLink(path: "b.rs")) { _ in answers.removeFirst() }
        await file.read()
        XCTAssertNil(file.problem)
        await file.read()
        XCTAssertEqual(file.problem, .gone)
        XCTAssertEqual(file.lines, "one\n")
    }

    func testLinesTakenOutAreMarkedOnTheLineAfterThem() {
        let marks = FileMarks(
            path: "a.rs", changed: nil, lines: [MarkedLines(start: 3, count: 2, removed: 0), MarkedLines(start: 9, count: 0, removed: 4)])
        XCTAssertEqual((1...10).map(marks.mark(line:)), [nil, nil, .changed, .changed, nil, nil, nil, nil, .removedBefore, nil])
    }

    /// Walking starts at home, with the way back up to the folders used;
    /// once a path is typed, folders opened go on from it.
    func testAFolderIsFoundByWalkingOrByTypingItsPath() throws {
        let look = StillLook(top: "/Users/ada", repository: false, paths: ["src/amux/a.rs", "src/web/b.ts", "notes/"])
        let walk = FolderWalk(look.model())
        walk.begin()
        XCTAssertNil(walk.choices?.inside)
        walk.browse()
        XCTAssertEqual(walk.choices?.inside?.name, "~")
        XCTAssertEqual(walk.choices?.folders.map(\.plainName), ["notes", "src"])
        walk.open(try XCTUnwrap(walk.choices?.folders.last))
        XCTAssertEqual(walk.inside, "/Users/ada/src")
        XCTAssertEqual(walk.choices?.folders.map(\.plainName), ["amux", "web"])
        walk.up()
        XCTAssertEqual(walk.inside, "/Users/ada")

        walk.words = "~/src/"
        walk.open(try XCTUnwrap(walk.choices?.folders.first))
        XCTAssertEqual(walk.words, "~/src/amux/")
        walk.end()
        XCTAssertNil(walk.choices)
    }

    func testOneCodeSizeIsSteppedWithinWhatReads() {
        XCTAssertEqual(CodeSize.stepped(13, .larger), 14)
        XCTAssertEqual(CodeSize.stepped(13.4, .smaller), 13, "onto whole points after two fingers set it")
        XCTAssertEqual(CodeSize.stepped(CodeSize.range.upperBound, .larger), CodeSize.range.upperBound)
        XCTAssertEqual(CodeSize.stepped(20, .reset), CodeSize.usual)
    }
}
