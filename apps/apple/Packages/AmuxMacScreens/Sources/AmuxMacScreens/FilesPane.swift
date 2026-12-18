import AmuxAppCore
import AmuxMirror
import AmuxReview
import AmuxValues
import AmuxWords
import AppKit
import SwiftUI

/// Files on a device as the core has them: an agent's folders, with the
/// file the core opened beside them, a file in a tab of its own, or a
/// device's own folders. With no file the folders fill the pane; with one
/// they stand beside it where there is room, and float over it where there
/// is not.
public struct FilesPane: View {
    let of: FilesOf
    let files: FilesMirror
    /// A file in a tab of its own, by its id; none for the folders with the
    /// file beside them.
    let alone: UInt64?
    /// The device the files are on, as it is called.
    let device: String
    /// Back to what the files were looked through from.
    var back: DeskOffer?
    /// Searches the folders, where that is offered.
    var find: DeskOffer?
    /// Where the core wants the keys: the folders show when it asks for
    /// them in their search.
    var keysWanted: KeysWanted?
    @Environment(\.desk) private var desk
    /// The folders have a column of their own wherever there is room: the
    /// person's choice, the same in every tab.
    @AppStorage("filesColumn") private var column = true
    @State private var floating = false
    @State private var roomy = false
    /// What is at the top of the file, for the bar.
    @State private var scope: [String] = []
    @AppStorage(CodeSize.key) private var size = CodeSize.usual

    private static let room: CGFloat = 760
    private static let columnWidth: CGFloat = 262

    public init(
        of: FilesOf, files: FilesMirror, alone: UInt64? = nil, device: String, back: DeskOffer? = nil,
        find: DeskOffer? = nil, keysWanted: KeysWanted? = nil
    ) {
        self.of = of
        self.files = files
        self.alone = alone
        self.device = device
        self.back = back
        self.find = find
        self.keysWanted = keysWanted
    }

    private var file: FileView? {
        let open = files.parts.open
        guard let alone else { return open.first }
        return open.first { $0.id == alone }
    }

