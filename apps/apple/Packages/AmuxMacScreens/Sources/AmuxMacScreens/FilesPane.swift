import AmuxReview
import AmuxValues
import AmuxWords
import AppKit
import SwiftUI

/// One Files tab: the file it shows, if one was picked, and how its list is
/// being searched. Every tab of an agent looks through the same folders, so
/// what is open in one's tree is open in the others'.
@MainActor
@Observable
public final class FilesTab {
    public let model: FilesModel
    public private(set) var file: OpenFile?
    /// The file as its reader has it, behind another tab or chat too.
    @ObservationIgnored private(set) var reading = FileReading()
    /// What is searched for in its list.
    public var words = ""
    var searching = false
    /// The list shows over the file, where there is no room beside it.
    public var floating = false
    /// Why a copy could not be saved.
    var notice: String?
    /// What is at the top of the file, for the bar.
    var scope: [String] = []

    public init(_ model: FilesModel) {
        self.model = model
    }

    /// Shows a file in place of any other. `fromTop` when the path is from
    /// the top of the repository, as a review names it; `top` is the line
    /// to open it at when none is named.
    public func open(_ link: FileLink, fromTop: Bool = false, top: UInt32? = nil) {
        let next = model.open(link, fromTop: fromTop)
        next.top = top.map(Int.init)
        // It is read while its pane is made.
        Task { await next.read() }
        file = next
        reading = FileReading()
        floating = false
        notice = nil
        scope = []
    }

    public var title: String { file?.name ?? FilesWords.files }

    /// The folders a file is in, shown in the list.
    public func look(_ path: String) {
        words = ""
        model.look(path)
    }
}

/// What a Files pane can do beyond its folders, which depends on whose they
/// are: an agent's, or a device's own.
public struct FilesContext {
    /// The device the files are on, as it is called.
    public var device: String
    /// Opens a file in a tab of its own.
    public var openAside: (@MainActor (FileLink) -> Void)?
    /// Writes where the lines are into the agent's message.
    public var addToMessage: (@MainActor (FilePage, ClosedRange<Int>?) -> Void)?
    /// Shows what the agent changed in a file.
    public var showInReview: (@MainActor (FilePage) -> Void)?
    /// What this Mac can do with a file of its own; nil for another
    /// device's, which is saved instead.
    public var here: Here?
    /// Starts an agent in a folder.
    public var newAgent: (@MainActor (String) -> Void)?
    /// Back to what the files were opened from.
    public var back: (@MainActor () -> Void)?

    public struct Here {
        let edit: @MainActor (String) -> Void
        let reveal: @MainActor (String) -> Void

        public init(edit: @escaping @MainActor (String) -> Void, reveal: @escaping @MainActor (String) -> Void) {
            self.edit = edit
            self.reveal = reveal
        }
    }

    public init(
        device: String, openAside: (@MainActor (FileLink) -> Void)? = nil,
        addToMessage: (@MainActor (FilePage, ClosedRange<Int>?) -> Void)? = nil,
        showInReview: (@MainActor (FilePage) -> Void)? = nil, here: Here? = nil,
        newAgent: (@MainActor (String) -> Void)? = nil, back: (@MainActor () -> Void)? = nil
    ) {
        self.device = device
        self.openAside = openAside
        self.addToMessage = addToMessage
        self.showInReview = showInReview
        self.here = here
        self.newAgent = newAgent
        self.back = back
    }
}

/// A device's files: its folders, and the file picked from them or named in
/// the chat. With none picked the folders fill the pane; with one they stand
/// beside it where there is room, and float over it where there is not.
public struct FilesPane: View {
    @Environment(\.codeHighlighting) private var highlighting
    @Bindable var tab: FilesTab
    let context: FilesContext
    /// The folders have a column of their own wherever there is room: the
    /// person's choice, the same in every tab.
    @AppStorage("filesColumn") private var column = true
    @State private var roomy = false
    @AppStorage(CodeSize.key) private var size = CodeSize.usual

    private static let room: CGFloat = 760
    private static let columnWidth: CGFloat = 262

