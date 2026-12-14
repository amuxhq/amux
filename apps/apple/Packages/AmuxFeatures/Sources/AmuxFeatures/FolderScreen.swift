import AmuxCore
import AmuxDesign
import AmuxWords
import SwiftUI

/// Whose files a page shows, and what is said of them.
public struct FilesSubject: Equatable, Sendable {
    /// The device they are on.
    public var device: String
    /// An agent's folder rather than a device's own: what it changed is
    /// marked, and lines go into its message.
    public var agent: Bool
    /// The branch the agent's folder is on, said at the top of its
    /// repository.
    public var branch: String?

    public init(device: String, agent: Bool, branch: String? = nil) {
        self.device = device
        self.agent = agent
        self.branch = branch
    }
}

/// What a page of a device's files asks of whoever pushed it.
public enum FilesAction: Equatable, Sendable {
    /// A folder in the one shown, or found by a search.
    case folder(String)
    /// A folder above the page, from its trail.
    case above(String)
    case file(FileLink)
    /// Start an agent in a folder, which is in a repository or is not.
    case newAgent(String, inRepository: Bool)
}

/// One folder on a device. Its rows push the folders and files in it, the
/// trail under the bar goes to the folders above, and the search at the foot
/// looks through all of a repository; outside one it narrows the rows here.
public struct FolderScreen: View {
    @Environment(\.design) private var design
    let files: FilesModel
    /// The folder, as it was asked for: an empty path is the one the files
    /// start at.
    let path: String
    let subject: FilesSubject
    let act: (FilesAction) -> Void
    @State private var words: String
    @State private var searching: Bool
    /// What the words before these found, until these have an answer.
    @State private var last: FilesFound?
    @State private var screen: CGFloat?
    @FocusState private var focused: Bool

    /// `searching` opens on the search, with `words` in it.
    public init(
        files: FilesModel, path: String, subject: FilesSubject, searching: Bool = false, words: String = "",
        act: @escaping (FilesAction) -> Void
    ) {
        self.files = files
        self.path = path
        self.subject = subject
        self.act = act
        _words = State(initialValue: words)
        _searching = State(initialValue: searching)
    }

    private var page: FolderPage? { files.folders[path] }
    private var found: FilesFound? { files.found.flatMap { $0.words == words ? $0 : nil } }
    /// Until the device answers, an agent's folder is taken for a
    /// repository's, which it mostly is.
    private var repository: Bool { page?.repository ?? subject.agent }

    public var body: some View {
        ZStack {
            Ground()
            if searching {
                FilesFoundList(found: found ?? last, words: words, subject: subject) {
                    switch $0 {
                    case .open(let file): file.folder ? act(.folder(file.path)) : act(.file(FileLink(path: file.path)))
                    case .line(let file, let line): act(.file(FileLink(path: file, line: line)))
                    case .more(let file): files.showAllFound(file)
                    }
                }
            } else {
                list
            }
        }
        .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { screen = $0 }
        .safeAreaBar(edge: .bottom) {
            SearchBar(
                prompt: FilesWords.search(repository: repository), words: $words, focused: $focused,
                searching: searching, identifier: "files.search", close: close)
        }
        .backBar()
        .toolbar {
            ToolbarItem(placement: .topBarLeading) {
                BarTitle(title: name, screen: screen, buttons: 1) { Text(verbatim: about) }
                    .accessibilityElement(children: .combine)
                    .accessibilityAddTraits(.isHeader)
                    .identified("folder.title", label: name, value: about)
            }
            ToolbarItem(placement: .topBarTrailing) { more }
        }
        // The results fill the page, under the thumb's end of it.
        .toolbarVisibility(searching ? .hidden : .automatic, for: .navigationBar)
        .onAppear {
            if page == nil { files.browse(path) }
            if searching { search() }
        }
        .onChange(of: focused) { if focused, !searching { searching = true; search() } }
        .onChange(of: words) { if searching { search() } }
        .onChange(of: found) { _, found in
            if let found { last = found }
        }
        .accessibilityElement(children: .contain)
        .reported("folder", value: searching ? "search" : page?.shown ?? "reading")
    }

    private var name: String {
        if let page { return page.name == "~" ? FolderWords.home : page.name }
        return path.split(whereSeparator: { $0 == "/" || $0 == "\\" }).last.map(String.init)
            ?? (subject.agent ? FilesWords.files : FolderWords.home)
    }

    /// The device, with the branch before it at the top of a repository.
    private var about: String {
        guard let branch = subject.branch, page?.repository == true, page?.crumbs.count == 1 else { return subject.device }
        return "\(branch) · \(subject.device)"
    }

