import AmuxAppCore
import AmuxValues
import AmuxWords
import AppKit
import SwiftUI

/// Which file the page is at. Observed by the list of files alone, so the
/// page scrolling past a head redraws nothing but the list.
@MainActor
@Observable
final class FollowedFile {
    /// The file whose head stands at the top of the page, by its row's key.
    @ObservationIgnored var top: String? { didSet { light() } }
    /// The file the person went to from the list. It stays lit until they
    /// scroll: near the page's end its head can't reach the top.
    @ObservationIgnored private(set) var held: String? { didSet { settle() } }
    @ObservationIgnored private var heldSince = ContinuousClock.now
    private(set) var current: String?
    /// The file whose definitions the list shows: the current one, once the
    /// page rests. Opening and closing files on the way past them would move
    /// the list about, and cost the scroll its frames.
    private(set) var opened: String?
    @ObservationIgnored private var lastMoved = ContinuousClock.now
    @ObservationIgnored private var resting: Task<Void, Never>?
    /// The definitions around the line being read, outermost first.
    @ObservationIgnored var scope: [String] = [] { didSet { if scope != oldValue { light() } } }
    private(set) var definition: [String] = []
    @ObservationIgnored private let paced = Paced()

    func hold(_ file: String) {
        held = file
        heldSince = .now
    }

    /// The page moved. Right after a file is gone to, that is the page on
    /// its way there; later, it is the reader, by whatever they scroll with.
    func moved() {
        lastMoved = .now
        if held != nil, heldSince.duration(to: .now) > .milliseconds(300) {
            held = nil
        }
    }

    private func light() {
        paced.run { [unowned self] in settle() }
    }

    private func settle() {
        let file = held ?? top
        if current != file { current = file }
        if definition != scope { definition = scope }
        if opened == nil || held != nil {
            open()
        } else if opened != file, resting == nil {
            resting = Task { [weak self] in
                while let left = self?.untilRest, left > .zero { try? await Task.sleep(for: left) }
                guard let self, !Task.isCancelled else { return }
                resting = nil
                open()
            }
        }
    }

    private var untilRest: Duration { .milliseconds(150) - lastMoved.duration(to: .now) }

    private func open() {
        if opened != current { opened = current }
    }

    isolated deinit { resting?.cancel() }
}

/// Runs what keeps up with a scroll at once, then at most four times a
/// second: a fling passes a function every frame, and no one reads names
/// that fast.
@MainActor
final class Paced {
    private static let gap = Duration.milliseconds(250)
    private var last: ContinuousClock.Instant?
    private var waiting: Task<Void, Never>?

    /// `body` reads what is so when it runs: calls in between are one.
    func run(_ body: @escaping @MainActor () -> Void) {
        guard waiting == nil else { return }
        let since = last.map { $0.duration(to: .now) } ?? Self.gap
        guard since < Self.gap else {
            last = .now
            return body()
        }
        waiting = Task { [weak self] in
            try? await Task.sleep(for: Self.gap - since)
            guard let self, !Task.isCancelled else { return }
            waiting = nil
            last = .now
            body()
        }
    }

    isolated deinit { waiting?.cancel() }
}

/// The list beside a review: the files it changed under their folders, each
/// opening to the definitions the change touches, with a field over it that
/// finds names, definitions and changed lines. The file being read is lit
/// and lists its definitions; the others do by their arrow. Pressing one
/// asks the core to go there.
struct ReviewMapPane: View {
    let chat: ChatId
    let files: [ReviewMapFile]
    let page: ReviewPageView
    let following: FollowedFile
    @Binding var outlined: [String: Bool]
    var ground = Palette.nsContent
    /// Something in the list was gone to.
    var went: @MainActor () -> Void = {}
    @Environment(\.desk) private var desk
    @State private var cursor: String?

    static let column: CGFloat = 296

    private var searching: Bool { !page.search.words.text.trimmingCharacters(in: .whitespaces).isEmpty }

    var body: some View {
        let found = searching ? page.found : nil
        VStack(spacing: 0) {
            CoreFindField(
                field: .reviewSearch(chat), given: page.search, prompt: ChatWords.reviewSearch, hint: "⌘F",
                move: { cursor = rows(found).rows.step(from: cursor, by: $0) },
                enter: { _ in
                    let rows = rows(found).rows
                    let row = rows.first { $0.id == cursor } ?? (found == nil ? nil : rows.first(where: \.stops))
                    if let row { press(row) }
                },
                escape: { desk.act(fieldTyped(field: .reviewSearch(chat), words: AmuxAppCore.Words(text: "", files: []), rev: page.search.rev)) }
            )
            .padding(8)
            Listed(pane: self, found: found, cursor: cursor)
        }
        .onChange(of: page.search.words.text) { cursor = nil }
    }

    /// The rows, which change as files open: a view of its own, so the field
    /// over them is not made again with them.
    private struct Listed: View {
        let pane: ReviewMapPane
        let found: ReviewFound?
        let cursor: String?

        var body: some View {
            Lit(pane: pane, rows: pane.rows(found).rows, follows: found == nil, cursor: cursor)
        }
    }

    /// The rows with the file and the definition being read marked, which
    /// follow the page as it scrolls: marking one makes none of them again.
    private struct Lit: View {
        let pane: ReviewMapPane
        let rows: [DrawnRow]
        let follows: Bool
        let cursor: String?