    public var body: some View {
        let file = file
        VStack(spacing: 0) {
            WindowBar(leading: back == nil ? 12 : 8) { bar(file) }
            if let file {
                if file.cut, case .lines = file.shows { strip(Self.cut(file.size)) }
                if let problem = file.notAgain {
                    strip(FilesWords.notReadAgain(problem, on: device), ink: Palette.failure)
                }
            }
            ForEach(files.parts.failed, id: \.id) { failed in
                strip(FilesWords.problem(failed.why, on: device, folder: false), ink: Palette.failure, putAway: failed.putAway)
            }
            HStack(spacing: 0) {
                if let file {
                    FileBody(of: of, file: file, device: device, size: CGFloat(CodeSize.clamped(size)), scope: $scope)
                        .id(file.id)
                        .frame(maxWidth: .infinity, maxHeight: .infinity)
                        .overlay(alignment: .topTrailing) {
                            if floating, !roomy, alone == nil {
                                FloatingList(height: .infinity, close: { floating = false }) { folders(Palette.nsCard) }
                            }
                        }
                    if column, roomy, alone == nil {
                        Rectangle().fill(Palette.line).frame(width: 1)
                        folders(Palette.nsContent).frame(width: Self.columnWidth - 1)
                    }
                } else {
                    folders(Palette.nsContent)
                }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
        }
        .background(Palette.content)
        .onGeometryChange(for: Bool.self) { $0.size.width >= Self.room } action: { now in
            roomy = now
            if now { floating = false }
        }
        .onChange(of: keysWanted?.asked, initial: true) {
            guard keysWanted?.target == .field(.findFiles(of, .in(.tree))) else { return }
            showFolders()
        }
    }

    private func folders(_ ground: NSColor) -> some View {
        FoldersList(of: of, files: files, device: device, lit: file?.path, find: find, ground: ground)
    }

    private func showFolders() {
        if roomy { column = true } else { floating = true }
    }

    private func strip(_ words: String, ink: Color = Palette.textSecondary, putAway: Offer? = nil) -> some View {
        HStack(spacing: 6) {
            Text(words)
                .font(.ui(.meta))
                .foregroundStyle(ink)
                .frame(maxWidth: .infinity, alignment: .leading)
            if let putAway {
                ActButton(putAway) { Icon(.x, size: 12, optical: false).frame(width: 18, height: 18) }
                    .buttonStyle(HoverButtonStyle(radius: Radius.tag))
                    .help("Dismiss")
            }
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 8)
        .overlay(alignment: .bottom) { Rectangle().fill(Palette.line).frame(height: 1) }
    }

    /// Said over a file too long to read whole.
    static func cut(_ size: UInt64) -> String {
        String(localized: "Only the start of this \(bytes(size)) file is shown.")
    }

    static func bytes(_ size: UInt64) -> String {
        ByteCountFormatter.string(fromByteCount: Int64(clamping: size), countStyle: .file)
    }

    // MARK: - The bar

    @ViewBuilder private func bar(_ file: FileView?) -> some View {
        if let back {
            DeskButton(back) { Icon(.arrowLeft, size: 15, optical: false).frame(width: 28, height: 26) }
                .buttonStyle(HoverButtonStyle())
                .help("Back to \(device)")
        }
        if let file {
            CrumbPath(crumbs: file.crumbs.isEmpty ? [FileCrumb(name: file.name, path: file.path)] : file.crumbs, scope: scope) {
                desk.act(.files(of, .folder($0)))
                showFolders()
            }
            if let changed = file.changed, changed.isCounted, file.showChange.shown {
                Button {
                    desk.press(file.showChange)
                } label: {
                    Counts(changed: changed).padding(.horizontal, 6).frame(height: 24).contentShape(Rectangle())
                }
                .buttonStyle(HoverButtonStyle(radius: Radius.tag))
                .disabled(file.showChange.ready == nil)
                .help(file.showChange.why.map(ChatWords.why) ?? FilesWords.showInReview)
                .accessibilityLabel(FilesWords.showInReview)
            }
            Spacer(minLength: 6)
            if file.reading { ProgressView().controlSize(.mini) }
            if file.turn.shown {
                let source: Bool = if case .lines = file.shows { true } else { false }
                BarButton(
                    symbol: .code, help: source ? FilesWords.showReading : FilesWords.showSource, active: source, size: 15
                ) { desk.press(file.turn) }
            }
            if file.find.shown {
                BarButton(
                    symbol: .search, help: file.find.why.map(ChatWords.why) ?? String(localized: "Find in file"), size: 15,
                    disabled: file.find.ready == nil
                ) { desk.press(file.find) }
            }
            refresh
            take(file)
            if alone == nil {
                let shown = roomy ? column : floating
                BarButton(symbol: .list, help: shown ? "Hide the folders" : "Show the folders", active: shown, size: 15) {
                    if roomy { column.toggle() } else { floating.toggle() }
                }
            }
        } else {
            let folder = files.parts.folders.first
            Text(folder?.name ?? "")
                .font(.ui(.body, weight: .medium))
                .lineLimit(1)
                .help(folder?.shown ?? "")
            Spacer(minLength: 6)
            if let folder {
                ActButton(FilesWords.newAgentHere, folder.newAgent).buttonStyle(PillButtonStyle(small: true))
            }
            refresh
        }
    }

    private var refresh: some View {
        let refresh = files.parts.refresh
        return BarButton(symbol: .refreshCw, help: FilesWords.refresh, size: 14, disabled: refresh.going) {
            desk.press(refresh.press)
        }
    }

    /// Opens the file where it is, shows it there, brings a copy of it
    /// here, or hands it to be shared.
    @ViewBuilder private func take(_ file: FileView) -> some View {
        if let edit = file.edit.ready {
            BarButton(symbol: .externalLink, help: "Open in editor", size: 15) { desk.act(edit) }
        } else if let reveal = file.reveal.ready {
            BarButton(symbol: .folder, help: "Show in Finder", size: 15) { desk.act(reveal) }
        }
        if file.save.shown {
            BarButton(
                symbol: .arrowDownToLine, help: file.save.why.map(ChatWords.why) ?? "Save a copy…", size: 15,
                disabled: file.save.ready == nil
            ) { desk.press(file.save) }
        }
        if file.share.shown {
            BarButton(
                symbol: .share, help: file.share.why.map(ChatWords.why) ?? "Share…", size: 15,
                disabled: file.share.ready == nil
            ) { desk.press(file.share) }
        }
    }
}

/// Where a file is, each folder a way to what else is there. The folders
/// furthest from the file give way first, then the place in it.
struct CrumbPath: View {
    let crumbs: [FileCrumb]
    /// The definitions at the top of what is read.
    let scope: [String]
    let open: @MainActor (String) -> Void

    var body: some View {
        CrumbLayout(folders: max(0, crumbs.count - 1)) {
            Text("…").foregroundStyle(Palette.textTertiary).accessibilityHidden(true)
            ForEach(Array(crumbs.dropLast().enumerated()), id: \.offset) { _, crumb in
                HStack(spacing: CrumbLayout.gap) {
                    Button { open(crumb.path) } label: { Text(crumb.name).fixedSize() }.buttonStyle(CrumbStyle())
                    Text("/").foregroundStyle(Palette.textQuaternary)
                }
            }
            Text(crumbs.last?.name ?? "").fontWeight(.medium).truncationMode(.middle)
            Text(scope.isEmpty ? "" : "› " + scope.joined(separator: " › "))
                .foregroundStyle(Palette.textSecondary)
        }
        .lineLimit(1)
        .font(.ui(.body))
        .help(crumbs.last?.path ?? "")
    }

    private struct CrumbStyle: ButtonStyle {
        @State private var hovering = false

        func makeBody(configuration: Configuration) -> some View {
            configuration.label
                .foregroundStyle(hovering ? Palette.text : Palette.textSecondary)
                .contentShape(Rectangle())
                .onHover { hovering = $0 }
        }
    }
}

/// Lays a path out in one row: an ellipsis, its folders, its name and the
/// place in it. Each part is measured once, however little room there is,
/// since the place changes with every function scrolled past.
private struct CrumbLayout: Layout {
    static let gap: CGFloat = 5
    let folders: Int

