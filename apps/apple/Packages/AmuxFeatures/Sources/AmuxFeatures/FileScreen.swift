import AmuxCore
import AmuxDesign
import AmuxWords
import QuickLook
import SwiftUI
import UniformTypeIdentifiers

/// A file on an agent's computer, read there when the page opens: code as
/// coloured, numbered lines opened on the one the agent named, prose as the
/// chat draws it, a picture as itself. Lines wrap, since a phone has no room
/// to scroll both ways.
///
/// Its whole path is at the top: an agent's short path says little about
/// which copy of a file it is.
public struct FileScreen: View {
    @Environment(\.design) private var design
    @Environment(\.codeHighlighting) private var highlighting
    @Environment(\.dynamicTypeSize) private var typeSize
    @Bindable var file: OpenFile
    /// Opens a file this one links to.
    let open: (FileLink) -> Void
    /// A picture opened to its full size.
    @State private var preview: URL?

    public init(file: OpenFile, open: @escaping (FileLink) -> Void) {
        self.file = file
        self.open = open
    }

    public var body: some View {
        ZStack(alignment: .top) {
            Ground()
            if file.page != nil {
                VStack(spacing: 0) {
                    about
                    content
                }
            } else if let failure = file.failure {
                failed(failure)
            } else {
                PagePlaceholder(.waiting(String(localized: "Reading the file")), identifier: "file")
            }
        }
        .navigationTitle(file.name)
        .backBar()
        .toolbar { bar }
        .quickLookPreview($preview)
        .task { if file.page == nil, file.failure == nil { await file.read() } }
        .accessibilityElement(children: .contain)
        .reported("file", value: file.page?.path ?? file.failure ?? "reading")
    }

    @ToolbarContentBuilder
    private var bar: some ToolbarContent {
        if let shared = SharedFile(file) {
            ToolbarItem(placement: .topBarTrailing) {
                ShareLink(item: shared, preview: SharePreview(file.name)) {
                    Image(systemName: "square.and.arrow.up").foregroundStyle(design.ink.color)
                }
                .accessibilityLabel("Share")
                .identified("file.share", label: String(localized: "Share"))
            }
        }
        ToolbarItem(placement: .topBarTrailing) {
            Button { Task { await file.read() } } label: {
                Image(systemName: "arrow.clockwise").foregroundStyle(design.ink.color)
            }
            .disabled(file.reading)
            .accessibilityLabel("Read Again")
            .identified("file.again", label: String(localized: "Read Again"))
        }
    }

    /// Where the file is, what is not shown of it, and the switch between
    /// prose and its source.
    private var about: some View {
        VStack(alignment: .leading, spacing: Space.s) {
            Text(verbatim: file.path)
                .designFont(.monoSmall, design)
                .foregroundStyle(design.inkMuted.color)
                .textSelection(.enabled)
                .fixedSize(horizontal: false, vertical: true)
                .identified("file.path", value: file.path)
            if let page = file.page, page.cut, file.text != nil {
                Text(ChatWords.fileCut(page))
                    .designFont(.caption, design)
                    .foregroundStyle(design.inkMuted.color)
                    .identified("file.cut")
            }
            if file.hasSource {
                Picker(String(localized: "View"), selection: $file.source) {
                    Text("Preview").tag(false)
                    Text("Source").tag(true)
                }
                .pickerStyle(.segmented)
                .identified("file.view", value: file.source ? "source" : "preview")
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.horizontal, design.metrics.gutter)
        .padding(.vertical, Space.s)
    }

    @ViewBuilder
    private var content: some View {
        let theme = IOSFeedTheme.of(design: design, dynamicTypeSize: typeSize)
        if let lines = file.lines {
            FileLines(
                text: lines, path: file.path, line: file.page?.line, lastLine: file.page?.lastLine,
                theme: theme, highlighting: highlighting)
                .ignoresSafeArea(edges: .bottom)
        } else if let prose = file.prose {
            ScrollView {
                FileProse(markdown: prose, theme: theme, highlighting: highlighting) { open(file.link($0)) }
                    .padding(.horizontal, design.metrics.gutter)
                    .padding(.vertical, Space.m)
            }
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
            Text(ChatWords.fileNotShown(page))
                .designFont(.body, design)
                .foregroundStyle(design.inkMuted.color)
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.horizontal, design.metrics.gutter)
                .identified("file.other")
        }
    }

    private func failed(_ reason: String) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            Text("Couldn’t open this file")
                .designFont(.screenTitle, design)
                .foregroundStyle(design.ink.color)
            Text(reason)
                .designFont(.detail, design)
                .foregroundStyle(design.removed.color)
                .textSelection(.enabled)
        }
        .fixedSize(horizontal: false, vertical: true)
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.horizontal, design.metrics.gutter)
        .padding(.top, Space.l)
        .identified("file.failure", value: reason)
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
