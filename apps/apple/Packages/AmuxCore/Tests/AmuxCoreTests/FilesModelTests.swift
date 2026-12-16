import AmuxValues
import AmuxWords
import Foundation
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
        let source = FakeFilesSource.relay()
        let model = source.model()
        model.browse("")
        model.browse(source.top + "/crates/relay")
        XCTAssertEqual(try XCTUnwrap(model.folders[""]).path, source.top)
        let relay = try XCTUnwrap(model.folders[source.top + "/crates/relay"])
        XCTAssertEqual(relay.crumbs.map(\.name), ["amux", "crates", "relay"])
        XCTAssertEqual(relay.rows.map(\.name), ["src", "tests", "Cargo.toml"], "a page lists one folder, not those in it")
        XCTAssertEqual(model.isInRepository(relay.path + "/src"), true)
        XCTAssertNil(model.isInRepository("/never/listed"))
    }

    func testClosingASearchTakesItsResultsWithIt() {
        let model = FakeFilesSource.relay().model()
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
        let source = FakeFilesSource(top: "/Users/ada", repository: false, paths: ["src/amux/a.rs", "src/web/b.ts", "notes/"])
        let walk = FolderWalk(source.model())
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

/// Minimal test-local `FilesSource` for `FilesModel` and `FolderWalk` tests.
@MainActor
private final class FakeFilesSource: FilesSource {
    let top: String
    let repository: Bool
    let paths: [String]
    let home = "/Users/ada"
    var moved: (FilesDelta) -> Void = { _ in }

    init(top: String, repository: Bool, paths: [String]) {
        self.top = top
        self.repository = repository
        self.paths = paths
    }

    static func relay() -> FakeFilesSource {
        FakeFilesSource(
            top: "/Users/ada/src/amux", repository: true,
            paths: [
                "crates/relay/Cargo.toml",
                "crates/relay/src/link.rs",
                "crates/relay/tests/reconnect.rs",
            ])
    }

    func model() -> FilesModel {
        let model = FilesModel(source: self)
        moved = { [weak model] in model?.apply($0) }
        return model
    }

    private func whole(_ path: String) -> String { path.isEmpty ? top : "\(top)/\(path)" }

    private func short(_ path: String) -> String {
        path == top || path.isEmpty ? "" : path.hasPrefix(top + "/") ? String(path.dropFirst(top.count + 1)) : path
    }

    private func shown(_ path: String) -> String { path.hasPrefix(home) ? "~" + path.dropFirst(home.count) : path }

    private func entries(_ folder: String) -> [(name: String, path: String, folder: Bool)] {
        let under = folder.isEmpty ? "" : folder + "/"
        var seen: Set<String> = []
        return paths.compactMap { path -> (name: String, path: String, folder: Bool)? in
            guard path.hasPrefix(under), path != under else { return nil }
            let rest = path.dropFirst(under.count)
            let name = String(rest.prefix { $0 != "/" })
            guard seen.insert(name).inserted else { return nil }
            return (name, under + name, rest.contains("/"))
        }
        .sorted { ($0.folder ? 0 : 1, $0.name.lowercased()) < ($1.folder ? 0 : 1, $1.name.lowercased()) }
    }

    private func crumbs(_ folder: String) -> [FileCrumb] {
        var out = [FileCrumb(name: (shown(top) as NSString).lastPathComponent, path: top)]
        var at = ""
        for part in folder.split(separator: "/") {
            at += (at.isEmpty ? "" : "/") + part
            out.append(FileCrumb(name: String(part), path: whole(at)))
        }
        return out
    }

    func begin() {}
    func toggle(_ path: String) {}
    func look(_ path: String) {}
    func refresh() async {}
    func showAllFound(_ path: String) {}
    func read(_ link: FileLink, fromTop: Bool) async -> FileAnswer { .problem(.gone) }
    func save(_ path: String, to destination: URL) async -> FilesProblem? { nil }
    func stopChoosing() {}

    func browse(_ path: String) {
        let folder = short(path)
        let rows = entries(folder).map { entry in
            FolderRow(
                path: whole(entry.path), name: entry.name, depth: 0,
                of: entry.folder ? .folder(open: false) : .file(size: 1024),
                ignored: false, repository: false, changed: nil, changedInside: false)
        }
        let trail = crumbs(folder)
        moved(FilesDelta(
            folders: [
                FolderPage(
                    asked: path, path: whole(folder), name: trail.last!.name, shown: shown(whole(folder)),
                    crumbs: trail, repository: repository, rows: rows),
            ],
            marks: []))
    }

    func search(_ words: String?, from path: String?) {
        guard let words else { return }
        moved(FilesDelta(
            folders: [],
            found: FilesFound(
                words: words, files: [], filesTotal: 0, filesMore: false, lately: [], text: [], linesTotal: 0,
                linesMore: false, searching: false),
            marks: []))
    }

    func choose(_ words: String, inside: String?) {
        var choices = FolderChoices(words: words, folders: [], recent: [], loading: false)
        let typed = words.trimmingCharacters(in: .whitespaces)
        if typed.hasPrefix("~") || typed.hasPrefix("/") || (typed.isEmpty && inside != nil) {
            let wanted = (typed.isEmpty ? inside! : typed).replacingOccurrences(of: "~", with: home)
            let at = typed.isEmpty ? wanted : (wanted as NSString).deletingLastPathComponent
            let full = typed.hasSuffix("/") || typed == "~" ? (wanted as NSString).standardizingPath : at
            let start = typed.isEmpty || typed.hasSuffix("/") || typed == "~" ? "" : (wanted as NSString).lastPathComponent
            let folder = short(full)
            choices.inside = FileCrumb(name: shown(full), path: full)
            if typed.isEmpty, full != home { choices.above = (full as NSString).deletingLastPathComponent }
            choices.folders = entries(folder).filter {
                $0.folder && $0.name.lowercased().hasPrefix(start.lowercased())
            }.map { entry in
                FolderChoice(
                    path: whole(entry.path), shown: shown(whole(entry.path)),
                    name: [FoundRun(text: entry.name, lit: false)], takes: false, inRepository: false)
            }
        }
        moved(FilesDelta(folders: [], marks: [], choices: choices))
    }
}