    /// The folders dropped, and how wide the name and the place are.
    private func fit(_ widths: [CGFloat], in room: CGFloat) -> (dropped: Int, name: CGFloat, place: CGFloat) {
        let name = widths[folders + 1]
        let place = widths[folders + 2] > 0 ? widths[folders + 2] + Self.gap : 0
        var path = widths[1..<folders + 1].reduce(name) { $0 + $1 + Self.gap }
        var dropped = 0
        while dropped < folders, path + (dropped > 0 ? widths[0] + Self.gap : 0) + place > room {
            dropped += 1
            path -= widths[dropped] + Self.gap
        }
        let left = room - path - (dropped > 0 ? widths[0] + Self.gap : 0)
        guard left < place else { return (dropped, name, max(0, place - Self.gap)) }
        // A few letters of the place say nothing.
        return (dropped, min(name, name + left), left - Self.gap > 48 ? left - Self.gap : 0)
    }

    private func widths(_ subviews: Subviews) -> [CGFloat] { subviews.map { $0.sizeThatFits(.unspecified).width } }

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let widths = widths(subviews)
        let room = proposal.width ?? .infinity
        let fit = fit(widths, in: room)
        let parts = (fit.dropped > 0 ? [widths[0]] : []) + widths[(1 + fit.dropped)..<(folders + 1)]
            + [max(0, fit.name)] + (fit.place > 0 ? [fit.place] : [])
        return CGSize(
            width: min(room, parts.reduce(0, +) + Self.gap * CGFloat(parts.count - 1)),
            height: subviews.map { $0.sizeThatFits(.unspecified).height }.max() ?? 0)
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        let widths = widths(subviews)
        let fit = fit(widths, in: bounds.width + 0.5)
        var x = bounds.minX
        for (at, subview) in subviews.enumerated() {
            let shown =
                switch at {
                case 0: fit.dropped > 0
                case 1..<folders + 1: at > fit.dropped
                case folders + 1: true
                default: fit.place > 0
                }
            let width = at == folders + 1 ? max(0, fit.name) : at == folders + 2 ? fit.place : widths[at]
            // What does not fit is out of sight rather than out of the path,
            // which a screen reader still reads whole.
            subview.place(
                at: CGPoint(x: shown ? x : bounds.minX - 10_000, y: bounds.midY), anchor: .leading,
                proposal: ProposedViewSize(width: width, height: nil))
            if shown { x += width + Self.gap }
        }
    }
}

// MARK: - The folders

/// The folders with a search over them, which finds files by name and the
/// lines in them.
struct FoldersList: View {
    let of: FilesOf
    let files: FilesMirror
    let device: String
    /// The file open beside the list.
    let lit: String?
    /// Opens the search, where that is offered and it is not open.
    let find: DeskOffer?
    var ground = Palette.nsContent
    @Environment(\.desk) private var desk
    @State private var cursor: String?

    private var search: FindView? { files.parts.finds.first { $0.at == .in(.tree) } }
    private var repository: Bool { files.parts.folders.first?.repository ?? false }

