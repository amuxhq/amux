import AmuxValues
import AmuxWords
import AppKit
import SwiftUI

/// The File tab: a file the agent named, read off its device when it opens.
/// Code is coloured, numbered lines opened on the one named, prose is drawn
/// as the chat draws it, and a picture is itself. The chat stays beside it.
public struct FilePane: View {
    @Environment(\.codeHighlighting) private var highlighting
    @Bindable var file: OpenFile
    let reading: FileReading
    /// Opens a file this one links to, in its place.
    let open: @MainActor (FileLink) -> Void
    /// What this Mac can do with the file itself; nil when the file is on
    /// another device.
    let here: Here?

    public struct Here {
        let edit: @MainActor (String) -> Void
        let reveal: @MainActor (String) -> Void

        public init(edit: @escaping @MainActor (String) -> Void, reveal: @escaping @MainActor (String) -> Void) {
            self.edit = edit
            self.reveal = reveal
        }
    }

    public init(
        file: OpenFile, reading: FileReading, open: @escaping @MainActor (FileLink) -> Void, here: Here?
    ) {
        self.file = file
        self.reading = reading
        self.open = open
        self.here = here
    }

    public var body: some View {
        VStack(spacing: 0) {
            WindowBar(leading: 12) { bar }
            if let page = file.page, page.cut, file.text != nil {
                Text(ChatWords.fileCut(page))
                    .font(.ui(.meta))
                    .foregroundStyle(Palette.textSecondary)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.horizontal, 12)
                    .padding(.vertical, 8)
                    .overlay(alignment: .bottom) { Rectangle().fill(Palette.line).frame(height: 1) }
            }
            content.frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        }
        .task { if file.page == nil, file.failure == nil { await file.read() } }
        // Another file is another page: its own scroll and its own read.
        .id(ObjectIdentifier(file))
    }

    @ViewBuilder private var bar: some View {
        // Cut at its head, where the folders everything shares are; whole
        // under the pointer.
        Text(verbatim: file.path)
            .font(.mono(.meta))
            .foregroundStyle(Palette.textSecondary)
            .lineLimit(1)
            .truncationMode(.head)
            .textSelection(.enabled)
            .help(file.path)
        Spacer(minLength: 6)
        if file.reading { ProgressView().controlSize(.mini) }
        if file.hasSource {
            BarButton(
                symbol: .code, help: file.source ? "Show preview" : "Show source", active: file.source, size: 15
            ) { file.source.toggle() }
        }
        BarButton(symbol: .refreshCw, help: "Read again", size: 14, disabled: file.reading) {
            Task { await file.read() }
        }
        if let here, let path = file.page?.path {
            if file.text != nil {
                BarButton(symbol: .externalLink, help: "Open in editor", size: 15) { here.edit(path) }
            } else {
                BarButton(symbol: .folder, help: "Show in Finder", size: 15) { here.reveal(path) }
            }
        }
    }

    @ViewBuilder private var content: some View {
        if let lines = file.lines {
            KeptView(view: reading.lines) {
                $0.show(FileLines(
                    text: lines, path: file.path, line: file.page?.line, lastLine: file.page?.lastLine,
                    highlighting: highlighting))
            }
        } else if let prose = file.prose {
            KeptScroll(reading: reading) {
                MacProse(markdown: prose, highlighting: highlighting, open: open)
                    .padding(.horizontal, 16)
                    .padding(.vertical, 14)
            }
        } else if case .image(_, let bytes) = file.page?.body, let image = NSImage(data: bytes) {
            KeptScroll(reading: reading) {
                Image(nsImage: image)
                    .resizable()
                    .scaledToFit()
                    .frame(maxWidth: image.size.width)
                    .frame(maxWidth: .infinity)
                    .padding(16)
                    .accessibilityLabel(file.name)
            }
        } else if let page = file.page {
            note(ChatWords.fileNotShown(page), ink: Palette.textSecondary)
        } else if let failure = file.failure {
            note(failure, ink: Palette.failure)
        }
    }

    private func note(_ words: String, ink: Color) -> some View {
        Text(words)
            .font(.ui(.body))
            .foregroundStyle(ink)
            .textSelection(.enabled)
            .padding(16)
    }
}

/// A file as its reader has it, kept while another tab or chat shows.
@MainActor
public final class FileReading {
    let lines = FileTextView()
    /// How far down its prose, or its picture, is scrolled.
    fileprivate var top: CGFloat = 0

    public init() {}
}

/// A scroll view come back to where it was left.
private struct KeptScroll<Content: View>: View {
    let reading: FileReading
    @ViewBuilder let content: Content
    @State private var position: ScrollPosition

