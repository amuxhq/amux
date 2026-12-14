import AmuxCore
import AmuxDesign
import AmuxWords
import SwiftUI
import UniformTypeIdentifiers

/// What a file's page asks of whoever pushed it.
public struct FileActions {
    /// A file this one links to.
    let open: (FileLink) -> Void
    /// A folder above it, from its trail.
    let folder: (String) -> Void
    /// Names the lines in the agent's message; nil where there is no agent
    /// to write to.
    let addToMessage: ((FilePage, ClosedRange<Int>) -> Void)?
    /// The file in the agent's review, by its path on the device.
    let review: ((FilePage) -> Void)?

    public init(
        open: @escaping (FileLink) -> Void = { _ in }, folder: @escaping (String) -> Void = { _ in },
        addToMessage: ((FilePage, ClosedRange<Int>) -> Void)? = nil, review: ((FilePage) -> Void)? = nil
    ) {
        self.open = open
        self.folder = folder
        self.addToMessage = addToMessage
        self.review = review
    }
}

/// A file on a device, read there when the page opens: code as coloured,
/// numbered lines opened on the one that was named, prose as the chat draws
/// it, a picture as itself. Lines wrap, since a phone has no room to scroll
/// both ways, and two fingers set their size.
///
/// A tap on a line's number picks it and a tap on another stretches to it;
/// the foot then puts them in the agent's message.
public struct FileScreen: View {
    @Environment(\.design) private var design
    @Environment(\.codeHighlighting) private var highlighting
    @Environment(\.dynamicTypeSize) private var typeSize
    @AppStorage(CodeSize.key) private var kept = 0.0
    @Bindable var file: OpenFile
    /// What the agent changed in it.
    let marks: FileMarks?
    let subject: FilesSubject
    let actions: FileActions
    /// A picture opened to its full size.
    @State private var preview: URL?
    @State private var screen: CGFloat?
    /// The function or type being read.
    @State private var scope: String?

    public init(file: OpenFile, marks: FileMarks? = nil, subject: FilesSubject, actions: FileActions = FileActions()) {
        self.file = file
        self.marks = marks
        self.subject = subject
        self.actions = actions
    }

