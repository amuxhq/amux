import AmuxTerminal
import AmuxValues
import AmuxWords
import AppKit

extension MessagePiece {
    /// A message's pieces as the Mac draws them: its chips and pictures
    /// read their bytes through `bytes`.
    static func pieces(
        of parts: [ProsePart], theme: NativeProseTheme, bytes: @escaping (BlobRef) -> Data?
    ) -> [MessagePiece] {
        pieces(of: parts, theme: theme, attachments: MessageAttachments(
            drawn: { Thumbnails.shape($0, bytes: bytes) != .unreadable },
            chip: { AttachmentChip($0, bytes: bytes).text($1) },
            picture: { AttachmentChip(picture: $0, font: theme.bodyFont, bytes: bytes).text($1) }))
    }
}

/// What a message's attachments read and open.
@MainActor
struct MessageLinks {
    var bytes: (BlobRef) -> Data? = { _ in nil }
    var open: (BlobRef) -> Void = { _ in }
    var openReview: (SentReviewChip.Sent) -> Void = { _ in }

    /// Opens what a chip names, if it opens.
    func open(_ view: AttachmentView) {
        switch view {
        case .image(let blob), .video(let blob), .file(let blob): open(blob)
        case .sentReview(let comments, let sent, let text):
            openReview(SentReviewChip.Sent(comments: comments, sent: sent, text: text))
        case .terminal(let card): if let file = card.file { open(file) }
        case .text, .page, .empty: break
        }
    }
}

/// The person's message as they wrote it, stacked: words with their chips,
/// blocks, pastes cut to their first lines, and pictures.
@MainActor
final class MacMessageView: NSView {
    private enum Entry {
        case words(MacSelectableTextView)
        case block(MacProseBlockListView)
        case paste(MacPasteView)
        case terminal(MacTerminalCardView)
        case pictures(MacPicturesView)

        @MainActor var view: NSView {
            switch self {
            case .words(let view): view
            case .block(let view): view
            case .paste(let view): view
            case .terminal(let view): view
            case .pictures(let view): view
            }
        }

        @MainActor func size(within width: CGFloat) -> NSSize {
            switch self {
            case .words(let view): view.measureSize(maxWidth: width)
            case .block(let view): NSSize(width: width, height: view.preferredHeight(forWidth: width))
            case .paste(let view): view.size(within: width)
            case .terminal(let view): view.size(within: width)
            case .pictures(let view): view.size(within: width)
            }
        }
    }

    private static let spacing: CGFloat = 10
    private var entries: [Entry] = []
    private var shown: (parts: [ProsePart], expanded: Bool, opens: Bool, highlighting: CodeHighlighting, revision: Int)?
    nonisolated override var isFlipped: Bool { true }

    /// - Parameters:
    ///   - toggle: shows the rest of a cut paste, or puts it away; nil where
    ///     it only stays cut.
    ///   - revision: moves as an attachment's bytes land.
    func configure(
        parts: [ProsePart], expanded: Bool, toggle: (() -> Void)?, highlighting: CodeHighlighting, revision: Int,
        links: MessageLinks
    ) {
        // Drawn again only for what it shows, so a selection in it outlasts
        // the rows around it moving.
        if let shown, shown.parts == parts, shown.expanded == expanded, shown.opens == (toggle != nil),
            shown.highlighting == highlighting, shown.revision == revision
        {
            return
        }
        shown = (parts, expanded, toggle != nil, highlighting, revision)
        entries.forEach { $0.view.removeFromSuperview() }
        entries = MessagePiece.pieces(of: parts, theme: MacFeedTypography.messageTheme, bytes: links.bytes).map { piece in
            switch piece {
            case .words(let text):
                let view = MacSelectableTextView()
                view.setAttributedText(text)
                view.openChip = { links.open($0.view) }
                return .words(view)
            case .block(let block):
                let view = MacProseBlockListView()
                view.configure(blocks: [block], streaming: false, quiet: false, highlighting: highlighting)
                return .block(view)
            case .paste(let text):
                return .paste(MacPasteView(text, expanded: expanded, toggle: toggle))
            case .terminal(let card):
                return .terminal(MacTerminalCardView(card, expanded: expanded, toggle: toggle, links: links))
            case .pictures(let pictures):
                return .pictures(MacPicturesView(pictures, links: links))
            }
        }
        entries.forEach { addSubview($0.view) }
        needsLayout = true
    }

    func size(within width: CGFloat) -> NSSize {
        let sizes = entries.map { $0.size(within: width) }
        return NSSize(
            width: sizes.map(\.width).max() ?? 0,
            height: sizes.map(\.height).reduce(0, +) + Self.spacing * CGFloat(max(0, sizes.count - 1)))
    }