    var body: some View {
        let search = search
        let found = search.flatMap { $0.words.words.text.isEmpty ? nil : $0.found }
        let rows = found.map { FilesRows.found($0, on: device) } ?? tree
        VStack(spacing: 0) {
            field(search, rows: rows, found: found != nil).padding(8)
            if found == nil, let problem = FilesRows.whole(files.rows[.tree] ?? []) {
                FilesProblemNote(problem: problem, device: device, folder: true) {
                    desk.press(files.parts.refresh.press)
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
            } else {
                DrawnList(
                    rows: rows, lit: lit.map { "e/\($0)" }, cursor: cursor, ground: ground,
                    actions: DrawnListActions(press: press, menu: menu))
            }
        }
        .onChange(of: search?.words.words.text) { cursor = nil }
    }

    @ViewBuilder private func field(_ search: FindView?, rows: [DrawnRow], found: Bool) -> some View {
        if let search {
            CoreFindField(
                field: .findFiles(of, .in(.tree)), given: search.words, prompt: FilesWords.search(repository: repository),
                hint: "⌘F",
                move: { cursor = rows.step(from: cursor, by: $0) },
                enter: { held in
                    let row = rows.first { $0.id == cursor } ?? (found ? rows.first(where: \.stops) : nil)
                    if let row { press(row, aside: held.contains(.command)) }
                },
                escape: { desk.press(search.close) })
        } else if let find, find.shown {
            DeskButton(find) {
                HStack(spacing: 8) {
                    Icon(.search, size: 14).foregroundStyle(Palette.textTertiary)
                    Text(FilesWords.search(repository: repository)).foregroundStyle(Palette.textTertiary)
                    Spacer(minLength: 0)
                    Text("⌘F").font(.ui(.caption)).foregroundStyle(Palette.textTertiary)
                }
                .font(.ui(.body))
                .padding(.horizontal, 10)
                .frame(height: 30)
                .background(RoundedRectangle(cornerRadius: Radius.control, style: .continuous).fill(Palette.hover))
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
        }
    }

    private var tree: [DrawnRow] {
        guard let rows = files.rows[.tree] else { return [.note(FilesWords.loading, busy: true)] }
        return FilesRows.tree(rows, on: device)
    }

    private func press(_ row: DrawnRow, aside: Bool) {
        guard let path = row.target else { return }
        if row.id.hasPrefix("m/"), let search {
            desk.act(.files(of, .find(search.at, .whole(path))))
        } else if row.open != nil {
            desk.act(.files(of, .toggle(path)))
        } else if row.icon == .folder {
            desk.act(.files(of, .folder(path)))
        } else {
            let line = row.shape == .text ? row.number.flatMap { UInt32($0) } : nil
            desk.act(.files(of, .open(link: FileLink(path: path, line: line, lastLine: nil), aside: aside)))
        }
    }

    private func menu(_ row: DrawnRow) -> NSMenu? {
        guard let path = row.target, !row.id.hasPrefix("m/") else { return nil }
        let menu = NSMenu()
        let folder = row.open != nil || row.icon == .folder
        if folder, files.parts.folders.first?.agentsInFolders == true {
            menu.addItem(ActionItem(FilesWords.newAgentHere) { [desk, of] in desk.act(.files(of, .newAgent(path))) })
        }
        if !folder, files.parts.folders.first?.filesAside == true {
            menu.addItem(ActionItem("Open in New Tab") { [desk, of] in
                desk.act(.files(of, .open(link: FileLink(path: path, line: nil, lastLine: nil), aside: true)))
            })
        }
        menu.addItem(ActionItem("Copy Path") {
            NSPasteboard.general.clearContents()
            NSPasteboard.general.setString(path, forType: .string)
        })
        return menu
    }
}

/// The rows a look's folders and its search are drawn in.
enum FilesRows {
    /// Why there is nothing in the tree but the reason.
    static func whole(_ rows: [FolderRow]) -> FilesProblem? {
        guard rows.count == 1, case .problem(let problem) = rows[0].of else { return nil }
        return problem
    }

    static func tree(_ rows: [FolderRow], on device: String, act: String? = nil) -> [DrawnRow] {
        rows.map { row in
            let depth = Int(row.depth)
            var drawn = DrawnRow(
                id: "e/\(row.path)", depth: depth, name: [FoundRun(text: row.name, lit: false)], changed: row.changed,
                dot: row.changedInside, quiet: row.ignored, said: row.path)
            drawn.target = row.path
            switch row.of {
            case .folder(let open):
                drawn.open = open
                drawn.act = act
                if open { drawn.dot = false }
            case .file, .other: break
            case .loading: return .note(FilesWords.loading, id: "n/\(row.path)", depth: depth, busy: true)
            case .empty, .cut, .problem:
                return .note(FilesWords.about(row.of, on: device) ?? "", id: "n/\(row.path)", depth: depth)
            }
            if let changed = row.changed, changed.isCounted {
                drawn.said += ", \(String(localized: "\(changed.added) added")), \(String(localized: "\(changed.removed) removed"))"
            }
            return drawn
        }
    }

    static func found(_ found: FilesFound, on device: String) -> [DrawnRow] {
        var rows: [DrawnRow] = []
        func files(_ title: String, _ files: [FoundFile], key: String, count: String? = nil) {
            guard !files.isEmpty else { return }
            var heading = DrawnRow.heading(title)
            heading.number = count
            rows.append(heading)
            rows += files.map { file in
                var row = DrawnRow(
                    id: "\(key)/\(file.path)", shape: .found, icon: file.folder ? .folder : nil, name: file.name,
                    place: file.place, changed: file.changed, said: file.path)
                row.target = file.path
                return row
            }
        }
        let empty = found.words.isEmpty
        files(
            empty ? FilesWords.changed : FilesWords.files, found.files, key: "f",
            count: empty || found.filesTotal <= UInt32(found.files.count)
                ? nil : FilesWords.count(found.filesTotal, more: found.filesMore))
        files(FilesWords.lately, found.lately, key: "l")
        if !found.text.isEmpty {
            var heading = DrawnRow.heading(FilesWords.inFiles)
            heading.number = FilesWords.count(found.linesTotal, more: found.linesMore)
            rows.append(heading)
            for file in found.text {
                var group = DrawnRow(
                    id: "g/\(file.path)", shape: .group, name: [FoundRun(text: file.name, lit: false)],
                    place: [FoundRun(text: file.place, lit: false)],
                    number: (UInt32(file.lines.count) + file.more).formatted(), said: file.path)
                group.target = file.path
                rows.append(group)
                rows += file.lines.map { line in
                    var row = DrawnRow(
                        id: "t/\(file.path)/\(line.line)", shape: .text, name: line.runs, number: String(line.line),
                        said: line.runs.map(\.text).joined())
                    row.target = file.path
                    return row
                }
                if file.more > 0 {
                    var more = DrawnRow.note(FilesWords.moreFound(file.more), id: "m/\(file.path)", depth: 2)
                    more.target = file.path
                    rows.append(more)
                }
            }
        }
        if let problem = found.problem {
            rows.append(.note(FilesWords.problem(problem, on: device, folder: true)))
        } else if found.searching {
            rows.append(.note(FilesWords.loading, id: "n/searching", busy: true))
        } else if rows.isEmpty, !empty {
            rows.append(.note(FilesWords.nothing))
        }
        return rows
    }
}

/// Why there is nothing to show, where it would have been.
struct FilesProblemNote: View {
    let problem: FilesProblem
    let device: String
    let folder: Bool
    let again: @MainActor () -> Void

    var body: some View {
        VStack(spacing: 8) {
            Icon(symbol, size: 22).foregroundStyle(Palette.textTertiary)
            Text(FilesWords.problem(problem, on: device, folder: folder))
                .font(.ui(.body))
                .foregroundStyle(Palette.textSecondary)
            if let detail = FilesWords.detail(problem) {
                Text(detail).font(.ui(.meta)).foregroundStyle(Palette.textTertiary)
            }
            if problem != .offline {
                Button("Try Again", action: again).buttonStyle(PillButtonStyle(small: true)).padding(.top, 4)
            }
        }
        .multilineTextAlignment(.center)
        .frame(maxWidth: 320)
        .padding(24)
    }

    private var symbol: AmuxIcon {
        switch problem {
        case .offline: .offline
        case .notAllowed: .lock
        case .ask: .shieldAlert
        case .gone, .notAFile, .notAFolder: folder ? .folder : .fileQuestion
        case .failed: .circleAlert
        }
    }
}

// MARK: - The file

/// A file as the core read it: code in colour with its lines numbered,
/// prose as the chat draws it, a picture as itself, or why there is none.
private struct FileBody: View {
    let of: FilesOf
    let file: FileView
    let device: String
    let size: CGFloat
    @Binding var scope: [String]
    @Environment(\.desk) private var desk
    @Environment(\.codeHighlighting) private var highlighting
    @State private var kept = FileKept()
    /// Where the search of the file finds its words, and which of those
    /// places is gone to.
    @State private var found: FoundInFile?
    @State private var at = 0

    var body: some View {
        VStack(spacing: 0) {
            if let search = file.search {
                FileSearchBar(of: of, file: file.id, search: search, found: found, at: $at)
            }
            drawn
        }
        .task(id: Searched(words: file.search?.words.words.text ?? "", content: read(file.shows))) {
            await find()
        }
    }

    /// What a search runs on: its words, in one read of the file.
    private struct Searched: Equatable {
        let words: String
        let content: ByteKey?
    }

    private func read(_ shows: FileShows) -> ByteKey? {
        switch shows {
        case .lines(let key), .prose(let key): key
        default: nil
        }
    }

    /// Works out where the file holds the search's words, away from the
    /// main thread, once the typing pauses.
    private func find() async {
        let words = file.search?.words.words.text ?? ""
        guard !words.isEmpty, let key = read(file.shows), let text = desk.file(key) else {
            (found, at) = (nil, 0)
            return
        }
        try? await Task.sleep(for: .milliseconds(80))
        guard !Task.isCancelled else { return }
        let finding = text.find
        let places = await Task.detached(priority: .userInitiated) { finding(words) }.value
        guard !Task.isCancelled else { return }
        (found, at) = (places, 0)
    }

    private var drawn: some View {
        Group {
            switch file.shows {
            case .lines(let key):
                if let content = desk.file(key) { lines(content) } else { reading }
            case .prose(let key):
                if let content = desk.file(key) {
                    KeptView(view: kept.prose) {
                        $0.show(content.prose(), size: size, highlighting: highlighting) { [desk, of] link in
                            desk.act(.files(of, .open(link: link, aside: false)))
                        }
                    }
                } else {
                    reading
                }
            case .picture(let content, _):
                if let bytes = desk.file(content)?.bytes(), let image = NSImage(data: bytes) {
                    ScrollView {
                        Image(nsImage: image)
                            .resizable()
                            .scaledToFit()
                            .frame(maxWidth: image.size.width)
                            .frame(maxWidth: .infinity)
                            .padding(16)
                            .accessibilityLabel(file.name)
                    }
                } else {
                    reading
                }
            case .empty:
                note(String(localized: "This file is empty."))
            case .nothing:
                note(String(localized: "There is no preview of this file (\(FilesPane.bytes(file.size)))."))
            case .not(let problem):
                FilesProblemNote(problem: problem, device: device, folder: false) { desk.press(file.again) }
            case .reading:
                reading
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .overlay(alignment: .bottom) { picked }
        .onChange(of: file.shows) { scope = [] }
    }

    private var reading: some View { ProgressView().controlSize(.small) }

    private func note(_ words: String) -> some View {
        Text(words).font(.ui(.body)).foregroundStyle(Palette.textSecondary).padding(24)
    }

    private func lines(_ content: FileText) -> some View {
        // Read as the pane is drawn, so a search's places redraw it.
        let lit = file.search == nil ? [] : found?.places ?? []
        let at = at
        return KeptView(view: kept.lines) { [desk, of, file] view in
            view.pick = { line, stretch in
                desk.act(.files(of, .file(file.id, .pick(line: UInt32(line), stretch: stretch))))
            }
            view.unpick = { desk.press(file.letGo) }
            view.reached = { line, into in
                kept.paced.run {
                    let now = content.scopes().labels(at: line)
                    if scope != now { scope = now }
                }
                kept.rest {
                    desk.act(.files(of, .file(file.id, .at(FileAt(row: UInt32(line), below: Int32(into.rounded()))))))
                }
            }
            view.show(
                FileLines(
                    text: content.text(), path: file.path, top: file.leftAt.map { (Int($0.row), CGFloat($0.below)) },
                    opensAt: file.opensAt.map { Int($0.first) },
                    picked: file.picked.map { Int($0.first)...Int($0.last) },
                    marks: FileMarks(path: file.path, changed: file.changed, lines: file.marks), size: size,
                    code: content.code))
            view.light(lit, at: at)
        }
    }

    /// What can be done with the lines picked.
    @ViewBuilder private var picked: some View {
        if let lines = file.picked, case .lines = file.shows {
            BottomBar(words: FilesWords.lines(Int(lines.first)...Int(lines.last))) {
                ActButton(FilesWords.copy, file.copy).buttonStyle(PillButtonStyle(small: true))
                ActButton(FilesWords.addToMessage, file.refer).buttonStyle(PillButtonStyle(prominent: true, small: true))
            }
        }
    }
}

/// The search of an open file's text, while the core has it open: its
/// words, which the core keeps, how many places hold them, and the way from
/// one place to the next. Return goes to the next and Shift-Return to the
/// one before; Escape closes it.
private struct FileSearchBar: View {
    let of: FilesOf
    let file: UInt64
    let search: FileSearchView
    let found: FoundInFile?
    @Binding var at: Int

    var body: some View {
        let places = found?.places.count ?? 0
        HStack(spacing: 4) {
            CoreFindField(
                field: .fileSearch(of, file), given: search.words, prompt: String(localized: "Find in file"),
                hint: Self.count(found, at: at),
                move: step,
                enter: { held in step(held.contains(.shift) ? -1 : 1) },
                escape: { desk.press(search.close) })
            BarButton(symbol: .chevronUp, help: String(localized: "Previous match"), size: 14, disabled: places == 0) {
                step(-1)
            }
            .keyboardShortcut("g", modifiers: [.command, .shift])
            BarButton(symbol: .chevronDown, help: String(localized: "Next match"), size: 14, disabled: places == 0) {
                step(1)
            }
            .keyboardShortcut("g", modifiers: .command)
            ActButton(search.close) { Text("Done") }.buttonStyle(PillButtonStyle(small: true))
        }
        .padding(.horizontal, 8)
        .padding(.vertical, 6)
        .overlay(alignment: .bottom) { Rectangle().fill(Palette.line).frame(height: 1) }
    }

    @Environment(\.desk) private var desk

    /// To the next place, or back, round from the last to the first.
    private func step(_ by: Int) {
        let places = found?.places.count ?? 0
        guard places > 0 else { return }
        at = ((at + by) % places + places) % places
    }

    /// "3 of 12", or that nothing holds the words.
    static func count(_ found: FoundInFile?, at: Int) -> String {
        guard let found else { return "" }
        guard found.count > 0 else { return String(localized: "No matches") }
        return String(localized: "\(at + 1) of \(found.count)")
    }
}

/// A file as its reader has it, kept while its tab shows.
@MainActor
final class FileKept {
    private(set) lazy var lines = FileTextView()
    private(set) lazy var prose = FileProseView()
    let paced = Paced()
    private var resting: Task<Void, Never>?

    /// Runs `body` once the reader has stood still a moment.
    func rest(_ body: @escaping @MainActor () -> Void) {
        resting?.cancel()
        resting = Task { @MainActor in
            try? await Task.sleep(for: .milliseconds(150))
            guard !Task.isCancelled else { return }
            body()
        }
    }

    isolated deinit { resting?.cancel() }
}

/// A file's lines, numbered, wrapped and coloured.
struct FileLines {
    let text: String
    let path: String
    /// Where the reader left it: the line at the top, and how far below the
    /// top that line begins.
    let top: (line: Int, below: CGFloat)?
    /// The line it was opened for, to have in sight first.
    let opensAt: Int?
    let picked: ClosedRange<Int>?
    let marks: FileMarks?
    let size: CGFloat
    /// Its colours, worked out when first asked for.
    let code: () -> HighlightedCode
}

/// The scrolling text view a file is read in. Its words can be selected
/// across lines, and its numbers pick whole lines.
@MainActor
final class FileTextView: NSScrollView {
    let numbered = NumberedLines()
    let words: NSTextView
    var pick: (_ line: Int, _ extending: Bool) -> Void = { _, _ in }
    var unpick: () -> Void = {}
    /// The line at the top moved, and how far below the top it begins.
    var reached: (_ line: Int, _ below: CGFloat) -> Void = { _, _ in }

    private let held = NSTextStorage()
    private var shown: FileLines?
    private var colours: HighlightedCode?
    private var colouring: Task<Void, Never>?
    /// The line to show once the view has a size, and how far down the page:
    /// the top, unless a link named it, when what leads up to it shows; or
    /// where the reader left it.
    private var going: (line: Int, under: CGFloat, below: CGFloat)?
    private var place: (line: Int, into: CGFloat) = (1, 0)
    /// Where a search of the file found its words, and the place gone to.
    private var lit: [FoundPlace] = []
    private var litAt = 0
    private var width: CGFloat = 0
    private var moving = false

    private static let margin: CGFloat = 8

    init() {
        let container = NSTextContainer(size: NSSize(width: 100, height: CGFloat.greatestFiniteMagnitude))
        container.widthTracksTextView = true
        container.lineFragmentPadding = 0
        numbered.addTextContainer(container)
        held.addLayoutManager(numbered)
        let words = FileWords(frame: .zero, textContainer: container)
        self.words = words
        super.init(frame: .zero)
        words.isEditable = false
        words.isRichText = true
        words.drawsBackground = false
        words.isVerticallyResizable = true
        words.isHorizontallyResizable = false
        words.autoresizingMask = [.width]
        words.maxSize = NSSize(width: CGFloat.greatestFiniteMagnitude, height: CGFloat.greatestFiniteMagnitude)
        words.textContainerInset = NSSize(width: 0, height: Self.margin)
        words.setAccessibilityIdentifier("file.lines")
        words.pick = { [weak self] line, extending in self?.pick(line, extending) }
        words.escape = { [weak self] in
            guard let self, shown?.picked != nil else { return false }
            unpick()
            return true
        }
        drawsBackground = false
        hasVerticalScroller = true
        autohidesScrollers = true
        documentView = words
        contentView.postsBoundsChangedNotifications = true
        NotificationCenter.default.addObserver(
            self, selector: #selector(scrolled), name: NSView.boundsDidChangeNotification, object: contentView)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not drawn from a nib") }

    func show(_ lines: FileLines) {
        let before = shown
        shown = lines
        if numbered.picked != lines.picked || numbered.marks != lines.marks {
            numbered.picked = lines.picked
            numbered.marks = lines.marks
            words.needsDisplay = true
        }
        let same = before?.path == lines.path && before?.text == lines.text
        guard !same || before?.size != lines.size else { return }
        if before == nil {
            // A file come back to opens as it was left; a link's lines open
            // a third of the way down.
            going = lines.top.map { ($0.line, 0, $0.below) } ?? lines.opensAt.map { ($0, 1 / 3, 0) } ?? (1, 0, 0)
        } else {
            going = going ?? (place.line, 0, 0)
        }
        if !same { colours = nil }
        draw()
        needsLayout = true
        guard !same else { return }
        colouring?.cancel()
        // After the plain text is drawn: colouring a long file takes a while.
        colouring = Task { @MainActor [weak self] in
            await Task.yield()
            guard let self, !Task.isCancelled else { return }
            colours = lines.code()
            colour()
        }
    }

    private func draw() {
        guard let shown else { return }
        let font = Faces.code(shown.size)
        let dark = effectiveAppearance.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua
        numbered.count(
            shown.text,
            look: NumberedLines.Look(
                font: font, number: Faces.code(shown.size * CodeMetrics.numberScale), ink: Palette.nsTextTertiary,
                picked: Palette.nsAccent, wash: dark ? 0.2 : 0.12, added: Palette.nsAdded, removed: Palette.nsRemoved),
            size: shown.size, compact: false)
        let text = NSMutableAttributedString(
            string: shown.text, attributes: [.font: font, .foregroundColor: Palette.nsText])
        numbered.indent(text)
        held.setAttributedString(text)
        colour()
        paintLit()
    }

    /// Lights the places a search found, the one gone to the most, and
    /// brings that one into sight.
    func light(_ places: [FoundPlace], at: Int) {
        guard places != lit || at != litAt else { return }
        (lit, litAt) = (places, at)
        paintLit()
        guard lit.indices.contains(at), let went = range(of: lit[at]) else { return }
        words.scrollRangeToVisible(went)
        words.showFindIndicator(for: went)
    }

    /// A place found, in the file's text.
    private func range(of place: FoundPlace) -> NSRange? {
        let line = Int(place.line)
        guard numbered.starts.indices.contains(line - 1) else { return nil }
        let start = numbered.starts[line - 1] + Int(place.start)
        let end = numbered.starts[line - 1] + Int(place.end)
        guard end <= held.length, start <= end else { return nil }
        return NSRange(location: start, length: end - start)
    }

    private func paintLit() {
        numbered.removeTemporaryAttribute(.backgroundColor, forCharacterRange: NSRange(location: 0, length: held.length))
        for (index, place) in lit.enumerated() {
            guard let range = range(of: place) else { continue }
            let ink = index == litAt ? NSColor.findHighlightColor : NSColor.findHighlightColor.withAlphaComponent(0.35)
            numbered.addTemporaryAttribute(.backgroundColor, value: ink, forCharacterRange: range)
        }
    }

    private func colour() {
        numbered.colour(colours) { Palette.nsSyntax($0) }
        reach()
    }

    /// Colours the lines on screen, and those a page away.
    private func reach() {
        guard going == nil, let container = words.textContainer, contentView.bounds.height > 0 else { return }
        let top = contentView.bounds.minY - Self.margin
        numbered.colour(from: top, to: top + contentView.bounds.height, in: container)
    }

    override func viewDidChangeEffectiveAppearance() {
        super.viewDidChangeEffectiveAppearance()
        guard shown != nil else { return }
        going = going ?? (place.line, 0, 0)
        draw()
        needsLayout = true
    }

    override func layout() {
        // Rows above the one read wrap anew at another width: it keeps its
        // place, not the page its height.
        if width != contentView.bounds.width || width != bounds.width {
            if width > 0, going == nil { going = (place.line, 0, 0) }
            width = bounds.width
        }
        moving = true
        super.layout()
        moving = false
        guard let going, contentView.bounds.width > 0, contentView.bounds.height > 0 else { return reach() }
        self.going = nil
        let line = min(max(1, going.line), numbered.starts.count)
        // Every line above is laid out to know where this one is.
        numbered.ensureLayout(
            forCharacterRange: NSRange(location: 0, length: min(numbered.starts[line - 1] + 1, held.length)))
        guard let rect = numbered.rect(ofLine: line) else { return }
        let top = line == 1 && going.below == 0
            ? 0 : rect.minY + Self.margin - contentView.bounds.height * going.under - going.below
        words.sizeToFit()
        contentView.scroll(
            to: NSPoint(x: 0, y: max(0, min(top, max(0, words.frame.height - contentView.bounds.height)))))
        reflectScrolledClipView(contentView)
        scrolled()
    }

    @objc private func scrolled() {
        // A new width moves the page before it is laid out at it: that is
        // not the reader going anywhere.
        guard !moving, bounds.width == width, going == nil, shown != nil, let container = words.textContainer, contentView.bounds.height > 0,
            let at = numbered.line(atY: max(0, contentView.bounds.minY - Self.margin + 1), in: container)
        else { return }
        place = (at.line, contentView.bounds.minY - at.top)
        reach()
        reached(at.line, at.top + Self.margin - contentView.bounds.minY)
    }
}

/// A file's words: pressing the numbers picks lines, and dragging down them
/// picks more.
private final class FileWords: PreviewlessTextView {
    var pick: (_ line: Int, _ extending: Bool) -> Void = { _, _ in }
    var escape: () -> Bool = { false }

    private var numbered: NumberedLines? { layoutManager as? NumberedLines }

    private func line(_ event: NSEvent, anywhere: Bool = false) -> Int? {
        let point = convert(event.locationInWindow, from: nil)
        guard let numbered, let textContainer, anywhere || point.x < numbered.gutter else { return nil }
        return numbered.line(atY: max(0, point.y - textContainerInset.height), in: textContainer)?.line
    }

    override func mouseDown(with event: NSEvent) {
        guard let first = line(event) else { return super.mouseDown(with: event) }
        window?.makeFirstResponder(self)
        setSelectedRange(NSRange(location: selectedRange().location, length: 0))
        pick(first, event.modifierFlags.contains(.shift))
        var reached = first
        while let next = window?.nextEvent(matching: [.leftMouseDragged, .leftMouseUp]), next.type != .leftMouseUp {
            autoscroll(with: next)
            guard let line = line(next, anywhere: true), line != reached else { continue }
            reached = line
            pick(line, true)
        }
    }

    override func mouseMoved(with event: NSEvent) {
        if line(event) == nil { super.mouseMoved(with: event) } else { NSCursor.arrow.set() }
    }

    override func keyDown(with event: NSEvent) {
        if event.keyCode == 53, escape() { return }
        super.keyDown(with: event)
    }
}

// MARK: - Prose

/// A prose file, set as the chat sets an agent's, larger and smaller with
/// the person's code.
@MainActor
final class FileProseView: NSScrollView {
    private let host = MacProse.Host()
    private let page = FlippedView()
    private var shown: Markdown?

    init() {
        super.init(frame: .zero)
        drawsBackground = false
        hasVerticalScroller = true
        autohidesScrollers = true
        minMagnification = 0.4
        maxMagnification = 3
        page.addSubview(host)
        documentView = page
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not drawn from a nib") }

    private final class FlippedView: NSView {
        nonisolated override var isFlipped: Bool { true }
    }

    func show(
        _ markdown: Markdown, size: CGFloat, highlighting: CodeHighlighting,
        open: @escaping @MainActor (FileLink) -> Void
    ) {
        host.openFile = open
        let scale = size / CodeSize.usual
        if magnification != scale {
            let held = contentView.bounds.minY / max(1, page.frame.height)
            magnification = scale
            needsLayout = true
            layoutSubtreeIfNeeded()
            contentView.scroll(to: NSPoint(x: 0, y: held * page.frame.height))
        }
        guard shown != markdown else { return }
        shown = markdown
        host.prose.configure(blocks: markdown.blocks, streaming: false, quiet: false, highlighting: highlighting)
        needsLayout = true
    }

    /// The widest line that still reads comfortably, as the chat's is.
    private static let widest = Metrics.reading

    override func layout() {
        super.layout()
        let width = contentView.bounds.width
        guard width > 0 else { return }
        let column = max(80, min(Self.widest, width - 40))
        let height = host.prose.preferredHeight(forWidth: column)
        host.frame = CGRect(x: max(20, (width - column) / 2), y: 18, width: column, height: height)
        page.setFrameSize(NSSize(width: width, height: height + 48))
        host.needsLayout = true
    }
}

/// Prose outside the feed (a file's, a plan's), drawn by the views the
/// chat draws an agent's with, so it is set as a reply is.
struct MacProse: NSViewRepresentable {
    let markdown: Markdown
    let highlighting: CodeHighlighting
    var open: @MainActor (FileLink) -> Void = { _ in }

    final class Host: NSView, MacFileOpening {
        let prose = MacProseBlockListView()
        var openFile: @MainActor (FileLink) -> Void = { _ in }
        func open(file: FileLink) { openFile(file) }
        func open(web url: URL) { NSWorkspace.shared.open(url) }
        var previewDevice: String? { nil }
        func openAsPreview(_ url: URL) {}
        nonisolated override var isFlipped: Bool { true }

        override init(frame: NSRect) {
            super.init(frame: frame)
            addSubview(prose)
        }

        @available(*, unavailable)
        required init?(coder: NSCoder) { fatalError("not drawn from a nib") }

        override func layout() {
            super.layout()
            prose.frame = bounds
            prose.needsLayout = true
        }
    }

    func makeNSView(context: Context) -> Host { Host() }

    func updateNSView(_ host: Host, context: Context) {
        host.openFile = open
        host.prose.configure(blocks: markdown.blocks, streaming: false, quiet: false, highlighting: highlighting)
        host.needsLayout = true
    }

    func sizeThatFits(_ proposal: ProposedViewSize, nsView host: Host, context: Context) -> CGSize? {
        guard let width = proposal.width, width > 0, width.isFinite else { return nil }
        return CGSize(width: width, height: host.prose.preferredHeight(forWidth: width))
    }
}
