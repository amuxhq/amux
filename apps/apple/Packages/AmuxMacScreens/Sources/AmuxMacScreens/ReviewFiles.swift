import AmuxReview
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
/// and lists its definitions; the others do by their arrow.
struct ReviewMapPane: View {
    let review: any ReviewPageSurface
    var ground = Palette.nsContent
    /// Something in the list was gone to.
    var went: @MainActor () -> Void = {}
    @State private var cursor: String?

    static let column: CGFloat = 296

    private var reading: ReviewReading { review.reading }

    var body: some View {
        @Bindable var reading = reading
        let found = reading.search.flatMap { $0.isEmpty ? nil : review.find($0) ?? ReviewFound.none }
        VStack(spacing: 0) {
            FindField(
                prompt: ChatWords.reviewSearch, hint: "⌘F", text: Binding($reading.search, or: ""),
                focus: $reading.searching,
                move: { cursor = rows(found).step(from: cursor, by: $0) },
                enter: { _ in
                    let rows = rows(found)
                    let row = rows.first { $0.id == cursor } ?? (found == nil ? nil : rows.first(where: \.stops))
                    if let row { press(row) }
                },
                escape: {
                    reading.search = nil
                    reading.searching = false
                    review.reading.feed.window?.makeFirstResponder(review.reading.feed)
                }
            )
            .padding(8)
            Listed(pane: self, found: found, cursor: cursor)
        }
        .onChange(of: reading.search) { cursor = nil }
    }

    /// The rows, which change as files open: a view of its own, so the field
    /// over them is not made again with them.
    private struct Listed: View {
        let pane: ReviewMapPane
        let found: ReviewFound?
        let cursor: String?

        var body: some View {
            Lit(pane: pane, rows: pane.rows(found), follows: found == nil, cursor: cursor)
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
            let reading = pane.reading
            DrawnList(
                rows: marked, lit: follows ? reading.following.current : nil, cursor: cursor,
                ground: pane.ground, label: "Changed files",
                actions: DrawnListActions(
                    press: { row, _ in pane.press(row) },
                    twist: { row in reading.outlined[pane.path(row)] = row.open != true },
                    escape: { reading.feed.window?.makeFirstResponder(reading.feed) }))
        }

        private var marked: [DrawnRow] {
            let following = pane.reading.following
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

    private func rows(_ found: ReviewFound?) -> [DrawnRow] { found.map(Self.rows) ?? files }

    /// How tall the list is with nothing searched for.
    var height: CGFloat { DrawnList.height(files) + 46 }

    private func path(_ row: DrawnRow) -> String { String(row.id.dropFirst(2)) }

    private func press(_ row: DrawnRow) {
        // A definition's and a found line's row carries the key it goes to.
        reading.feed.go(to: row.target ?? row.id)
        went()
    }

    private var files: [DrawnRow] {
        let following = reading.following
        let heads = review.sections.compactMap { section -> ReviewFileHead? in
            if case .file(let head)? = section.rows.first?.of { head } else { nil }
        }
        let items = ReviewMap.items(heads) { reading.outlined[$0.path] ?? ("f/\($0.path)" == following.opened) }
        return items.map { item in
            switch item {
            case .folder(let path): return .heading(path, id: "d/\(path)/\(path.count)")
            case .file(let file, let open):
                var row = DrawnRow(
                    id: "f/\(file.path)", open: open, name: [FoundRun(text: (file.path as NSString).lastPathComponent, lit: false)],
                    changed: LinesChanged(added: file.added, removed: file.removed), comments: file.comments,
                    ticked: file.read, quiet: file.read, struck: file.status == .deleted)
                row.said = reading.spoken(file)
                return row
            case .definition(let path, let entry):
                var row = DrawnRow(
                    id: "o/\(path)/\(entry.target)/\(entry.scope.joined())", shape: .definition, word: entry.word,
                    name: [FoundRun(text: entry.name, lit: false)],
                    changed: LinesChanged(added: entry.added, removed: entry.removed), struck: entry.gone)
                row.target = entry.target
                row.said = Self.said(entry.scope)
                return row
            }
        }
    }

    static func rows(_ found: ReviewFound) -> [DrawnRow] {
        guard found.count > 0 else { return [.note(FilesWords.nothing)] }
        var rows: [DrawnRow] = []
        if !found.files.isEmpty {
            rows.append(.heading(ChatWords.reviewFoundFiles))
            rows += found.files.map { file in
                DrawnRow(
                    id: "f/\(file.path)", shape: .found, name: file.name, place: file.folder,
                    changed: LinesChanged(added: file.added, removed: file.removed), said: file.path)
            }
        }
        if !found.definitions.isEmpty {
            rows.append(.heading(ChatWords.reviewFoundDefinitions))
            rows += found.definitions.enumerated().map { at, definition in
                var row = DrawnRow(
                    id: "o/\(at)/\(definition.target)", shape: .found, word: definition.word, name: definition.name,
                    place: [FoundRun(text: definition.path, lit: false)],
                    changed: LinesChanged(added: definition.added, removed: definition.removed), struck: definition.gone)
                row.target = definition.target
                row.said = definition.name.map(\.text).joined()
                return row
            }
        }
        if !found.lines.isEmpty {
            rows.append(.heading(ChatWords.reviewFoundLines))
            for (at, line) in found.lines.enumerated() {
                if at == 0 || found.lines[at - 1].path != line.path {
                    rows.append(.heading(line.path, id: "p/\(at)/\(line.path)"))
                }
                var row = DrawnRow(id: "t/\(line.target)", shape: .text, name: line.text, number: line.added ? "+" : "\u{2212}")
                row.target = line.target
                row.said = line.text.map(\.text).joined()
                rows.append(row)
            }
        }
        return rows
    }
}

extension ReviewFound {
    static let none = ReviewFound(files: [], definitions: [], lines: [], count: 0)
}

extension Binding where Value == String {
    /// A field over words that are nil while nothing is written.
    init(_ words: Binding<String?>, or empty: String) {
        self.init(get: { words.wrappedValue ?? empty }, set: { words.wrappedValue = $0 })
    }
}