    override func layout() {
        super.layout()
        var y: CGFloat = 0
        for entry in entries {
            let size = entry.size(within: bounds.width)
            entry.view.frame = NSRect(x: 0, y: y, width: bounds.width, height: size.height)
            y += size.height + Self.spacing
        }
    }
}

/// A long paste in a sent message: its first lines in the code face, set
/// into the bubble, and a way to the rest.
@MainActor
final class MacPasteView: MacWellView {
    private let textView = MacSelectableTextView()
    private var button: NSButton?
    private let toggle: (() -> Void)?

    init(_ text: String, expanded: Bool, toggle: (() -> Void)?) {
        self.toggle = toggle
        super.init(fill: Palette.nsInset, border: Palette.nsLine, cornerRadius: Radius.well)
        let cut = MessagePiece.cut(text)
        let paragraph = NSMutableParagraphStyle()
        paragraph.lineSpacing = 2
        // Columns line up only while every line keeps its own spacing.
        paragraph.allowsDefaultTighteningForTruncation = false
        // Cut short, each line stands on one, so a log's long lines leave
        // its preview as tall as any other.
        if !expanded, toggle == nil || !cut.whole, cut.text.contains("\n") { paragraph.lineBreakMode = .byTruncatingTail }
        let shown = expanded ? (text.hasSuffix("\n") ? String(text.dropLast()) : text) : cut.text
        textView.setAttributedText(NSAttributedString(string: shown, attributes: [
            .font: MacFeedTypography.smallMono, .foregroundColor: Palette.nsTextSecondary, .paragraphStyle: paragraph,
        ]))
        addSubview(textView)
        if !cut.whole, toggle != nil {
            let count = DraftAttachment.lines(text)
            let title =
                expanded ? String(localized: "Show less")
                : count > MessagePiece.pasteLines ? String(localized: "Show all \(count) lines") : String(localized: "Show all")
            let button = NSButton(title: title, target: self, action: #selector(toggled))
            button.isBordered = false
            button.attributedTitle = NSAttributedString(string: title, attributes: [
                .font: MacFeedTypography.metaFont, .foregroundColor: Palette.nsText,
            ])
            addSubview(button)
            self.button = button
        }
    }

    @objc private func toggled() { toggle?() }

    func size(within width: CGFloat) -> NSSize {
        let words = textView.measureSize(maxWidth: max(1, width - 24))
        let least = button.map { ceil($0.fittingSize.width) } ?? 0
        return NSSize(
            width: min(width, max(words.width, least) + 24), height: words.height + 18 + (button == nil ? 0 : 22))
    }

    override func layout() {
        super.layout()
        let height = textView.measureHeight(forWidth: max(1, bounds.width - 24))
        textView.frame = NSRect(x: 12, y: 9, width: max(1, bounds.width - 24), height: height)
        button?.frame = NSRect(
            // A button without a border still insets its title by two.
            x: 10, y: 9 + height + 6, width: ceil(button?.fittingSize.width ?? 0), height: 16)
    }
}

/// A terminal's output in a sent message: the command and its last rows in
/// the terminal's colours. A click shows all of it: in place when it came
/// with the message, else in the system's preview.
@MainActor
final class MacTerminalCardView: NSView {
    private let card: TerminalCard
    private let expanded: Bool
    private let open: (() -> Void)?
    nonisolated override var isFlipped: Bool { true }