    private func search() { files.search(words, from: page?.path ?? path) }

    private func close() {
        focused = false
        searching = false
        words = ""
        last = nil
        files.search(nil)
    }

    private var more: some View {
        Menu {
            Button { Task { await files.refresh() } } label: { Label(FilesWords.refresh, icon: .refreshCw) }
            if let page {
                Button { UIPasteboard.general.string = page.path } label: { Label("Copy Path", icon: .copy) }
                if !subject.agent {
                    Button { act(.newAgent(page.path, inRepository: page.repository)) } label: {
                        Label(FilesWords.newAgentHere, icon: .plus)
                    }
                }
            }
        } label: {
            Icon(.ellipsis, fixed: true)
                .foregroundStyle(design.ink.color)
                .accessibilityLabel("More")
        }
        .accessibilityLabel("More")
        .identified("folder.more", label: String(localized: "More"))
    }

    // MARK: - The folder

    private var list: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 0) {
                if let page {
                    if page.rows.count == 1, case .problem(let problem) = page.rows[0].of {
                        FilesProblemNote(problem: problem, device: subject.device, folder: true)
                    } else {
                        ForEach(Array(page.rows.enumerated()), id: \.offset) { index, row in
                            if index > 0 { RowRule(leading: design.metrics.gutter + FileRow.indent) }
                            self.row(row)
                        }
                    }
                } else {
                    FilesLoading()
                }
            }
            .padding(.bottom, Space.m)
        }
        .scrollIndicators(.hidden)
        .refreshable { await files.refresh() }
        .safeAreaInset(edge: .top, spacing: 0) {
            if let crumbs = page?.crumbs, crumbs.count > 1 {
                FileTrail(crumbs: crumbs) { act(.above($0.path)) }
            }
        }
    }

    @ViewBuilder
    private func row(_ row: FolderRow) -> some View {
        switch row.of {
        case .folder:
            Button { act(.folder(row.path)) } label: { FileRow(row: row, marks: subject.agent) }
                .buttonStyle(.amuxPush)
                .contextMenu {
                    if !subject.agent {
                        Button {
                            act(.newAgent(row.path, inRepository: files.isInRepository(row.path) ?? false))
                        } label: {
                            Label(FilesWords.newAgentHere, icon: .plus)
                        }
                    }
                    copyPath(row.path)
                }
                .identified("folder.row", label: row.name, value: "folder")
        case .file:
            Button { act(.file(FileLink(path: row.path))) } label: { FileRow(row: row, marks: subject.agent) }
                .buttonStyle(.amuxPush)
                .contextMenu { copyPath(row.path) }
                .identified(
                    "folder.row", label: row.name,
                    value: row.changed.map { ReviewWords.delta($0.added, $0.removed) } ?? "file")
        case .other:
            FileRow(row: row, marks: false)
        case .loading:
            FilesLoading()
        case .empty, .cut, .problem:
            Text(verbatim: FilesWords.about(row.of, on: subject.device) ?? "")
                .designFont(.body, design)
                .foregroundStyle(design.inkMuted.color)
                .padding(.horizontal, design.metrics.gutter)
                .padding(.vertical, 13)
                .identified("folder.note")
        }
    }

    private func copyPath(_ path: String) -> some View {
        Button { UIPasteboard.general.string = path } label: { Label("Copy Path", icon: .copy) }
    }
}

/// A folder or a file in the folder that holds it.
private struct FileRow: View {
    @Environment(\.design) private var design
    @Environment(\.dynamicTypeSize) private var type
    @ScaledMetric(relativeTo: .body) private var padding: CGFloat = 5
    let row: FolderRow
    /// Say what the agent changed.
    let marks: Bool

    /// From the row's margin to its words.
    static let indent: CGFloat = 34

    private var folder: Bool { if case .folder = row.of { true } else { false } }
    private var plain: Bool { if case .other = row.of { false } else { !row.ignored } }