    public init(tab: FilesTab, context: FilesContext) {
        self.tab = tab
        self.context = context
    }

    private var model: FilesModel { tab.model }

    public var body: some View {
        VStack(spacing: 0) {
            WindowBar(leading: context.back == nil ? 12 : 8) { bar }
            if let page = tab.file?.page, page.cut, tab.file?.text != nil { strip(FilesWords.cut(page)) }
            if let file = tab.file, file.page != nil, let problem = file.problem {
                strip(FilesWords.notReadAgain(problem, on: context.device), ink: Palette.failure)
            }
            if let notice = tab.notice { strip(notice, ink: Palette.failure) }
            HStack(spacing: 0) {
                if let file = tab.file {
                    FileView(
                        file: file, tab: tab, context: context, size: CGFloat(CodeSize.clamped(size)),
                        highlighting: highlighting
                    )
                    .id(ObjectIdentifier(file))
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
                    .overlay(alignment: .topTrailing) {
                        if tab.floating, !roomy {
                            FloatingList(height: .infinity, close: { tab.floating = false }) { folders(Palette.nsCard) }
                        }
                    }
                    if column, roomy {
                        Rectangle().fill(Palette.line).frame(width: 1)
                        folders(Palette.nsContent).frame(width: Self.columnWidth - 1)
                    }
                } else {
                    folders(Palette.nsContent)
                }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
        }
        .onGeometryChange(for: Bool.self) { $0.size.width >= Self.room } action: { now in
            roomy = now
            if now { tab.floating = false }
        }
        .onAppear { model.begin() }
        .focusedSceneValue(\.findInTool, finds)
    }

    private func folders(_ ground: NSColor) -> some View {
        FoldersList(tab: tab, context: context, ground: ground)
    }

    /// Edit ▸ Find looks in the file open, or with none through the folders.
    private var finds: (@MainActor () -> Void)? {
        guard tab.file != nil else { return { tab.searching = true } }
        guard tab.file?.lines != nil else { return nil }
        return { tab.reading.lines.find() }
    }

    private func strip(_ words: String, ink: Color = Palette.textSecondary) -> some View {
        Text(words)
            .font(.ui(.meta))
            .foregroundStyle(ink)
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.horizontal, 12)
            .padding(.vertical, 8)
            .overlay(alignment: .bottom) { Rectangle().fill(Palette.line).frame(height: 1) }
    }

    // MARK: - The bar

    @ViewBuilder private var bar: some View {
        if let back = context.back {
            BarButton(symbol: .arrowLeft, help: "Back to \(context.device)", size: 15, action: back)
        }
        if let file = tab.file {
            CrumbPath(
                crumbs: file.page?.crumbs ?? [FileCrumb(name: file.name, path: file.path)], tab: tab,
                open: browse)
            if let page = file.page, let changed = changed(page) {
                Button {
                    context.showInReview?(page)
                } label: {
                    Counts(changed: changed).padding(.horizontal, 6).frame(height: 24).contentShape(Rectangle())
                }
                .buttonStyle(HoverButtonStyle(radius: Radius.tag))
                .disabled(context.showInReview == nil)
                .help(FilesWords.showInReview)
                .accessibilityLabel(FilesWords.showInReview)
            }
            Spacer(minLength: 6)
            if file.reading { ProgressView().controlSize(.mini) }
            if file.hasSource {
                BarButton(
                    symbol: .code, help: file.source ? FilesWords.showReading : FilesWords.showSource,
                    active: file.source, size: 15
                ) { file.source.toggle() }
            }
            refresh
            take(file)
            let shown = roomy ? column : tab.floating
            BarButton(symbol: .list, help: shown ? "Hide the folders" : "Show the folders", active: shown, size: 15) {
                if roomy { column.toggle() } else { tab.floating.toggle() }
            }
        } else {
            Text(model.tree?.name ?? "")
                .font(.ui(.body, weight: .medium))
                .lineLimit(1)
                .help(model.tree?.shown ?? "")
            Spacer(minLength: 6)
            refresh
        }
    }