    public var body: some View {
        ZStack(alignment: .top) {
            Ground()
            VStack(spacing: 0) {
                if let crumbs = file.page?.crumbs, crumbs.count > 1 {
                    FileTrail(crumbs: crumbs) { actions.folder($0.path) }
                }
                if file.page != nil {
                    about
                    content
                } else if let problem = file.problem {
                    ScrollView { FilesProblemNote(problem: problem, device: subject.device, folder: false) }
                        .refreshable { await file.read() }
                } else {
                    FilesLoading()
                }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        }
        .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { screen = $0 }
        .overlay(alignment: .bottom) { foot }
        .backBar()
        .toolbar { bar }
        .attachmentPreview($preview)
        .task { if file.page == nil, file.problem == nil { await file.read() } }
        .accessibilityElement(children: .contain)
        .reported("file", value: file.page?.path ?? (file.problem == nil ? "reading" : "problem"))
    }

    // MARK: - The bar

    private var changed: LinesChanged? { marks?.changed.flatMap { $0.isCounted ? $0 : nil } }
    private var reading: String? { file.lines == nil ? nil : scope }
    private var reviews: Bool { changed != nil && actions.review != nil }

    @ToolbarContentBuilder
    private var bar: some ToolbarContent {
        ToolbarItem(placement: .topBarLeading) {
            BarTitle(title: file.name, screen: screen, buttons: shared == nil && !reviews ? 1 : 2) {
                HStack(spacing: Space.s) {
                    if let changed { Delta(added: changed.added, removed: changed.removed) }
                    if let reading {
                        Text(verbatim: reading)
                    } else if changed == nil {
                        Text(verbatim: subject.device)
                    }
                }
            }
            .accessibilityElement(children: .combine)
            .accessibilityAddTraits(.isHeader)
            .identified(
                "file.title", label: file.name,
                value: [changed.map { ReviewWords.delta($0.added, $0.removed) }, reading ?? (changed == nil ? subject.device : nil)]
                    .compactMap { $0 }.joined(separator: " "))
        }
        // A changed file leads to its change; any other goes to another app.
        if reviews, let page = file.page {
            ToolbarItem(placement: .topBarTrailing) {
                BarButton(.review, label: FilesWords.showInReview, identifier: "file.review") { actions.review?(page) }
            }
        } else if let shared {
            ToolbarItem(placement: .topBarTrailing) { share(shared) { Icon(.share, fixed: true).foregroundStyle(design.ink.color) } }
        }
        ToolbarItem(placement: .topBarTrailing) { more }
    }

    private var shared: SharedFile? { SharedFile(file) }

    private func share(_ shared: SharedFile, @ViewBuilder label: () -> some View) -> some View {
        ShareLink(item: shared, preview: SharePreview(file.name), label: label)
            .accessibilityLabel("Share")
            .identified("file.share", label: String(localized: "Share"))
    }

    private var more: some View {
        Menu {
            Button { Task { await file.read() } } label: { Label(FilesWords.refresh, icon: .refreshCw) }
            Button { UIPasteboard.general.string = file.path } label: { Label("Copy Path", icon: .copy) }
            if reviews, let shared { share(shared) { Label("Share", icon: .share) } }
        } label: {
            Icon(.ellipsis, fixed: true)
                .foregroundStyle(design.ink.color)
                .accessibilityLabel("More")
        }
        .accessibilityLabel("More")
        .identified("file.more", label: String(localized: "More"))
    }

    // MARK: - The file

    /// What is not shown of it, and the switch between prose and its source.
    @ViewBuilder
    private var about: some View {
        let cut = file.page.flatMap { $0.cut && file.text != nil ? $0 : nil }
        if cut != nil || file.hasSource || file.problem != nil {
            VStack(alignment: .leading, spacing: Space.s) {
                if let problem = file.problem {
                    Text(FilesWords.notReadAgain(problem, on: subject.device))
                        .designFont(.caption, design)
                        .foregroundStyle(design.removed.color)
                        .identified("file.notReadAgain")
                }
                if file.hasSource {
                    Picker(String(localized: "View"), selection: $file.source) {
                        Text("Preview").tag(false)
                        Text("Source").tag(true)
                    }
                    .pickerStyle(.segmented)
                    .identified("file.view", value: file.source ? "source" : "preview")
                }
                if let cut {
                    Text(FilesWords.cut(cut))
                        .designFont(.caption, design)
                        .foregroundStyle(design.inkMuted.color)
                        .identified("file.cut")
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.horizontal, design.metrics.gutter)
            .padding(.vertical, Space.s)
        }
    }

    @ViewBuilder
    private var content: some View {
        let size = CodeSize.drawn(kept, at: typeSize)
        if let lines = file.lines {
            FileLines(
                text: lines, file: file, marks: marks, size: size, design: design, type: typeSize,
                highlighting: highlighting, scope: $scope)
                .ignoresSafeArea(edges: .bottom)
        } else if let prose = file.prose {
            ScrollView {
                FileProse(
                    markdown: prose, theme: .of(design: design, dynamicTypeSize: typeSize, scale: size / CodeSize.drawn(0, at: typeSize)),
                    highlighting: highlighting, size: size, open: actions.open)
                    .padding(.horizontal, design.metrics.gutter)
                    .padding(.vertical, Space.m)
            }
            .refreshable { await file.read() }
        } else if case .image(_, let bytes) = file.page?.body, let image = UIImage(data: bytes) {
            Button { preview = Self.copied(bytes, name: file.name) } label: {
                Image(uiImage: image).resizable().scaledToFit()
                    .frame(maxWidth: min(image.size.width, 1200))
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
            }
            .buttonStyle(.plain)
            .padding(design.metrics.gutter)
            .accessibilityLabel(file.name)
            .identified("file.image", label: file.name)
        } else if let page = file.page {
            ScrollView {
                Text(FilesWords.notShown(page))
                    .designFont(.body, design)
                    .foregroundStyle(design.inkMuted.color)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.horizontal, design.metrics.gutter)
                    .padding(.top, Space.m)
                    .identified("file.other")
            }
            .refreshable { await file.read() }
        }
    }

    /// What can be done with the lines picked.
    private var foot: some View {
        picked.frame(maxWidth: .infinity).modifier(FootFade(shown: file.picked != nil && file.lines != nil))
    }

    private static let picking = (lines: "file.picked", clear: "file.unpick", act: "file.add")

    @ViewBuilder
    private var picked: some View {
        if let lines = file.picked, file.lines != nil, let page = file.page {
            if let add = actions.addToMessage {
                PickedBar(
                    words: FilesWords.lines(lines), action: FilesWords.addToMessage, identifiers: Self.picking,
                    clear: file.unpick
                ) { add(page, lines) }
            } else {
                PickedBar(
                    words: FilesWords.lines(lines), action: FilesWords.copy, identifiers: Self.picking,
                    clear: file.unpick
                ) {
                    UIPasteboard.general.string = file.pickedText
                    file.unpick()
                }
            }
        }
    }

    /// A copy the system's viewer can open, in a folder of its own so two
    /// files of one name do not meet.
    private static func copied(_ bytes: Data, name: String) -> URL? {
        let folder = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
        let copy = folder.appending(path: name)
        do {
            try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
            try bytes.write(to: copy)
            return copy
        } catch {
            return nil
        }
    }
}

/// The file as another app takes it, under its own name.
struct SharedFile: Transferable {
    let name: String
    let bytes: Data

    /// None for a file the page holds only the start of, or nothing of:
    /// what went out under its name would not be it.
    @MainActor
    init?(_ file: OpenFile) {
        guard let page = file.page, !page.cut else { return nil }
        name = page.name
        switch page.body {
        case .text(let text): bytes = Data(text.utf8)
        case .prose(let markdown): bytes = Data(markdown.source.utf8)
        case .image(_, let picture): bytes = picture
        case .other: return nil
        }
    }

    static var transferRepresentation: some TransferRepresentation {
        DataRepresentation(exportedContentType: .data) { $0.bytes }
            .suggestedFileName { $0.name }
    }
}