        var body: some View {
            DrawnList(
                rows: marked, lit: follows ? pane.following.current : nil, cursor: cursor,
                ground: pane.ground, label: "Changed files",
                actions: DrawnListActions(
                    press: { row, _ in pane.press(row) },
                    twist: { row in pane.outlined[pane.path(row)] = row.open != true }))
        }

        private var marked: [DrawnRow] {
            let following = pane.following
            guard follows, let file = following.current, !following.definition.isEmpty,
                let at = rows.firstIndex(where: { $0.id == file }), rows[at].open == true
            else { return rows }
            let said = ReviewMapPane.said(following.definition)
            var rows = rows
            for index in rows[(at + 1)...].indices {
                guard rows[index].shape == .definition else { break }
                if rows[index].said == said { rows[index].strong = true }
            }
            return rows
        }
    }

    /// What a definition's row says: every one it is in, and itself.
    private static func said(_ scope: [String]) -> String { scope.joined(separator: " › ") }

    /// The rows, and where each goes: its file, and the row in it.
    private func rows(_ found: ReviewFound?) -> (rows: [DrawnRow], goes: [String: (path: String, row: String?)]) {
        found.map(Self.rows) ?? listed
    }

    /// How tall the list is with nothing searched for.
    var height: CGFloat { DrawnList.height(listed.rows) + 46 }

    private func path(_ row: DrawnRow) -> String { String(row.id.dropFirst(2)) }

    private func press(_ row: DrawnRow) {
        guard let goes = rows(searching ? page.found : nil).goes[row.id] else { return }
        following.hold("f/\(goes.path)")
        desk.act(.review(chat, .goTo(path: goes.path, row: goes.row)))
        went()
    }

    private var listed: (rows: [DrawnRow], goes: [String: (path: String, row: String?)]) {
        var rows: [DrawnRow] = []
        var goes: [String: (path: String, row: String?)] = [:]
        var folder = ""
        for file in files {
            let cut = file.path.lastIndex(of: "/")
            let here = cut.map { String(file.path[..<$0]) } ?? ""
            if here != folder {
                folder = here
                if !here.isEmpty { rows.append(.heading(here, id: "d/\(here)/\(here.count)")) }
            }
            let open = file.outline.isEmpty ? nil : outlined[file.path] ?? ("f/\(file.path)" == following.opened)
            var row = DrawnRow(
                id: "f/\(file.path)", open: open,
                name: [FoundRun(text: (file.path as NSString).lastPathComponent, lit: false)],
                changed: LinesChanged(added: file.added, removed: file.removed), comments: file.comments,
                ticked: file.read, quiet: file.read, struck: file.status == .deleted)
            row.said = Self.spoken(file)
            rows.append(row)
            goes[row.id] = (file.path, nil)
            guard open == true else { continue }
            for entry in file.outline {
                var row = DrawnRow(
                    id: "o/\(file.path)/\(entry.target)/\(entry.scope.joined())", shape: .definition, word: entry.word,
                    name: [FoundRun(text: entry.name, lit: false)],
                    changed: LinesChanged(added: entry.added, removed: entry.removed), struck: entry.gone)
                row.said = Self.said(entry.scope)
                rows.append(row)
                goes[row.id] = (file.path, entry.target)
            }
        }
        return (rows, goes)
    }

    /// What the list says of a file aloud: its path, and how it changed.
    private static func spoken(_ file: ReviewMapFile) -> String {
        var said = [
            file.path, String(localized: "\(file.added) added"), String(localized: "\(file.removed) removed"),
        ]
        if file.read { said.append("read") }
        return said.joined(separator: ", ")
    }

    static func rows(_ found: ReviewFound) -> (rows: [DrawnRow], goes: [String: (path: String, row: String?)]) {
        guard found.count > 0 || !found.files.isEmpty || !found.definitions.isEmpty else {
            return ([.note(ChatWords.reviewNothingFound)], [:])
        }
        var rows: [DrawnRow] = []
        var goes: [String: (path: String, row: String?)] = [:]
        if !found.files.isEmpty {
            rows.append(.heading(ChatWords.reviewFoundFiles))
            for file in found.files {
                let row = DrawnRow(
                    id: "f/\(file.path)", shape: .found, name: file.name, place: file.folder,
                    changed: LinesChanged(added: file.added, removed: file.removed), said: file.path)
                rows.append(row)
                goes[row.id] = (file.path, nil)
            }
        }
        if !found.definitions.isEmpty {
            rows.append(.heading(ChatWords.reviewFoundDefinitions))
            for (at, definition) in found.definitions.enumerated() {
                var row = DrawnRow(
                    id: "o/\(at)/\(definition.target)", shape: .found, word: definition.word, name: definition.name,
                    place: [FoundRun(text: definition.path, lit: false)],
                    changed: LinesChanged(added: definition.added, removed: definition.removed), struck: definition.gone)
                row.said = definition.name.map(\.text).joined()
                rows.append(row)
                goes[row.id] = (definition.path, definition.target)
            }
        }
        if !found.lines.isEmpty {
            rows.append(.heading(ChatWords.reviewFoundLines))
            for (at, line) in found.lines.enumerated() {
                if at == 0 || found.lines[at - 1].path != line.path {
                    rows.append(.heading(line.path, id: "p/\(at)/\(line.path)"))
                }
                var row = DrawnRow(id: "t/\(line.target)", shape: .text, name: line.text, number: line.added ? "+" : "\u{2212}")
                row.said = line.text.map(\.text).joined()
                rows.append(row)
                goes[row.id] = (line.path, line.target)
            }
        }
        return (rows, goes)
    }
}