    private var refresh: some View {
        BarButton(symbol: .refreshCw, help: FilesWords.refresh, size: 14, disabled: model.refreshing) {
            Task {
                await model.refresh()
                await tab.file?.read()
            }
        }
    }

    /// Opens the file where it is, or brings a copy of it here.
    @ViewBuilder private func take(_ file: OpenFile) -> some View {
        if let path = file.page?.path {
            if let here = context.here {
                if file.text != nil {
                    BarButton(symbol: .externalLink, help: "Open in editor", size: 15) { here.edit(path) }
                } else {
                    BarButton(symbol: .folder, help: "Show in Finder", size: 15) { here.reveal(path) }
                }
            } else {
                BarButton(symbol: .arrowDownToLine, help: "Save a copy…", size: 15) { save(path, as: file.name) }
            }
        }
    }

    private func save(_ path: String, as name: String) {
        let panel = NSSavePanel()
        panel.nameFieldStringValue = name
        panel.canCreateDirectories = true
        guard panel.runModal() == .OK, let url = panel.url else { return }
        tab.notice = nil
        Task {
            let problem = await model.save(path, to: url)
            tab.notice = problem.map { FilesWords.problem($0, on: context.device, folder: false) }
        }
    }

    /// The lines the agent changed in the file shown, from the list that
    /// counts them.
    private func changed(_ page: FilePage) -> LinesChanged? {
        guard let changed = model.marks[page.path]?.changed, changed.isCounted else { return nil }
        return changed
    }

    /// A folder of the path pressed: the list shows what else is there.
    private func browse(_ path: String) {
        tab.look(path)
        if roomy { column = true } else { tab.floating = true }
    }
}

