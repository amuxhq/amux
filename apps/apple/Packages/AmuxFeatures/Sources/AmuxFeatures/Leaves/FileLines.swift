import AmuxCore
import AmuxDesign
import AmuxReview
import AmuxWords
import SwiftUI
import UIKit

/// A file's prose, drawn by the views the chat draws an agent's with.
struct FileProse: UIViewRepresentable {
    let markdown: Markdown
    let theme: IOSFeedTheme
    let highlighting: CodeHighlighting
    /// The size the person's code is, which two fingers set here too.
    let size: CGFloat
    let open: (FileLink) -> Void

    final class Host: UIView, IOSFileOpening {
        let prose = IOSProseBlockListView()
        var size: CGFloat = CodeSize.usual
        var openFile: (FileLink) -> Void = { _ in }
        func open(file: FileLink) { openFile(file) }

        override init(frame: CGRect) {
            super.init(frame: frame)
            addSubview(prose)
            addGestureRecognizer(CodePinch(size: { [unowned self] in size }))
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
        host.size = size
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
    let file: OpenFile
    let marks: FileMarks?
    let size: CGFloat
    let design: Design
    let type: DynamicTypeSize
    let highlighting: CodeHighlighting
    /// Told the function or type the line at the top of the page is in.
    var scope: Binding<String?> = .constant(nil)

    func makeUIView(context: Context) -> FileTextView { FileTextView() }

    func updateUIView(_ view: FileTextView, context: Context) {
        view.show(self, picked: file.picked)
    }
}

/// The text view a file is read in. Its words can be selected across lines
/// and searched, a tap on its numbers picks whole lines, and pulling it down
/// reads the file again.
@MainActor
final class FileTextView: UITextView, UIGestureRecognizerDelegate {
    let numbered = NumberedLines()
    private let held = NSTextStorage()
    private var shown: FileLines?
    private var colours: HighlightedCode?
    private(set) var colouring: Task<Void, Never>?
    /// The line to show once the view has a size, and how far down the page:
    /// the top, unless a link named it, when what leads up to it shows.
    private var going: (line: Int, under: CGFloat)?
    /// The line at the top of the page, and how much of it is above.
    private var place = (line: 1, past: CGFloat(0))
    private var width: CGFloat = 0
    /// The function or type last said to be at the top of the page.
    private var scope: String?