    init(reading: FileReading, @ViewBuilder content: () -> Content) {
        self.reading = reading
        self.content = content()
        _position = State(initialValue: ScrollPosition(y: reading.top))
    }

    var body: some View {
        ScrollView { content }
            .scrollPosition($position)
            .onScrollGeometryChange(for: CGFloat.self) { $0.contentOffset.y } action: { _, top in reading.top = top }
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

/// A file's lines, numbered, wrapped and coloured.
struct FileLines {
    let text: String
    let path: String
    let line: UInt32?
    let lastLine: UInt32?
    let highlighting: CodeHighlighting
}

/// The scrolling text view a file is read in. Its words can be selected
/// across lines.
@MainActor
final class FileTextView: NSScrollView {
    let numbered = NumberedLines()
    let words: NSTextView
    private let held = NSTextStorage()
    private var shown: (text: String, path: String)?
    private var colouring: Task<Void, Never>?
    /// The line to open on, until the view has a size to open it in. A file
    /// with none named opens on its first: left alone, the text view slides
    /// past its top margin when a scroll bar that takes room narrows it.
    private var opening: Int?

    init() {
        let container = NSTextContainer(size: NSSize(width: 100, height: CGFloat.greatestFiniteMagnitude))
        container.widthTracksTextView = true
        container.lineFragmentPadding = 0
        numbered.addTextContainer(container)
        held.addLayoutManager(numbered)
        words = PreviewlessTextView(frame: .zero, textContainer: container)
        super.init(frame: .zero)
        words.isEditable = false
        words.isRichText = true
        words.drawsBackground = false
        words.isVerticallyResizable = true
        words.isHorizontallyResizable = false
        words.autoresizingMask = [.width]
        words.maxSize = NSSize(width: CGFloat.greatestFiniteMagnitude, height: CGFloat.greatestFiniteMagnitude)
        words.textContainerInset = NSSize(width: 6, height: 8)
        words.setAccessibilityIdentifier("file.lines")
        drawsBackground = false
        hasVerticalScroller = true
        autohidesScrollers = true
        documentView = words
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not drawn from a nib") }

    func show(_ lines: FileLines) {
        if let shown, shown.path == lines.path, shown.text == lines.text { return }
        let first = shown == nil
        shown = (lines.text, lines.path)
        numbered.look = NumberedLines.Look(
            font: MacFeedTypography.metaMono, ink: Palette.nsTextTertiary, namedInk: Palette.nsText,
            tint: Palette.nsAccent.withAlphaComponent(0.14))
        numbered.count(lines.text, named: lines.line, to: lines.lastLine)
        draw(lines, nil)
        if first { opening = numbered.named?.lowerBound ?? 1 }
        colouring?.cancel()
        colouring = Task { [weak self] in
            await lines.highlighting.follow(.file(path: lines.path, text: lines.text)) { code in
                if let code { self?.draw(lines, code) }
            }
        }
        needsLayout = true
    }

    /// Sets the text, keeping the reader where they are: colours come after
    /// the words, and a file read again is mostly the one it was.
    private func draw(_ lines: FileLines, _ code: HighlightedCode?) {
        let top = contentView.bounds.origin
        held.setAttributedString(NativeText.highlightedCode(
            lines.text, highlighted: code, font: MacFeedTypography.metaMono, baseInk: Palette.nsText, lineSpacing: 2,
            paragraphStyle: numbered.paragraphStyle, colour: { Palette.nsSyntax($0) }))
        guard opening == nil, top.y > 0, let container = words.textContainer else { return }
        numbered.ensureLayout(
            forBoundingRect: CGRect(x: 0, y: 0, width: bounds.width, height: top.y + bounds.height), in: container)
        go(to: top.y)
    }

    private func go(to y: CGFloat) {
        words.sizeToFit()
        contentView.scroll(to: NSPoint(x: 0, y: max(0, min(y, words.frame.height - contentView.bounds.height))))
        reflectScrolledClipView(contentView)
    }

    override func layout() {
        super.layout()
        guard let line = opening, contentView.bounds.width > 0, contentView.bounds.height > 0 else { return }
        opening = nil
        // Every line above is laid out to know where this one is.
        numbered.ensureLayout(
            forCharacterRange: NSRange(location: 0, length: min(numbered.starts[line - 1] + 1, held.length)))
        guard let rect = numbered.rect(ofLine: line) else { return }
        // A third of the way down, so what leads up to it is in view.
        go(to: rect.minY + words.textContainerInset.height - contentView.bounds.height / 3)
    }
}