/// Where a file is, each folder a way to what else is there. The folders
/// furthest from the file give way first, then the place in it.
struct CrumbPath: View {
    let crumbs: [FileCrumb]
    let tab: FilesTab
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
            Reading(tab: tab)
        }
        .lineLimit(1)
        .font(.ui(.body))
        .help(crumbs.last?.path ?? "")
    }

    /// What is read of the file, which changes as it scrolls: a view of its
    /// own, so nothing else is made again with it.
    private struct Reading: View {
        let tab: FilesTab

        var body: some View {
            Text(tab.scope.isEmpty ? "" : "› " + tab.scope.joined(separator: " › "))
                .foregroundStyle(Palette.textSecondary)
        }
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
    @Bindable var tab: FilesTab
    let context: FilesContext
    var ground = Palette.nsContent
    @State private var cursor: String?
    /// What the words before these found, until these have an answer.
    @State private var last: FilesFound?

    private var model: FilesModel { tab.model }
    private var repository: Bool { model.tree?.repository ?? (context.newAgent == nil) }

    var body: some View {
        // Another search of the same files, over the window, is not this one's.
        let found = model.found.flatMap { $0.words == tab.words && !tab.words.isEmpty ? $0 : nil }
        let rows = tab.words.isEmpty ? tree : (found ?? last).map { FilesRows.found($0, on: context.device) } ?? []
        VStack(spacing: 0) {
            FindField(
                prompt: FilesWords.search(repository: repository), hint: context.newAgent == nil ? "⌘P" : "",
                text: $tab.words, focus: $tab.searching,
                move: { cursor = rows.step(from: cursor, by: $0) },
                enter: { aside in
                    if let row = rows.first(where: { $0.id == cursor }) ?? (found == nil ? nil : rows.first(where: \.stops)) {
                        press(row, aside: aside)
                    }
                },
                escape: {
                    tab.words = ""
                    tab.searching = false
                }
            )
            .padding(8)
            if let problem = FilesRows.whole(model.tree), tab.words.isEmpty {
                FilesProblemNote(problem: problem, device: context.device, folder: true) {
                    Task { await model.refresh() }
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
            } else {
                DrawnList(
                    rows: rows, lit: tab.file?.page.map { "e/\($0.path)" }, cursor: cursor, ground: ground,
                    actions: DrawnListActions(
                        press: press, act: { row in row.target.map { context.newAgent?($0) } }, menu: menu))
            }
        }
        .onAppear { if !tab.words.isEmpty { model.search(tab.words) } }
        .onChange(of: found) { _, found in
            if let found { last = found }
        }
        .onChange(of: model.found == nil) { _, closed in
            if closed, !tab.words.isEmpty { model.search(tab.words) }
        }
        .onChange(of: tab.words) { _, words in
            cursor = nil
            if words.isEmpty { last = nil }
            model.search(words.isEmpty ? nil : words)
        }
    }

    private var tree: [DrawnRow] {
        guard let tree = model.tree else { return [.note(FilesWords.loading, busy: true)] }
        return FilesRows.tree(tree.rows, on: context.device, act: context.newAgent == nil ? nil : FilesWords.newAgentHere)
    }

    private func press(_ row: DrawnRow, aside: Bool) {
        guard let path = row.target else { return }
        if row.id.hasPrefix("m/") {
            model.showAllFound(path)
        } else if row.open != nil {
            model.toggle(path)
        } else if row.icon == .folder {
            tab.look(path)
        } else {
            let link = FileLink(path: path, line: row.shape == .text ? row.number.flatMap { UInt32($0) } : nil, lastLine: nil)
            if aside, let open = context.openAside { open(link) } else { tab.open(link) }
        }
    }

    private func menu(_ row: DrawnRow) -> NSMenu? {
        guard let path = row.target, !row.id.hasPrefix("m/") else { return nil }
        let menu = NSMenu()
        let folder = row.open != nil || row.icon == .folder
        if !folder, let open = context.openAside {
            menu.addItem(ActionItem("Open in New Tab") { open(FileLink(path: path, line: nil, lastLine: nil)) })
        }
        if folder, let start = context.newAgent {
            menu.addItem(ActionItem(FilesWords.newAgentHere) { start(path) })
        }
        menu.addItem(ActionItem("Copy Path") {
            NSPasteboard.general.clearContents()
            NSPasteboard.general.setString(path, forType: .string)
        })
        if let here = context.here { menu.addItem(ActionItem("Show in Finder") { here.reveal(path) }) }
        return menu
    }
}

/// The rows a look's folders and its search are drawn in.
enum FilesRows {
    /// Why there is nothing in the tree but the reason.
    static func whole(_ tree: FileTree?) -> FilesProblem? {
        guard let rows = tree?.rows, rows.count == 1, case .problem(let problem) = rows[0].of else { return nil }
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

/// A file, read off its device when it opens: code in colour with its lines
/// numbered, prose as the chat draws it, a picture as itself.
private struct FileView: View {
    @Bindable var file: OpenFile
    let tab: FilesTab
    let context: FilesContext
    let size: CGFloat
    let highlighting: CodeHighlighting

    var body: some View {
        let reading = tab.reading
        Group {
            if let lines = file.lines {
                KeptView(view: reading.lines) { view in
                    view.pick = { file.pick($0, extending: $1) }
                    view.unpick = { file.unpick() }
                    view.reached = { line in
                        file.top = line
                        reading.paced.run {
                            guard tab.file === file else { return }
                            let scope = file.page?.scopes.labels(at: file.top ?? 1) ?? []
                            if tab.scope != scope { tab.scope = scope }
                        }
                    }
                    view.show(
                        FileLines(
                            text: lines, path: file.path, top: file.top, picked: file.picked,
                            marks: file.page.flatMap { tab.model.marks[$0.path] }, size: size, highlighting: highlighting))
                }
            } else if let prose = file.prose {
                KeptView(view: reading.prose) {
                    $0.show(prose, size: size, highlighting: highlighting) { link in tab.open(link) }
                }
            } else if case .image(_, let bytes) = file.page?.body, let image = NSImage(data: bytes) {
                ScrollView {
                    Image(nsImage: image)
                        .resizable()
                        .scaledToFit()
                        .frame(maxWidth: image.size.width)
                        .frame(maxWidth: .infinity)
                        .padding(16)
                        .accessibilityLabel(file.name)
                }
            } else if let page = file.page {
                Text(FilesWords.notShown(page))
                    .font(.ui(.body))
                    .foregroundStyle(Palette.textSecondary)
                    .padding(24)
            } else if let problem = file.problem {
                FilesProblemNote(problem: problem, device: context.device, folder: false) { Task { await file.read() } }
            } else {
                Color.clear
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .overlay(alignment: .bottom) { picked }
        .onChange(of: file.source) { tab.scope = [] }
    }

    /// What can be done with the lines picked.
    @ViewBuilder private var picked: some View {
        if let lines = file.picked, file.lines != nil {
            BottomBar(words: FilesWords.lines(lines)) {
                Button(FilesWords.copy) {
                    guard let text = file.pickedText else { return }
                    NSPasteboard.general.clearContents()
                    NSPasteboard.general.setString(text, forType: .string)
                }
                .buttonStyle(PillButtonStyle(small: true))
                if let add = context.addToMessage, let page = file.page {
                    Button(FilesWords.addToMessage) { add(page, lines) }
                        .buttonStyle(PillButtonStyle(prominent: true, small: true))
                }
            }
        }
    }
}

/// A file as its reader has it, kept while another tab or chat shows.
@MainActor
final class FileReading {
    private(set) lazy var lines = FileTextView()
    private(set) lazy var prose = FileProseView()
    let paced = Paced()
}

/// A file's lines, numbered, wrapped and coloured.
struct FileLines {
    let text: String
    let path: String
    /// The line at the top, for a file come back to or opened at one.
    let top: Int?
    let picked: ClosedRange<Int>?
    let marks: FileMarks?
    let size: CGFloat
    let highlighting: CodeHighlighting
}

/// The scrolling text view a file is read in. Its words can be selected
/// across lines, and its numbers pick whole lines.
@MainActor
final class FileTextView: NSScrollView {
    let numbered = NumberedLines()
    let words: NSTextView
    var pick: (_ line: Int, _ extending: Bool) -> Void = { _, _ in }
    var unpick: () -> Void = {}
    /// The line at the top moved.
    var reached: (Int) -> Void = { _ in }

    private let held = NSTextStorage()
    private var shown: FileLines?
    private var colours: HighlightedCode?
    private var colouring: Task<Void, Never>?
    /// The line to show once the view has a size, and how far down the page:
    /// the top, unless a link named it, when what leads up to it shows.
    private var going: (line: Int, under: CGFloat)?
    private var place: (line: Int, into: CGFloat) = (1, 0)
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
        words.usesFindBar = true
        words.isIncrementalSearchingEnabled = true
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

    func find() {
        window?.makeFirstResponder(words)
        let item = NSMenuItem()
        item.tag = NSTextFinder.Action.showFindInterface.rawValue
        words.performTextFinderAction(item)
    }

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
            // A link's lines open a third of the way down; a file come back
            // to opens as it was left.
            going = lines.picked.map { ($0.lowerBound, 1 / 3) } ?? (lines.top ?? 1, 0)
        } else {
            going = going ?? (place.line, 0)
        }
        if !same { colours = nil }
        draw()
        needsLayout = true
        guard !same else { return }
        colouring?.cancel()
        colouring = Task { [weak self] in
            await lines.highlighting.follow(.file(path: lines.path, text: lines.text)) { code in
                guard let self, let code else { return }
                self.colours = code
                self.colour()
            }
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
        going = going ?? (place.line, 0)
        draw()
        needsLayout = true
    }

    override func layout() {
        // Rows above the one read wrap anew at another width: it keeps its
        // place, not the page its height.
        if width != contentView.bounds.width || width != bounds.width {
            if width > 0, going == nil { going = (place.line, 0) }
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
        let top = line == 1 ? 0 : rect.minY + Self.margin - contentView.bounds.height * going.under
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
        reached(at.line)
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
        override var isFlipped: Bool { true }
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
        override var isFlipped: Bool { true }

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