    private static let margin: CGFloat = 8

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
        // Room under the last line for what the picked lines bring up.
        textContainerInset = UIEdgeInsets(top: Self.margin, left: 0, bottom: 72, right: 0)
        accessibilityIdentifier = "file.lines"
        let tap = UITapGestureRecognizer(target: self, action: #selector(tapped(_:)))
        tap.delegate = self
        addGestureRecognizer(tap)
        addGestureRecognizer(CodePinch(size: { [unowned self] in shown.map(\.size) ?? CGFloat(CodeSize.usual) }))
        let refresh = UIRefreshControl()
        refresh.addAction(
            UIAction { [weak self, weak refresh] _ in
                Task {
                    await self?.shown?.file.read()
                    refresh?.endRefreshing()
                }
            }, for: .valueChanged)
        refreshControl = refresh
        registerForTraitChanges([UITraitUserInterfaceStyle.self]) { (view: FileTextView, _) in
            view.going = view.going ?? (view.place.line, 0)
            view.draw()
            view.setNeedsLayout()
        }
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not drawn from a nib") }

    func show(_ lines: FileLines, picked: ClosedRange<Int>?) {
        let before = shown
        shown = lines
        if numbered.picked != picked || numbered.marks != lines.marks {
            numbered.picked = picked
            numbered.marks = lines.marks
            setNeedsDisplay()
        }
        let same = before?.file === lines.file && before?.text == lines.text
        guard !same || before?.size != lines.size || before?.type != lines.type else { return }
        if before == nil {
            going = picked.map { ($0.lowerBound, 1 / 3) } ?? (lines.file.top ?? 1, 0)
        } else {
            going = going ?? (place.line, 0)
        }
        if !same { colours = nil }
        draw()
        setNeedsLayout()
        guard !same else { return }
        colouring?.cancel()
        colouring = Task { [weak self] in
            await lines.highlighting.follow(.file(path: lines.file.path, text: lines.text)) { code in
                guard let self, let code else { return }
                self.colours = code
                self.colour()
            }
        }
    }

    private func draw() {
        guard let shown else { return }
        BundledFonts.register()
        let design = shown.design
        func mono(_ size: CGFloat) -> UIFont {
            Faces.font(family: design.faces.mono, size: size, weight: .regular, italic: false)
        }
        let font = mono(shown.size)
        numbered.count(
            shown.text,
            look: NumberedLines.Look(
                font: font, number: mono(shown.size * CodeMetrics.numberScale), ink: design.inkFaint.uiColor,
                picked: design.accent.uiColor, wash: traitCollection.userInterfaceStyle == .dark ? 0.2 : 0.12,
                added: design.added.uiColor, removed: design.removed.uiColor),
            size: shown.size, compact: true)
        let text = NSMutableAttributedString(
            string: shown.text, attributes: [.font: font, .foregroundColor: design.ink.uiColor])
        numbered.indent(text)
        held.setAttributedString(text)
        colour()
    }

    private func colour() {
        guard let design = shown?.design else { return }
        // One colour for each kind, not one for each of its words.
        let inks = Dictionary(
            uniqueKeysWithValues: HighlightedCode.tokenKinds.map { ($0, design.ink($0).uiColor) })
        numbered.colour(colours) { inks[$0] }
        colourSeen()
    }

    /// Colours what the page is about to show.
    private func colourSeen() {
        guard bounds.height > 0 else { return }
        let top = contentOffset.y - Self.margin
        numbered.colour(from: top, to: top + bounds.height, in: textContainer)
    }

    override func layoutSubviews() {
        // Rows above the one read wrap anew at another width: it keeps its
        // place, not the page its height.
        if width != bounds.width {
            if width > 0, going == nil { going = (place.line, 0) }
            width = bounds.width
        }
        super.layoutSubviews()
        guard bounds.width > 0, bounds.height > 0, shown != nil else { return }
        guard let going else { return reached() }
        self.going = nil
        let line = min(max(1, going.line), numbered.starts.count)
        // Every line above is laid out to know where this one is.
        numbered.ensureLayout(
            forCharacterRange: NSRange(location: 0, length: min(numbered.starts[line - 1] + 1, held.length)))
        guard let rect = numbered.rect(ofLine: line) else { return }
        let past = line == place.line ? min(place.past, rect.height) : 0
        let top = line == 1 && past == 0 ? 0 : rect.minY + past + Self.margin - bounds.height * going.under
        place(at: max(-adjustedContentInset.top, top))
        reached()
    }

    /// Scrolls to `top`. The first move there has the text view measure its
    /// words again, now that more of them are laid out, and go back to the
    /// place it had kept; the second finds the size settled and stays.
    private func place(at top: CGFloat) {
        let target = CGPoint(x: 0, y: top)
        contentOffset = target
        if abs(contentOffset.y - top) > 1 { contentOffset = target }
    }

    private func reached() {
        guard let at = numbered.line(atY: max(0, contentOffset.y - Self.margin + 1), in: textContainer) else { return }
        place = (at.line, contentOffset.y - Self.margin - at.top)
        colourSeen()
        shown?.file.top = at.line
        let reading = shown?.file.page?.scopes.labels(at: at.line).last
        guard reading != scope else { return }
        scope = reading
        // Not now: the page may be laying this view out.
        Task { [weak self] in self.map { $0.shown?.scope.wrappedValue = $0.scope } }
    }

    // MARK: - Picking lines

    /// A finger on the numbers picks lines; anywhere else it is the text's.
    func gestureRecognizer(_ recognizer: UIGestureRecognizer, shouldReceive touch: UITouch) -> Bool {
        guard recognizer.delegate === self, recognizer is UITapGestureRecognizer, recognizer.view === self else { return true }
        return touch.location(in: self).x < max(44, numbered.gutter)
    }

    @objc private func tapped(_ tap: UITapGestureRecognizer) {
        let y = tap.location(in: self).y - textContainerInset.top
        guard let file = shown?.file, y >= 0, let line = numbered.line(atY: y, in: textContainer)?.line else { return }
        pick(line, in: file)
    }

    /// The first tap picks a line and the next stretches from it.
    private func pick(_ line: Int, in file: OpenFile) {
        file.pick(line, extending: file.picked != nil && file.picked != line...line)
        UISelectionFeedbackGenerator().selectionChanged()
    }
}