    init(_ card: TerminalCard, expanded: Bool, toggle: (() -> Void)?, links: MessageLinks) {
        self.card = card
        self.expanded = expanded
        open = if let file = card.file {
            { links.open(file) }
        } else if TerminalCardPainter.expands(card) {
            toggle
        } else {
            nil
        }
        super.init(frame: .zero)
        setAccessibilityElement(true)
        setAccessibilityRole(open == nil ? .staticText : .button)
        setAccessibilityLabel(ChatWords.chip(.terminal(card)))
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not drawn from a nib") }

    private var painter: TerminalCardPainter {
        TerminalCardPainter(
            card: card, outcome: TerminalWords.outcome(card), expanded: expanded, metrics: TerminalGridView.metrics(12),
            theme: .appearance(dark: effectiveAppearance.bestMatch(from: [.aqua, .darkAqua]) == .darkAqua))
    }

    func size(within width: CGFloat) -> NSSize { painter.size(within: width) }

    override func draw(_ dirtyRect: NSRect) {
        guard let cg = NSGraphicsContext.current?.cgContext else { return }
        let painter = painter
        let ground = NSRect(origin: .zero, size: painter.size(within: bounds.width))
        cg.setFillColor(painter.theme.background.cgColor)
        cg.setStrokeColor(painter.theme.hairline.cgColor)
        let edge = NSBezierPath(
            roundedRect: ground.insetBy(dx: 0.5, dy: 0.5), xRadius: Radius.well, yRadius: Radius.well)
        edge.fill()
        edge.stroke()
        painter.draw(in: ground.size, on: cg)
    }

    override func resetCursorRects() {
        if open != nil { addCursorRect(bounds, cursor: .pointingHand) }
    }

    override func mouseDown(with event: NSEvent) { if open == nil { super.mouseDown(with: event) } }

    override func mouseUp(with event: NSEvent) {
        if bounds.contains(convert(event.locationInWindow, from: nil)) { open?() }
    }

    override func accessibilityPerformPress() -> Bool {
        open?()
        return open != nil
    }
}

/// The pictures of a message side by side, wrapping: one at a size to be
/// seen, several as a row to pick from. Each opens in the system's preview.
@MainActor
final class MacPicturesView: NSView {
    private static let gap: CGFloat = 6
    private let pictures: [MacPictureView]
    nonisolated override var isFlipped: Bool { true }

    init(_ blobs: [BlobRef], links: MessageLinks, most: NSSize = NSSize(width: 280, height: 200)) {
        let box = blobs.count == 1 ? most : NSSize(width: 132, height: 96)
        pictures = blobs.map { MacPictureView($0, box: box, fills: blobs.count > 1, links: links) }
        super.init(frame: .zero)
        pictures.forEach(addSubview)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not drawn from a nib") }

    private func frames(within width: CGFloat) -> [NSRect] {
        var frames: [NSRect] = []
        var at = NSPoint.zero
        var row: CGFloat = 0
        for picture in pictures {
            let size = picture.size(within: width)
            if at.x > 0, at.x + size.width > width {
                at = NSPoint(x: 0, y: at.y + row + Self.gap)
                row = 0
            }
            frames.append(NSRect(origin: at, size: size))
            at.x += size.width + Self.gap
            row = max(row, size.height)
        }
        return frames
    }

    func size(within width: CGFloat) -> NSSize {
        let frames = frames(within: width)
        return NSSize(width: frames.map(\.maxX).max() ?? 0, height: frames.map(\.maxY).max() ?? 0)
    }

    override func layout() {
        super.layout()
        for (picture, frame) in zip(pictures, frames(within: bounds.width)) { picture.frame = frame }
    }
}

/// One attached picture or video, drawn once its bytes are here and opened
/// with a click; until then the room it will take, marked as what it is.
@MainActor
final class MacPictureView: NSView {
    private let blob: BlobRef
    private let box: NSSize
    private let fills: Bool
    private let links: MessageLinks
    nonisolated override var isFlipped: Bool { true }

    /// - Parameter fills: cut to `box`, for a row of pictures one size;
    ///   else whole within it.
    init(_ blob: BlobRef, box: NSSize, fills: Bool, links: MessageLinks) {
        self.blob = blob
        self.box = box
        self.fills = fills
        self.links = links
        super.init(frame: .zero)
        toolTip = ChatWords.chip(.image(blob))
        setAccessibilityElement(true)
        setAccessibilityRole(.button)
        setAccessibilityLabel(ChatWords.chip(.image(blob)))
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not drawn from a nib") }

    func size(within width: CGFloat) -> NSSize {
        let most = NSSize(width: min(box.width, width), height: box.height)
        guard !fills, case .sized(let picture) = Thumbnails.shape(blob, bytes: links.bytes) else { return most }
        // A picture smaller than its box stands at its own size, as a
        // screenshot's points; a sliver keeps enough side to be clicked.
        let scale = min(1, most.width / (picture.width / 2), most.height / (picture.height / 2))
        return NSSize(
            width: min(most.width, max(40, (picture.width / 2 * scale).rounded())),
            height: min(most.height, max(40, (picture.height / 2 * scale).rounded())))
    }

    override func draw(_ dirtyRect: NSRect) {
        Thumbnails.draw(
            blob, in: bounds, radius: Radius.well, bytes: links.bytes
        ) { [weak self] in self?.needsDisplay = true }
    }

    override func resetCursorRects() { addCursorRect(bounds, cursor: .pointingHand) }

    override func mouseDown(with event: NSEvent) {}

    override func mouseUp(with event: NSEvent) {
        if bounds.contains(convert(event.locationInWindow, from: nil)) { links.open(blob) }
    }

    override func accessibilityPerformPress() -> Bool {
        links.open(blob)
        return true
    }
}