    var body: some View {
        // At the largest text sizes what changed goes under the name, which
        // has the width to itself.
        let layout = type.isAccessibilitySize
            ? AnyLayout(VStackLayout(alignment: .leading, spacing: 2)) : AnyLayout(HStackLayout(spacing: 10))
        HStack(spacing: 0) {
            Icon(folder ? .folder : .file, size: 20, fixed: true)
                .foregroundStyle(plain ? design.inkMuted.color : design.inkFaint.color)
                .frame(width: Self.indent, alignment: .leading)
            layout {
                HStack(spacing: 8) {
                    Text(verbatim: row.name)
                        .designFont(.body, design)
                        .foregroundStyle(plain ? design.ink.color : design.inkFaint.color)
                        .lineLimit(type.isAccessibilitySize ? 3 : 1)
                        .truncationMode(.middle)
                    if marks, row.changedInside {
                        Circle().fill(design.inkFaint.color).frame(width: 6, height: 6)
                            .accessibilityLabel("Changed inside")
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                if marks, let changed = row.changed {
                    Delta(added: changed.added, removed: changed.removed)
                        .designFont(.detail, design)
                        .monospacedDigit()
                }
            }
            if folder { Icon(.chevronRight, size: 14).foregroundStyle(design.inkFaint.color).padding(.leading, 10) }
        }
        .padding(.horizontal, design.metrics.gutter)
        .padding(.vertical, padding)
        .frame(maxWidth: .infinity, minHeight: 48, alignment: .leading)
        .contentShape(Rectangle())
        .accessibilityElement(children: .combine)
    }
}

/// Where a page is, from the folder at the top down: the last is the page
/// itself, and any before it goes there.
struct FileTrail: View {
    @Environment(\.design) private var design
    let crumbs: [FileCrumb]
    let go: (FileCrumb) -> Void

    var body: some View {
        ScrollView(.horizontal) {
            HStack(spacing: 2) {
                ForEach(Array(crumbs.enumerated()), id: \.offset) { index, crumb in
                    let last = index == crumbs.count - 1
                    if index > 0 {
                        Icon(.chevronRight, size: 11).foregroundStyle(design.inkFaint.color).accessibilityHidden(true)
                    }
                    Button { go(crumb) } label: {
                        Text(verbatim: crumb.name)
                            .designFont(.detail, design)
                            .foregroundStyle(last ? design.ink.color : design.inkMuted.color)
                            .lineLimit(1)
                            .padding(.horizontal, 4)
                            .frame(minHeight: 36)
                            .contentShape(Rectangle())
                    }
                    .buttonStyle(.amuxControl)
                    .allowsHitTesting(!last)
                    .identified("files.crumb", label: crumb.name, enabled: !last)
                }
            }
            .padding(.horizontal, design.metrics.gutter - 4)
        }
        .scrollIndicators(.hidden)
        .defaultScrollAnchor(.trailing)
        .defaultScrollAnchor(.leading, for: .alignment)
        .dynamicTypeSize(...DynamicTypeSize.accessibility2)
        .background(design.ground.color)
    }
}

/// The device has not answered yet.
struct FilesLoading: View {
    @Environment(\.design) private var design

    var body: some View {
        HStack(spacing: 10) {
            StateMark(state: .working)
            Text(FilesWords.loading).designFont(.body, design).foregroundStyle(design.inkMuted.color)
        }
        .padding(.horizontal, design.metrics.gutter)
        .padding(.vertical, 13)
        .accessibilityElement(children: .combine)
        .identified("files.loading")
    }
}

/// Why there is nothing to show, where it would have been.
struct FilesProblemNote: View {
    @Environment(\.design) private var design
    let problem: FilesProblem
    let device: String
    let folder: Bool

    var body: some View {
        let words = FilesWords.problem(problem, on: device, folder: folder)
        VStack(alignment: .leading, spacing: 6) {
            Text(verbatim: words)
                .designFont(.bodyEmphasis, design)
                .foregroundStyle(design.ink.color)
            if let detail = FilesWords.detail(problem) {
                Text(verbatim: detail).designFont(.body, design).foregroundStyle(design.inkMuted.color)
            }
        }
        .fixedSize(horizontal: false, vertical: true)
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.horizontal, design.metrics.gutter)
        .padding(.top, Space.m)
        .accessibilityElement(children: .combine)
        .identified("files.problem", label: words)
    }
}

/// What a search found: the files whose names match, then the lines that do
/// under the file each is in. With nothing typed, what the agent changed and
/// what was opened lately.
struct FilesFoundList: View {
    enum Act {
        case open(FoundFile)
        case line(String, UInt32)
        /// Every line found in a file, rather than the first few.
        case more(String)
    }

    @Environment(\.design) private var design
    @Environment(\.dynamicTypeSize) private var type
    let found: FilesFound?
    let words: String
    let subject: FilesSubject
    let act: (Act) -> Void

