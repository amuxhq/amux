import AmuxCore
import AmuxDesign
import AmuxWords
import SwiftUI
import UIKit

/// A file's prose, drawn by the views the chat draws an agent's with.
struct FileProse: UIViewRepresentable {
    let markdown: Markdown
    let theme: IOSFeedTheme
    let highlighting: CodeHighlighting
    let open: (FileLink) -> Void

    final class Host: UIView, IOSFileOpening {
        let prose = IOSProseBlockListView(blockSpacing: 12)
        var openFile: (FileLink) -> Void = { _ in }
        func open(file: FileLink) { openFile(file) }

        override init(frame: CGRect) {
            super.init(frame: frame)
            addSubview(prose)
        }

        @available(*, unavailable)
        required init?(coder: NSCoder) { fatalError("not drawn from a nib") }

        override func layoutSubviews() {
            super.layoutSubviews()
            prose.frame = bounds
        }
    }

    func makeUIView(context: Context) -> Host { Host() }

    func updateUIView(_ host: Host, context: Context) {
        host.openFile = open
        host.prose.configure(
            blocks: markdown.blocks, streaming: false, muted: false, highlighting: highlighting, theme: theme)
        host.prose.setNeedsLayout()
    }

    func sizeThatFits(_ proposal: ProposedViewSize, uiView host: Host, context: Context) -> CGSize? {
        guard let width = proposal.width, width > 0, width.isFinite else { return nil }
        return CGSize(width: width, height: host.prose.preferredHeight(forWidth: width))
    }
}

/// A file's lines, numbered, wrapped and coloured.
struct FileLines: UIViewRepresentable {
    let text: String
    let path: String
    let line: UInt32?
    let lastLine: UInt32?
    let theme: IOSFeedTheme
    let highlighting: CodeHighlighting

    func makeUIView(context: Context) -> FileTextView { FileTextView() }

    func updateUIView(_ view: FileTextView, context: Context) {
        view.show(self)
    }
}

/// The text view a file is read in. Its words can be selected across lines
/// and searched.
@MainActor
final class FileTextView: UITextView {
    let numbered = NumberedLines()
    private let held = NSTextStorage()
    private var shown: (text: String, path: String, theme: ObjectIdentifier)?
    private var colouring: Task<Void, Never>?
    /// The line to open on, until the view has a size to open it in.
    private var opening: Int?

    init() {
        let container = NSTextContainer(size: CGSize(width: 100, height: CGFloat.greatestFiniteMagnitude))
        container.widthTracksTextView = true
        container.lineFragmentPadding = 0
        numbered.addTextContainer(container)
        held.addLayoutManager(numbered)
        super.init(frame: .zero, textContainer: container)
        backgroundColor = .clear
        isEditable = false
        isFindInteractionEnabled = true
        alwaysBounceVertical = true
        dataDetectorTypes = []
        textContainerInset = UIEdgeInsets(top: 4, left: 4, bottom: 32, right: 12)
        accessibilityIdentifier = "file.lines"
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not drawn from a nib") }

    func show(_ lines: FileLines) {
        let theme = lines.theme
        let key = (text: lines.text, path: lines.path, theme: ObjectIdentifier(theme))
        if let shown, shown.theme == key.theme, shown.path == key.path, shown.text == key.text { return }
        let first = shown == nil
        shown = key
        numbered.look = NumberedLines.Look(
            font: theme.monoSmallFont, ink: theme.inkFaintColor, namedInk: theme.inkColor,
            tint: theme.accentColor.withAlphaComponent(0.14))
        numbered.count(lines.text, named: lines.line, to: lines.lastLine)
        draw(lines, nil)
        if first { opening = numbered.named?.lowerBound }
        colouring?.cancel()
        colouring = Task { [weak self] in
            await lines.highlighting.follow(.file(path: lines.path, text: lines.text)) { code in
                if let code { self?.draw(lines, code) }
            }
        }
        setNeedsLayout()
    }

    /// Sets the text, keeping the reader where they are: colours come after
    /// the words, and a file read again is mostly the one it was.
    private func draw(_ lines: FileLines, _ code: HighlightedCode?) {
        let offset = contentOffset
        let theme = lines.theme
        held.setAttributedString(NativeText.highlightedCode(
            lines.text, highlighted: code, font: theme.monoSmallFont, baseInk: theme.inkColor, lineSpacing: 2,
            paragraphStyle: numbered.paragraphStyle, colour: { theme.tokenColor($0) }))
        guard opening == nil, offset.y > 0 else { return }
        numbered.ensureLayout(
            forBoundingRect: CGRect(x: 0, y: 0, width: bounds.width, height: offset.y + bounds.height),
            in: textContainer)
        place(at: offset.y)
    }

    /// Scrolls to `top`. The first move there has the text view measure its
    /// words again, now that more of them are laid out, and go back to the
    /// place it had kept; the second finds the size settled and stays.
    private func place(at top: CGFloat) {
        let target = CGPoint(x: 0, y: top)
        contentOffset = target
        if abs(contentOffset.y - top) > 1 { contentOffset = target }
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        guard let line = opening, bounds.width > 0, bounds.height > 0 else { return }
        opening = nil
        // Every line above is laid out to know where this one is.
        numbered.ensureLayout(
            forCharacterRange: NSRange(location: 0, length: min(numbered.starts[line - 1] + 1, held.length)))
        guard let rect = numbered.rect(ofLine: line) else { return }
        // A third of the way down, so what leads up to it is in view.
        let top = rect.minY + textContainerInset.top - bounds.height / 3
        place(at: max(-adjustedContentInset.top, top))
    }
}