    var body: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 0) {
                if let found {
                    if found.words.isEmpty {
                        files(FilesWords.changed, found.files)
                    } else {
                        let more = found.filesTotal > UInt32(found.files.count)
                        files(
                            FilesWords.files, found.files,
                            count: more ? FilesWords.count(found.filesTotal, more: found.filesMore) : nil)
                    }
                    files(FilesWords.lately, found.lately)
                    if !found.text.isEmpty {
                        ListHeading(
                            title: FilesWords.inFiles, count: FilesWords.count(found.linesTotal, more: found.linesMore))
                        ForEach(found.text, id: \.path) { lines($0) }
                    }
                    if let problem = found.problem {
                        FilesProblemNote(problem: problem, device: subject.device, folder: true)
                    } else if found.searching {
                        FilesLoading()
                    } else if nothing(found) {
                        Text(FilesWords.nothing)
                            .designFont(.body, design)
                            .foregroundStyle(design.inkMuted.color)
                            .padding(.horizontal, design.metrics.gutter)
                            .padding(.top, Space.l)
                            .identified("files.nothing")
                    }
                } else if !words.isEmpty {
                    FilesLoading()
                }
            }
            .padding(.bottom, Space.m)
        }
        .scrollDismissesKeyboard(.immediately)
        .scrollIndicators(.hidden)
        .accessibilityElement(children: .contain)
        .reported("files.found", value: found?.words)
    }

    private func nothing(_ found: FilesFound) -> Bool {
        !found.words.isEmpty && found.files.isEmpty && found.text.isEmpty
    }

    @ViewBuilder
    private func files(_ title: String, _ files: [FoundFile], count: String? = nil) -> some View {
        if !files.isEmpty {
            ListHeading(title: title, count: count)
            ForEach(Array(files.enumerated()), id: \.element.path) { index, file in
                if index > 0 { RowRule(leading: design.metrics.gutter) }
                Button { act(.open(file)) } label: { name(file) }
                    .buttonStyle(.amuxPush)
                    .identified("files.found.file", label: file.path)
            }
        }
    }

    private func name(_ file: FoundFile) -> some View {
        HStack(spacing: 10) {
            VStack(alignment: .leading, spacing: 1) {
                LitText(file.name, .body).lineLimit(type.isAccessibilitySize ? 3 : 1).truncationMode(.middle)
                if !file.place.allSatisfy({ $0.text.isEmpty }) {
                    LitText(file.place, .caption, ink: design.inkMuted).lineLimit(1).truncationMode(.middle)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            if let changed = file.changed {
                Delta(added: changed.added, removed: changed.removed).designFont(.detail, design).monospacedDigit()
            }
            if file.folder { Icon(.chevronRight, size: 14).foregroundStyle(design.inkFaint.color) }
        }
        .padding(.horizontal, design.metrics.gutter)
        .padding(.vertical, 6)
        .frame(maxWidth: .infinity, minHeight: 52, alignment: .leading)
        .contentShape(Rectangle())
        .accessibilityElement(children: .combine)
    }

    @ViewBuilder
    private func lines(_ file: FoundText) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 8) {
            Text(verbatim: file.name).designFont(.detail, design).foregroundStyle(design.ink.color).layoutPriority(1)
            Text(verbatim: file.place).designFont(.caption, design).foregroundStyle(design.inkFaint.color)
                .truncationMode(.head)
                .frame(maxWidth: .infinity, alignment: .leading)
            Text(verbatim: (UInt32(file.lines.count) + file.more).formatted())
                .designFont(.caption, design).monospacedDigit().foregroundStyle(design.inkFaint.color)
        }
        .lineLimit(1)
        .padding(.horizontal, design.metrics.gutter)
        .padding(.top, 12)
        .padding(.bottom, 4)
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(.isHeader)
        ForEach(file.lines, id: \.line) { line in
            Button { act(.line(file.path, line.line)) } label: {
                HStack(alignment: .firstTextBaseline, spacing: 10) {
                    Text(verbatim: "\(line.line)")
                        .designFont(.monoSmall, design)
                        .foregroundStyle(design.inkFaint.color)
                        .frame(minWidth: 34, alignment: .trailing)
                    LitText(line.runs, .monoSmall).lineLimit(1).truncationMode(.tail)
                        .frame(maxWidth: .infinity, alignment: .leading)
                }
                .padding(.horizontal, design.metrics.gutter)
                .padding(.vertical, 8)
                .frame(minHeight: 40)
                .contentShape(Rectangle())
            }
            .buttonStyle(.amuxPush)
            .identified("files.found.line", label: line.runs.map(\.text).joined(), value: "\(line.line)")
        }
        if file.more > 0 {
            Button { act(.more(file.path)) } label: {
                Text(verbatim: FilesWords.moreFound(file.more))
                    .designFont(.detail, design)
                    .foregroundStyle(design.inkMuted.color)
                    .padding(.leading, design.metrics.gutter + 44)
                    .frame(maxWidth: .infinity, minHeight: 40, alignment: .leading)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.amuxPush)
            .identified("files.found.more", label: file.path)
        }
    }
}
