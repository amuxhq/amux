import AmuxValues
import AmuxWords
import AppKit

/// Reuse pool bucket for native AppKit feed cells.
enum MacFeedCellKind: Hashable {
    case prose
    case foldLine
    case grid
    case prompt
    case rule
    case notice
}

/// Shared fonts and prose themes for the Mac native chat feed.
@MainActor
enum MacFeedTypography {
    static let stepFont = Faces.ui(.row)
    static let proseFont = Faces.ui(.prose)
    static let proseBoldFont = Faces.ui(.prose, weight: .semibold)
    static let proseItalicFont = Faces.ui(.prose, italic: true)
    static let proseBoldItalicFont = Faces.ui(.prose, weight: .semibold, italic: true)
    static let metaFont = Faces.ui(.meta)
    static let captionFont = Faces.ui(.caption)
    static let calloutMono = Faces.mono(.callout)
    static let metaMono = Faces.mono(.meta)
    static let smallMono = Faces.mono(.small)
    static let heading1Font = Faces.ui(.proseHeading, weight: .semibold)
    static let heading2Font = Faces.ui(.proseSubheading, weight: .semibold)
    static let heading3Font = Faces.ui(.proseHeading3, weight: .semibold)
    static let metaItalicFont = Faces.ui(.meta, italic: true)
    static let proseDigitFont = Faces.ui(.prose, digits: true)
    static let stepDigitFont = Faces.ui(.row, digits: true)

    /// The person's own words: the prose's faces, in the text's full ink.
    static let messageTheme: NativeProseTheme = {
        var theme = proseTheme(quiet: false)
        theme.ink = Palette.nsText
        return theme
    }()

    static func proseTheme(quiet: Bool) -> NativeProseTheme {
        NativeProseTheme(
            bodyFont: proseFont,
            boldFont: proseBoldFont,
            italicFont: proseItalicFont,
            boldItalicFont: proseBoldItalicFont,
            monoFont: calloutMono,
            heading1Font: heading1Font,
            heading2Font: heading2Font,
            heading3Font: heading3Font,
            markerFont: proseDigitFont,
            ink: quiet ? Palette.nsTextSecondary : Palette.nsProse,
            headingInk: Palette.nsText,
            secondaryInk: Palette.nsTextSecondary,
            tertiaryInk: Palette.nsTextTertiary,
            codeInk: quiet ? Palette.nsProse : Palette.nsTextSecondary,
            linkColor: nil,
            underlineLinks: true)
    }
}

extension NSView {
    /// Stands at `target`, laid out for what it now holds. AppKit lays a
    /// view out again only when its size changes: one given new words and
    /// only moved would draw them in the old words' frames, cut short.
    fileprivate func stand(at target: CGRect) {
        let resized = frame.size != target.size
        if frame != target { frame = target }
        if !resized { layout() }
    }
}

/// Base class for every native AppKit cell placed inside `ChatFeedView`.
@MainActor
class MacFeedCell: NSView {
    let cellKind: MacFeedCellKind
    /// Quotes a selection in the cell's message into the composer; nil where
    /// the cell is not a message.
    var reply: ((String) -> Void)?
    /// Whether the composer takes words, asked as the menu opens: it can
    /// stop or start taking them while the cell's message stands unchanged.
    var takesReplies: () -> Bool = { false }
    /// Set by `configure` when content changed so `ChatFeedView.place()` can
    /// lay out subviews directly without bubbling `needsLayout` to the root
    /// SwiftUI `NSHostingView`.
    var contentDirty = false
    override var isFlipped: Bool { true }

    init(kind: MacFeedCellKind) {
        self.cellKind = kind
        super.init(frame: .zero)
        wantsLayer = true
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not drawn from a nib") }

    func preferredHeight(forWidth width: CGFloat) -> CGFloat { 0 }

    /// Stands at `target`, its subviews laid out if its content changed. A
    /// new size has AppKit lay them out; a move alone does not, so changed
    /// content is laid out here, without invalidating ancestor
    /// AppKit/SwiftUI views.
    func place(at target: CGRect) {
        let resized = frame.size != target.size
        if frame != target { frame = target }
        guard contentDirty, !resized else { return }
        contentDirty = false
        layout()
    }

    override func prepareForReuse() {
        super.prepareForReuse()
        contentDirty = false
    }

    static func kind(for item: FeedItem, chat: any ChatSurface) -> MacFeedCellKind {
        switch item {
        case .older, .loading, .blank, .activity:
            return .notice
        case .landing:
            return .prompt
        case .row(let id):
            guard let row = chat.row(id) else { return .notice }
            if row.group != nil && row.id == row.group?.first { return .grid }
            if case .under = row.placement { return .grid }
            if case .folded = row.placement { return .grid }
            switch row.kind {
            case .prose: return .prose
            case .prompt: return .prompt
            case .turnLine, .earlierWork: return .foldLine
            case .compaction, .boundary: return .rule
            case .hidden: return .notice
            default: return .grid
            }
        }
    }
}

// MARK: - TextKit 1 non-scrolling selectable text view

/// A menu item's action as a closure, held by the item it runs for.
private final class MenuClosure: NSObject {
    let action: () -> Void
    init(_ action: @escaping () -> Void) { self.action = action }
    @objc func run() { action() }
}

/// A view a link in the text below it opens through: the chat's feed, and
/// the File tab. A file opens in the File tab; a web address in a browser
/// tab when it means the agent's machine, else in the system's browser.
@MainActor
protocol MacFileOpening: AnyObject {
    func open(file: FileLink)
    func open(web url: URL)
    /// The device a link would open as a preview on, from its menu; nil
    /// where links do not preview.
    var previewDevice: String? { get }
    func openAsPreview(_ url: URL)
}

extension NSView {
    /// The nearest view above this one that opens files.
    var fileOpening: (any MacFileOpening)? {
        var view = superview
        while let current = view {
            if let opening = current as? any MacFileOpening { return opening }
            view = current.superview
        }
        return nil
    }
}

/// Lightweight TextKit 1 `NSTextView` sized directly via `NSLayoutManager.usedRect`
/// with zero SwiftUI hosting and link clicking via `NSWorkspace`.
@MainActor
final class MacSelectableTextView: PreviewlessTextView {
    private let tkStorage: NSTextStorage
    private let tkLayout: NSLayoutManager
    private let tkContainer: NSTextContainer

    init() {
        tkStorage = NSTextStorage()
        tkLayout = NSLayoutManager()
        tkContainer = NSTextContainer(size: NSSize(width: 100, height: CGFloat.greatestFiniteMagnitude))
        tkContainer.lineFragmentPadding = 0
        tkContainer.widthTracksTextView = false
        tkContainer.heightTracksTextView = false
        tkLayout.addTextContainer(tkContainer)
        tkStorage.addLayoutManager(tkLayout)
        super.init(frame: .zero, textContainer: tkContainer)
        isEditable = false
        isSelectable = true
        drawsBackground = false
        isVerticallyResizable = false
        isHorizontallyResizable = false
        textContainerInset = .zero
        linkTextAttributes = [.cursor: NSCursor.pointingHand]
        isAutomaticLinkDetectionEnabled = false
        isAutomaticQuoteSubstitutionEnabled = false
        isAutomaticDashSubstitutionEnabled = false
        isAutomaticSpellingCorrectionEnabled = false
        isContinuousSpellCheckingEnabled = false
        isGrammarCheckingEnabled = false
        isAutomaticTextReplacementEnabled = false
        isAutomaticDataDetectionEnabled = false
        isAutomaticTextCompletionEnabled = false
        usesFindBar = false
        usesInspectorBar = false
        isRichText = true
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not drawn from a nib") }

    private var suppressingSelection = false

    var storage: NSTextStorage { tkStorage }

    /// Opens what a chip among the words names.
    var openChip: ((AttachmentChip) -> Void)?

    override func mouseDown(with event: NSEvent) {
        let point = convert(event.locationInWindow, from: nil)
        if let openChip, let hit = tkLayout.chip(at: point, in: tkContainer), hit.chip.opens {
            openChip(hit.chip)
            return
        }
        super.mouseDown(with: event)
    }

    override var writablePasteboardTypes: [NSPasteboard.PasteboardType] {
        tkStorage.containsAttachments ? [.string] : [.rtf, .string]
    }

    /// The words as written: chips as their names, and none of what the
    /// prose is drawn with to hold a code span together or break a line
    /// inside its paragraph, in the rich copy as in the plain one. Written
    /// here whole: AppKit asks a copy for the pasteboard's old type names,
    /// which a per-type override never matched, and a copied address
    /// carried a joiner between every letter, which a browser took for a
    /// search.
    override func writeSelection(to board: NSPasteboard, types: [NSPasteboard.PasteboardType]) -> Bool {
        let range = selectedRange()
        guard range.length > 0 else { return false }
        let selected = tkStorage.attributedSubstring(from: range)
        let written = NativeText.asWritten(selected)
        let rich = types.contains(.rtf) && !selected.containsAttachments
            ? written.rtf(from: NSRange(location: 0, length: written.length), documentAttributes: [:])
            : nil
        board.declareTypes(rich == nil ? [.string] : [.rtf, .string], owner: nil)
        if let rich { board.setData(rich, forType: .rtf) }
        return board.setString(selected.wordsWithChips, forType: .string)
    }

    /// The text view's own menu, with Reply first while words are selected
    /// in a message the composer can answer.
    override func menu(for event: NSEvent) -> NSMenu? {
        let menu = super.menu(for: event)
        if let menu, let preview = previewItem(for: event) {
            menu.insertItem(preview, at: 0)
            menu.insertItem(.separator(), at: 1)
        }
        let range = selectedRange()
        var view: NSView? = superview
        while let current = view, !(current is MacFeedCell) { view = current.superview }
        guard let menu, range.length > 0, let cell = view as? MacFeedCell, let reply = cell.reply,
            cell.takesReplies()
        else { return menu }
        let words = tkStorage.attributedSubstring(from: range).wordsWithChips
        let item = NSMenuItem(title: String(localized: "Reply"), action: #selector(MenuClosure.run), keyEquivalent: "")
        let closure = MenuClosure { reply(words) }
        item.target = closure
        item.representedObject = closure
        // A copy, so the drawing kept for the feed's cells stays untinted.
        let image = Icons.nsImage(.reply, size: 16).copy() as? NSImage
        image?.isTemplate = true
        item.image = image
        menu.insertItem(item, at: 0)
        menu.insertItem(.separator(), at: 1)
        return menu
    }

    func setAttributedText(_ text: NSAttributedString, preservingSelection: Bool = false) {
        let saved = preservingSelection ? selectedRange() : NSRange(location: 0, length: 0)
        let keepSelection = preservingSelection && saved.length > 0
        suppressingSelection = !keepSelection
        defer { suppressingSelection = false }
        let oldString = tkStorage.string
        let newString = text.string
        let oldColor = tkStorage.length > 0
            ? tkStorage.attributes(at: 0, effectiveRange: nil)[.foregroundColor] as? NSColor
            : nil
        let newColor = text.length > 0
            ? text.attributes(at: 0, effectiveRange: nil)[.foregroundColor] as? NSColor
            : nil
        let sameColor = oldColor == newColor
        if preservingSelection, oldString == newString, tkStorage.length == text.length, sameColor {
            return
        }
        var restoredSelection: NSRange?
        tkStorage.beginEditing()
        if keepSelection, newString.hasPrefix(oldString), oldString.utf16.count > 0 {
            let suffix = text.attributedSubstring(
                from: NSRange(location: oldString.utf16.count, length: text.length - oldString.utf16.count))
            tkStorage.append(suffix)
            if !sameColor, let newColor {
                tkStorage.addAttribute(.foregroundColor, value: newColor, range: NSRange(location: 0, length: tkStorage.length))
            }
            restoredSelection = saved
        } else {
            tkStorage.setAttributedString(text)
            if keepSelection {
                restoredSelection = Self.shiftedSelection(saved, from: oldString, to: newString)
            }
        }
        tkStorage.endEditing()
        if let range = restoredSelection, NSMaxRange(range) <= tkStorage.length {
            super.setSelectedRanges([NSValue(range: range)], affinity: selectionAffinity, stillSelecting: false)
        }
    }

    /// Maps a selection from `old` into `new` when a rolling output tail drops
    /// leading lines; returns `nil` if the selected lines scrolled off or the
    /// text was replaced outright.
    static func shiftedSelection(_ range: NSRange, from old: String, to new: String) -> NSRange? {
        guard range.length > 0, NSMaxRange(range) <= old.utf16.count else { return nil }
        if old == new {
            return NSMaxRange(range) <= new.utf16.count ? range : nil
        }
        var idx = old.startIndex
        var dropped = 0
        while let nl = old[idx...].firstIndex(of: "\n") {
            let next = old.index(after: nl)
            dropped = old.utf16.distance(from: old.startIndex, to: next)
            if dropped > range.location {
                return nil
            }
            if next < old.endIndex, new.hasPrefix(old[next...]) {
                let shifted = NSRange(location: range.location - dropped, length: range.length)
                return NSMaxRange(shifted) <= new.utf16.count ? shifted : nil
            }
            idx = next
        }
        return nil
    }

    func updateStorage<T>(_ body: (NSTextStorage) -> T) -> T {
        suppressingSelection = true
        defer { suppressingSelection = false }
        return body(tkStorage)
    }

    override func setSelectedRanges(
        _ ranges: [NSValue], affinity: NSSelectionAffinity, stillSelecting stillSelectingFlag: Bool
    ) {
        // Programmatic storage updates on unselected feed cells must not post
        // NSTextView.didChangeSelectionNotification (which wakes SwiftUI's
        // PlatformTextFieldCoordinator and forces a full MainScreen transaction).
        if suppressingSelection, window?.firstResponder !== self,
           selectedRange().location == 0, selectedRange().length == 0
        {
            return
        }
        super.setSelectedRanges(ranges, affinity: affinity, stillSelecting: stillSelectingFlag)
    }

    func measureHeight(forWidth width: CGFloat) -> CGFloat {
        let w = max(1, width)
        if abs(tkContainer.size.width - w) > 0.25 {
            tkContainer.size = NSSize(width: w, height: .greatestFiniteMagnitude)
        }
        tkLayout.ensureLayout(for: tkContainer)
        let used = tkLayout.usedRect(for: tkContainer)
        return ceil(used.height)
    }

    func measureSize(maxWidth: CGFloat) -> NSSize {
        let w = max(1, maxWidth)
        if abs(tkContainer.size.width - w) > 0.25 {
            tkContainer.size = NSSize(width: w, height: .greatestFiniteMagnitude)
        }
        tkLayout.ensureLayout(for: tkContainer)
        let used = tkLayout.usedRect(for: tkContainer)
        return NSSize(width: ceil(min(used.width, w)), height: ceil(used.height))
    }

    func measureUnwrappedSize() -> NSSize {
        tkContainer.size = NSSize(width: CGFloat.greatestFiniteMagnitude, height: CGFloat.greatestFiniteMagnitude)
        tkLayout.ensureLayout(for: tkContainer)
        let used = tkLayout.usedRect(for: tkContainer)
        return NSSize(width: ceil(used.width), height: ceil(used.height))
    }

    override func clicked(onLink link: Any, at charIndex: Int) {
        if let url = link as? URL, let file = FileLink(url: url) {
            fileOpening?.open(file: file)
        } else if let url = webLink(link) {
            if let opening = fileOpening { opening.open(web: url) } else { NSWorkspace.shared.open(url) }
        } else {
            super.clicked(onLink: link, at: charIndex)
        }
    }

    private func webLink(_ link: Any) -> URL? {
        if let url = link as? URL, FileLink(url: url) == nil { return url }
        if let string = link as? String { return OpenableLink(string: string)?.url }
        return nil
    }

    /// "Open as Preview on <device>" for the web link under the pointer.
    private func previewItem(for event: NSEvent) -> NSMenuItem? {
        guard let opening = fileOpening, let device = opening.previewDevice else { return nil }
        let index = characterIndexForInsertion(at: convert(event.locationInWindow, from: nil))
        guard index < tkStorage.length, let link = tkStorage.attribute(.link, at: index, effectiveRange: nil),
            let url = webLink(link), ["http", "https"].contains(url.scheme?.lowercased() ?? "")
        else { return nil }
        let item = NSMenuItem(
            title: String(localized: "Open as Preview on \(device)"), action: #selector(MenuClosure.run),
            keyEquivalent: "")
        let closure = MenuClosure { [weak opening] in opening?.openAsPreview(url) }
        item.target = closure
        item.representedObject = closure
        return item
    }
}

/// Horizontal scroll view for fenced code blocks that forwards vertical wheel
/// gestures up to the enclosing `ChatFeedView` so vertical scrolling never stalls.
@MainActor
private final class MacCodeScrollView: NSScrollView {
    override func scrollWheel(with event: NSEvent) {
        if abs(event.scrollingDeltaY) > abs(event.scrollingDeltaX) {
            nextResponder?.scrollWheel(with: event)
        } else {
            super.scrollWheel(with: event)
        }
    }
}

/// Single-line non-editable label configured for AppKit cells (avoids
/// `NSTextField(labelWithString:)`'s internal `sizeToFit()` pass).
@MainActor
private func makeLabel(
    font: NSFont = MacFeedTypography.stepFont,
    color: NSColor = Palette.nsTextSecondary,
    lineBreak: NSLineBreakMode = .byTruncatingTail,
    maxLines: Int = 1
) -> NSTextField {
    let label = NSTextField(frame: .zero)
    label.font = font
    label.textColor = color
    label.lineBreakMode = lineBreak
    label.maximumNumberOfLines = maxLines
    label.usesSingleLineMode = (maxLines == 1)
    label.drawsBackground = false
    label.isBezeled = false
    label.isBordered = false
    label.isEditable = false
    label.isSelectable = false
    label.cell?.wraps = (maxLines != 1)
    label.cell?.truncatesLastVisibleLine = true
    return label
}

extension NSTextField {
    /// The width that shows all of a one-line label's words. A text field's
    /// cell insets its words on both sides, so their own width is too
    /// narrow for them and truncates the last word.
    fileprivate var wordsWidth: CGFloat {
        ceil(cell?.cellSize.width ?? attributedStringValue.size().width + 4)
    }
}

/// Lightweight tinted template icon drawn directly in `draw(_:)` without
/// `NSImageView`'s internal subview and gesture-recognizer overhead.
@MainActor
private final class MacIconView: NSView {
    private var iconName: AmuxIcon?
    private var iconSize: CGFloat = 14
    private var image: NSImage?
    private var tintColor: NSColor = Palette.nsTextSecondary
    private var rotated: Bool = false

    override var isFlipped: Bool { true }
    override var isOpaque: Bool { false }

    func configure(name: AmuxIcon, size: CGFloat, tint: NSColor, rotated: Bool = false) {
        let changed = iconName != name || iconSize != size || tintColor !== tint || self.rotated != rotated
        guard changed else { return }
        iconName = name
        iconSize = size
        image = Icons.nsImage(name, size: size)
        tintColor = tint
        self.rotated = rotated
        needsDisplay = true
    }

    func setTint(_ tint: NSColor, rotated: Bool) {
        guard tintColor !== tint || self.rotated != rotated else { return }
        tintColor = tint
        self.rotated = rotated
        needsDisplay = true
    }

    override func draw(_ dirtyRect: NSRect) {
        guard let image, let context = NSGraphicsContext.current?.cgContext else { return }
        context.saveGState()
        defer { context.restoreGState() }
        if rotated {
            context.translateBy(x: bounds.midX, y: bounds.midY)
            context.rotate(by: .pi / 2)
            context.translateBy(x: -bounds.midX, y: -bounds.midY)
        }
        Icons.draw(image, in: bounds, tint: tintColor)
    }
}

/// Small solid-colored layer view (hairlines, quote bars, rails).
@MainActor
private final class MacColorView: NSView {
    private var color: NSColor
    override var isFlipped: Bool { true }

    init(color: NSColor, cornerRadius: CGFloat = 0) {
        self.color = color
        super.init(frame: .zero)
        wantsLayer = true
        layer?.cornerRadius = cornerRadius
        updateLayerColor()
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not drawn from a nib") }

    func setColor(_ color: NSColor) {
        self.color = color
        updateLayerColor()
    }

    override func viewDidChangeEffectiveAppearance() {
        super.viewDidChangeEffectiveAppearance()
        updateLayerColor()
    }

    private func updateLayerColor() {
        effectiveAppearance.performAsCurrentDrawingAppearance {
            layer?.backgroundColor = color.cgColor
        }
    }
}

/// Rounded surface container with optional border that updates with appearance.
@MainActor
class MacWellView: NSView {
    var fillColor: NSColor
    var borderColor: NSColor?
    var cornerRadius: CGFloat
    override var isFlipped: Bool { true }

    init(fill: NSColor, border: NSColor? = nil, cornerRadius: CGFloat = Radius.well) {
        self.fillColor = fill
        self.borderColor = border
        self.cornerRadius = cornerRadius
        super.init(frame: .zero)
        wantsLayer = true
        layer?.cornerRadius = cornerRadius
        layer?.cornerCurve = .continuous
        updateColors()
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not drawn from a nib") }

    override func viewDidChangeEffectiveAppearance() {
        super.viewDidChangeEffectiveAppearance()
        updateColors()
    }

    func updateColors() {
        effectiveAppearance.performAsCurrentDrawingAppearance {
            layer?.backgroundColor = fillColor.cgColor
            if let borderColor {
                layer?.borderColor = borderColor.cgColor
                layer?.borderWidth = 1
            } else {
                layer?.borderWidth = 0
            }
        }
    }
}

/// Pulsing working dot matching `Chrome.swift`'s `Working`. It fades and
/// does not move, so it goes on for a reader who asked for less motion: a
/// still dot says nothing is happening.
@MainActor
private final class MacWorkingDotView: NSView {
    private let dot = CALayer()
    private var pulsing = false
    override var isFlipped: Bool { true }

    override init(frame frameRect: NSRect) {
        super.init(frame: frameRect)
        wantsLayer = true
        dot.cornerRadius = 3
        layer?.addSublayer(dot)
        updateColor()
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not drawn from a nib") }

    func startPulsing() {
        guard !pulsing else { return }
        pulsing = true
        if dot.animation(forKey: "pulse") == nil {
            let anim = CABasicAnimation(keyPath: "opacity")
            anim.fromValue = 1.0
            anim.toValue = 0.35
            anim.duration = 0.85
            anim.autoreverses = true
            anim.repeatCount = .infinity
            dot.add(anim, forKey: "pulse")
        }
    }

    func stopPulsing() {
        guard pulsing else { return }
        pulsing = false
        dot.removeAnimation(forKey: "pulse")
    }

    override func layout() {
        super.layout()
        let d: CGFloat = 6
        dot.frame = CGRect(x: (bounds.width - d) / 2, y: (bounds.height - d) / 2, width: d, height: d)
    }

    override func viewDidChangeEffectiveAppearance() {
        super.viewDidChangeEffectiveAppearance()
        updateColor()
    }

    private func updateColor() {
        effectiveAppearance.performAsCurrentDrawingAppearance {
            dot.backgroundColor = Palette.nsTextSecondary.cgColor
        }
    }
}

// MARK: - Native Prose Subviews (RichText, CodeBlock, Quote, Table, Rule, Attachment)

/// Reusable segment view for consecutive `.paragraph`, `.heading`, `.list` blocks.
/// Updates `NSTextStorage` incrementally on streaming append so TextKit preserves
/// layout for all unchanged leading blocks.
@MainActor
private final class MacRichTextSegmentView: NSView {
    private let textView = MacSelectableTextView()
    private var blocks: [ProseBlock] = []
    private var blockLengths: [Int] = []
    private var quiet = false
    private var markerColumn: CGFloat?
    private var lastMeasuredWidth: CGFloat = -1
    private var cachedHeight: CGFloat = 0

    override var isFlipped: Bool { true }

    override init(frame frameRect: NSRect) {
        super.init(frame: frameRect)
        addSubview(textView)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not drawn from a nib") }

    func configure(blocks newBlocks: [ProseBlock], quiet: Bool, markerColumn: CGFloat?) {
        let theme = MacFeedTypography.proseTheme(quiet: quiet)
        if quiet != self.quiet || markerColumn != self.markerColumn || blocks.isEmpty {
            self.quiet = quiet
            self.markerColumn = markerColumn
            self.blocks = newBlocks
            let built = NativeText.richText(newBlocks, theme: theme, markerColumn: markerColumn)
            textView.setAttributedText(built.text)
            blockLengths = built.blockLengths
            lastMeasuredWidth = -1
            return
        }
        guard newBlocks != blocks else { return }
        blockLengths = textView.updateStorage { storage in
            NativeText.updateRichText(
                storage: storage,
                oldBlocks: blocks,
                oldLengths: blockLengths,
                newBlocks: newBlocks,
                theme: theme,
                markerColumn: markerColumn)
        }
        blocks = newBlocks
        lastMeasuredWidth = -1
    }

    func preferredHeight(forWidth width: CGFloat) -> CGFloat {
        if abs(lastMeasuredWidth - width) < 0.25 { return cachedHeight }
        cachedHeight = textView.measureHeight(forWidth: width)
        lastMeasuredWidth = width
        return cachedHeight
    }

    override func layout() {
        super.layout()
        let h = preferredHeight(forWidth: bounds.width)
        let target = CGRect(x: 0, y: 0, width: bounds.width, height: h)
        if textView.frame != target { textView.frame = target }
    }

    override func viewDidChangeEffectiveAppearance() {
        super.viewDidChangeEffectiveAppearance()
        guard !blocks.isEmpty else { return }
        let built = NativeText.richText(
            blocks, theme: MacFeedTypography.proseTheme(quiet: quiet), markerColumn: markerColumn)
        textView.setAttributedText(built.text)
        blockLengths = built.blockLengths
    }
}

/// Native fenced code block: rounded inset container, horizontal scroll
/// view, and single-pass UTF-8 span syntax highlighting. A block that names
/// its language has a header with the language and Copy; one that names
/// none has only Copy, floating in its top corner, so a one-line snippet is
/// not half header.
@MainActor
private final class MacCodeBlockView: MacWellView {
    private let headerLabel = makeLabel(font: MacFeedTypography.metaFont, color: Palette.nsTextTertiary)
    private let copyButton = NSButton(frame: .zero)
    private let scrollView = MacCodeScrollView()
    private let textView = MacSelectableTextView()
    private var highlightState = CodeBlockHighlightState()
    private var codeText: String = ""
    private var named = false
    private var highlightTask: Task<Void, Never>?
    private var copyResetTask: Task<Void, Never>?
    private var contentSize: NSSize = .zero

    private static let headerHeight: CGFloat = 26
    private static let padH: CGFloat = 12
    /// Above the code under a header, and at the top of a block without one.
    private static let padUnderHeader: CGFloat = 2
    private static let padBare: CGFloat = 10
    private static let padBottom: CGFloat = 10

    init() {
        super.init(fill: Palette.nsInset, border: Palette.nsLine, cornerRadius: Radius.well)
        copyButton.isBordered = false
        copyButton.bezelStyle = .inline
        copyButton.imagePosition = .imageLeading
        copyButton.font = MacFeedTypography.captionFont
        copyButton.contentTintColor = Palette.nsTextTertiary
        copyButton.toolTip = "Copy"
        copyButton.target = self
        copyButton.action = #selector(copyTapped)
        setCopied(false)

        scrollView.drawsBackground = false
        scrollView.hasHorizontalScroller = true
        scrollView.hasVerticalScroller = false
        scrollView.autohidesScrollers = true
        scrollView.scrollerStyle = .overlay
        scrollView.documentView = textView

        addSubview(headerLabel)
        addSubview(scrollView)
        addSubview(copyButton)
    }

    deinit {
        highlightTask?.cancel()
        copyResetTask?.cancel()
    }

    override func prepareForReuse() {
        super.prepareForReuse()
        highlightTask?.cancel()
        highlightTask = nil
        copyResetTask?.cancel()
        copyResetTask = nil
        highlightState.reset()
        codeText = ""
        setCopied(false)
    }

    func configure(language: String?, text: String, streaming: Bool, highlighting: CodeHighlighting) {
        headerLabel.stringValue = language ?? ""
        if named != (language != nil) {
            named = language != nil
            needsLayout = true
        }
        headerLabel.isHidden = !named
        let plan = highlightState.prepare(
            language: language, text: text, highlighting: highlighting)
        if plan.unchanged { return }

        codeText = text
        applyCode(text: text, answer: plan.resolvedAnswer)

        highlightTask?.cancel()
        highlightTask = nil
        if plan.shouldFollow {
            let request = plan.request
            highlightTask = Task { @MainActor [weak self] in
                await highlighting.follow(request) { answer in
                    guard let self, self.highlightState.recordAnswer(answer, for: request) else { return }
                    self.applyCode(text: text, answer: answer)
                }
            }
        }
    }

    private func applyCode(text: String, answer: HighlightedCode?) {
        let attr = NativeText.highlightedCode(
            text,
            highlighted: answer,
            font: MacFeedTypography.calloutMono,
            baseInk: Palette.nsProse,
            lineSpacing: 5,
            colour: Palette.nsSyntax)
        textView.setAttributedText(attr)
        contentSize = textView.measureUnwrappedSize()
        if bounds.width > 0 { layout() }
    }

    private var top: CGFloat { named ? Self.headerHeight : 0 }
    private var padTop: CGFloat { named ? Self.padUnderHeader : Self.padBare }

    func preferredHeight(forWidth width: CGFloat) -> CGFloat {
        top + padTop + max(16, contentSize.height) + Self.padBottom
    }

    override func layout() {
        super.layout()
        let w = bounds.width
        let copyWidth: CGFloat = copyButton.title.isEmpty ? 28 : 66
        headerLabel.frame = CGRect(x: Self.padH, y: 5, width: max(0, w - Self.padH - copyWidth - 8), height: 16)
        copyButton.frame = CGRect(x: max(0, w - copyWidth - 4), y: named ? 2 : 4, width: copyWidth, height: 22)

        let codeH = max(16, contentSize.height)
        let scrollH = padTop + codeH + Self.padBottom
        // Without a header Copy stands beside the code's first line, so the
        // code scrolls in the room left of it and never runs under it.
        let shown = named ? w : max(0, w - copyWidth - 14)
        scrollView.frame = CGRect(x: 0, y: top, width: shown, height: scrollH)
        let docW = max(shown, contentSize.width + Self.padH * 2)
        textView.textContainerInset = NSSize(width: Self.padH, height: padTop)
        textView.frame = CGRect(x: 0, y: 0, width: docW, height: scrollH)
    }

    override func viewDidChangeEffectiveAppearance() {
        super.viewDidChangeEffectiveAppearance()
        if !codeText.isEmpty {
            applyCode(text: codeText, answer: highlightState.lastAnswer)
        }
    }

    private func setCopied(_ copied: Bool) {
        copyButton.image = Icons.nsImage(copied ? .check : .copy, size: 12)
        copyButton.title = copied ? " Copied" : ""
        needsLayout = true
    }

    @objc private func copyTapped() {
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(codeText, forType: .string)
        setCopied(true)
        copyResetTask?.cancel()
        copyResetTask = Task { @MainActor [weak self] in
            try? await Task.sleep(for: .seconds(1.5))
            guard !Task.isCancelled else { return }
            self?.setCopied(false)
        }
    }
}

/// A markdown table (docs/PROSE.md): open, in the table's step of the
/// prose face, its header over a firm rule and its rows parted by faint
/// ones. Columns are as wide as what they hold needs; a table wider than
/// the room scrolls sideways.
@MainActor
private final class MacTableBlockView: NSView {
    private struct Cell {
        let view: MacSelectableTextView
        let text: NSAttributedString
        let least: CGFloat
        let most: CGFloat

        /// Sets the cell's words for a column `width` wide: held together
        /// where they fit, broken where the text engine would where not.
        @MainActor func fit(_ width: CGFloat) {
            let fitted = least > width + 0.5 ? NativeText.unjoined(text) : text
            if view.string != fitted.string { view.setAttributedText(fitted) }
        }
    }

    private let scrollView = MacCodeScrollView()
    private let page = MacFlippedView()
    private var header: [Cell] = []
    private var rows: [[Cell]] = []
    private let headerRule = MacColorView(color: Palette.nsRule)
    private var rowRules: [MacColorView] = []
    private var lastData: ([TableAlign], [[InlineRun]], [[[InlineRun]]])?
    private var theme = MacFeedTypography.proseTheme(quiet: false)

    override var isFlipped: Bool { true }

    override init(frame frameRect: NSRect) {
        super.init(frame: frameRect)
        scrollView.drawsBackground = false
        scrollView.hasHorizontalScroller = true
        scrollView.hasVerticalScroller = false
        scrollView.autohidesScrollers = true
        scrollView.scrollerStyle = .overlay
        scrollView.documentView = page
        page.addSubview(headerRule)
        addSubview(scrollView)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not drawn from a nib") }

    func configure(alignments: [TableAlign], header: [[InlineRun]], rows: [[[InlineRun]]]) {
        if let last = lastData, last.0 == alignments && last.1 == header && last.2 == rows { return }
        lastData = (alignments, header, rows)
        // Measured for the rows it held: one more than it measured has no
        // height to be placed at.
        cached = nil
        for cell in self.header { cell.view.removeFromSuperview() }
        for row in self.rows { for cell in row { cell.view.removeFromSuperview() } }
        for rule in rowRules { rule.removeFromSuperview() }

        let columns = max(header.count, rows.map(\.count).max() ?? 0)
        func cell(_ runs: [InlineRun], column: Int, isHeader: Bool) -> Cell {
            let style = NSMutableParagraphStyle()
            style.lineSpacing = (theme.lineSpacing * 0.6).rounded()
            switch column < alignments.count ? alignments[column] : .none {
            case .center: style.alignment = .center
            case .right: style.alignment = .right
            case .left, .none: style.alignment = .left
            }
            let font = isHeader ? theme.tableHeaderFont : theme.tableFont
            let text = NativeText.inline(
                runs, font: font,
                boldFont: isHeader ? font : nil, italicFont: nil, boldItalicFont: nil,
                ink: isHeader ? Palette.nsText : Palette.nsProse,
                theme: theme, paragraphStyle: style)
            let view = MacSelectableTextView()
            view.setAttributedText(text)
            page.addSubview(view)
            let extent = TableLayout.extent(text)
            return Cell(view: view, text: text, least: extent.least, most: extent.most)
        }
        func row(_ cells: [[InlineRun]], isHeader: Bool) -> [Cell] {
            (0..<columns).map { column in
                cell(column < cells.count ? cells[column] : [], column: column, isHeader: isHeader)
            }
        }
        self.header = row(header, isHeader: true)
        self.rows = rows.map { row($0, isHeader: false) }
        rowRules = (0..<max(0, rows.count - 1)).map { _ in
            let rule = MacColorView(color: Palette.nsLine)
            page.addSubview(rule)
            return rule
        }
        needsLayout = true
    }

    private struct Layout {
        var widths: [CGFloat]
        var tableWidth: CGFloat
        var headerHeight: CGFloat
        var rowHeights: [CGFloat]
        var height: CGFloat
    }

    private var cached: (width: CGFloat, layout: Layout)?

    private func layout(forWidth width: CGFloat) -> Layout {
        if let cached, abs(cached.width - width) < 0.25 { return cached.layout }
        let all = [header] + rows
        let columns = header.count
        var least = Array(repeating: CGFloat(0), count: columns)
        var most = Array(repeating: CGFloat(0), count: columns)
        for row in all {
            for (column, cell) in row.enumerated() {
                least[column] = max(least[column], cell.least)
                most[column] = max(most[column], cell.most)
            }
        }
        let gap = theme.tableColumnGap
        let widths = TableLayout.columns(least: least, most: most, room: max(1, width), gap: gap)
        let tableWidth = widths.reduce(0, +) + gap * CGFloat(max(0, columns - 1))
        func height(_ row: [Cell]) -> CGFloat {
            row.enumerated().map {
                $0.element.fit(widths[$0.offset])
                return $0.element.view.measureHeight(forWidth: max(1, widths[$0.offset]))
            }.max() ?? 0
        }
        let headerHeight = height(header)
        let rowHeights = rows.map(height)
        let pad = theme.tableRowPadding
        // Header, a pad, the rule, then each row padded above and below,
        // with a hairline between rows and nothing under the last.
        var total = headerHeight + pad + 1
        for (index, rowHeight) in rowHeights.enumerated() {
            total += pad + rowHeight + (index < rowHeights.count - 1 ? pad + 1 : 0)
        }
        let layout = Layout(
            widths: widths, tableWidth: tableWidth, headerHeight: headerHeight, rowHeights: rowHeights,
            height: ceil(total))
        cached = (width, layout)
        return layout
    }

    func preferredHeight(forWidth width: CGFloat) -> CGFloat {
        header.isEmpty ? 0 : layout(forWidth: width).height
    }

    override func layout() {
        super.layout()
        guard !header.isEmpty else { return }
        let info = layout(forWidth: bounds.width)
        let gap = theme.tableColumnGap
        let pad = theme.tableRowPadding
        scrollView.frame = bounds
        page.frame = CGRect(x: 0, y: 0, width: max(bounds.width, info.tableWidth), height: info.height)
        func place(_ row: [Cell], y: CGFloat, height: CGFloat) {
            var x: CGFloat = 0
            for (column, cell) in row.enumerated() {
                cell.view.frame = CGRect(x: x, y: y, width: info.widths[column], height: height)
                x += info.widths[column] + gap
            }
        }
        place(header, y: 0, height: info.headerHeight)
        var y = info.headerHeight + pad
        headerRule.frame = CGRect(x: 0, y: y, width: info.tableWidth, height: 1)
        y += 1
        for (index, row) in rows.enumerated() {
            y += pad
            place(row, y: y, height: info.rowHeights[index])
            y += info.rowHeights[index] + pad
            if index < rowRules.count {
                rowRules[index].frame = CGRect(x: 0, y: y, width: info.tableWidth, height: 1)
                y += 1
            }
        }
    }

    override func setFrameSize(_ newSize: NSSize) {
        if abs(newSize.width - frame.width) > 0.25 { cached = nil }
        super.setFrameSize(newSize)
    }
}

/// A flipped plain view: the page a table's cells are laid out on.
@MainActor
private final class MacFlippedView: NSView {
    override var isFlipped: Bool { true }
}

/// Native blockquote: a bar, and the quote's blocks in secondary ink beside it.
@MainActor
private final class MacQuoteBlockView: NSView {
    private let bar = MacColorView(color: Palette.nsLine, cornerRadius: 1.5)
    private let inner = MacProseBlockListView()
    private var theme: NativeProseTheme { MacFeedTypography.proseTheme(quiet: true) }
    override var isFlipped: Bool { true }

    override init(frame frameRect: NSRect) {
        super.init(frame: frameRect)
        addSubview(bar)
        addSubview(inner)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not drawn from a nib") }

    func configure(blocks: [ProseBlock], streaming: Bool, highlighting: CodeHighlighting) {
        inner.configure(blocks: blocks, streaming: streaming, quiet: true, highlighting: highlighting)
    }

    override func prepareForReuse() {
        super.prepareForReuse()
        inner.prepareForReuse()
    }

    private var inset: CGFloat { theme.quoteBar + theme.quoteInset }

    func preferredHeight(forWidth width: CGFloat) -> CGFloat {
        inner.preferredHeight(forWidth: max(1, width - inset))
    }

    override func layout() {
        super.layout()
        let innerW = max(1, bounds.width - inset)
        let h = inner.preferredHeight(forWidth: innerW)
        bar.frame = CGRect(x: 0, y: 0, width: theme.quoteBar, height: h)
        inner.stand(at: CGRect(x: inset, y: 0, width: innerW, height: h))
    }
}

/// Renders `[ProseBlock]` as partitioned native segments, reusing segment subviews
/// in place across streaming tokens so finished leading segments do zero work.
/// Each segment stands where its placement says (a block in a list's item
/// hangs from the item's words) and as far below the one above as
/// docs/PROSE.md spaces them.
@MainActor
final class MacProseBlockListView: NSView {
    @MainActor
    private enum Entry {
        case richText(MacRichTextSegmentView)
        case quote(MacQuoteBlockView)
        case code(MacCodeBlockView)
        case table(MacTableBlockView)
        case rule(MacColorView)

        var view: NSView {
            switch self {
            case .richText(let v): v
            case .quote(let v): v
            case .code(let v): v
            case .table(let v): v
            case .rule(let v): v
            }
        }

        func preferredHeight(forWidth width: CGFloat) -> CGFloat {
            switch self {
            case .richText(let v): v.preferredHeight(forWidth: width)
            case .quote(let v): v.preferredHeight(forWidth: width)
            case .code(let v): v.preferredHeight(forWidth: width)
            case .table(let v): v.preferredHeight(forWidth: width)
            case .rule: 1
            }
        }

        func matches(_ segment: NativeProseSegment) -> Bool {
            switch (self, segment) {
            case (.richText, .richText), (.quote, .quote), (.code, .code), (.table, .table), (.rule, .rule):
                return true
            default:
                return false
            }
        }

        func prepareForReuse() {
            switch self {
            case .code(let v): v.prepareForReuse()
            case .quote(let v): v.prepareForReuse()
            default: break
            }
        }
    }

    private var entries: [Entry] = []
    private var placements: [NativeProsePlacement] = []
    private var quiet = false
    override var isFlipped: Bool { true }

    private var theme: NativeProseTheme { MacFeedTypography.proseTheme(quiet: quiet) }

    override func prepareForReuse() {
        super.prepareForReuse()
        for entry in entries {
            entry.prepareForReuse()
            entry.view.removeFromSuperview()
        }
        entries.removeAll(keepingCapacity: true)
        placements.removeAll(keepingCapacity: true)
    }

    func configure(blocks: [ProseBlock], streaming: Bool, quiet: Bool, highlighting: CodeHighlighting) {
        self.quiet = quiet
        let placed = NativeProseSegment.placed(blocks, streaming: streaming, theme: theme)
        var nextEntries: [Entry] = []
        nextEntries.reserveCapacity(placed.count)

        for (i, placement) in placed.enumerated() {
            let segment = placement.segment
            let entry: Entry
            if i < entries.count && entries[i].matches(segment) {
                entry = entries[i]
            } else {
                if i < entries.count {
                    entries[i].prepareForReuse()
                    entries[i].view.removeFromSuperview()
                }
                entry = makeEntry(for: segment)
                addSubview(entry.view)
            }
            switch (entry, segment) {
            case (.richText(let v), .richText(let sub)):
                v.configure(blocks: sub, quiet: quiet, markerColumn: placement.markerColumn)
            case (.quote(let v), .quote(let sub)):
                v.configure(blocks: sub, streaming: streaming && i == placed.count - 1, highlighting: highlighting)
            case (.code(let v), .code(let lang, let text, let isStreaming)):
                v.configure(language: lang, text: text, streaming: isStreaming, highlighting: highlighting)
            case (.table(let v), .table(let align, let header, let rows)):
                v.configure(alignments: align, header: header, rows: rows)
            case (.rule, .rule):
                break
            default:
                break
            }
            nextEntries.append(entry)
        }
        if entries.count > placed.count {
            for i in placed.count..<entries.count {
                entries[i].prepareForReuse()
                entries[i].view.removeFromSuperview()
            }
        }
        entries = nextEntries
        placements = placed
        if bounds.width > 0 { layout() }
    }

    private func makeEntry(for segment: NativeProseSegment) -> Entry {
        switch segment {
        case .richText: .richText(MacRichTextSegmentView())
        case .quote: .quote(MacQuoteBlockView())
        case .code: .code(MacCodeBlockView())
        case .table: .table(MacTableBlockView())
        case .rule: .rule(MacColorView(color: Palette.nsLine))
        }
    }

    /// Each entry's frame at `width`, one under another.
    private func frames(forWidth width: CGFloat) -> [CGRect] {
        let theme = self.theme
        var y: CGFloat = 0
        var out: [CGRect] = []
        out.reserveCapacity(entries.count)
        for (i, entry) in entries.enumerated() {
            if i > 0 { y += NativeProsePlacement.spacing(from: placements[i - 1], to: placements[i], theme: theme) }
            let indent = placements[i].indent
            let w = max(1, width - indent)
            let h = entry.preferredHeight(forWidth: w)
            out.append(CGRect(x: indent, y: y, width: w, height: h))
            y += h
        }
        return out
    }

    func preferredHeight(forWidth width: CGFloat) -> CGFloat {
        frames(forWidth: width).last?.maxY ?? 0
    }

    override func layout() {
        super.layout()
        for (entry, target) in zip(entries, frames(forWidth: bounds.width)) {
            entry.view.stand(at: target)
        }
    }
}

/// What an agent attached to its words: a picture or a video as itself, anything else
/// as a chip. A click opens it.
@MainActor
private final class MacAttachedView: NSView {
    private let pictures: MacPicturesView?
    private let chip: MacSelectableTextView?
    override var isFlipped: Bool { true }

    init(_ view: AttachmentView, links: MessageLinks) {
        if let blob = view.pictured, Thumbnails.shape(blob, bytes: links.bytes) != .unreadable {
            pictures = MacPicturesView([blob], links: links, most: NSSize(width: 420, height: 320))
            chip = nil
        } else {
            let text = MacSelectableTextView()
            text.setAttributedText(
                AttachmentChip(view, bytes: links.bytes).text([.font: MacFeedTypography.proseFont]))
            text.openChip = { links.open($0.view) }
            chip = text
            pictures = nil
        }
        super.init(frame: .zero)
        [pictures, chip].compactMap { $0 as NSView? }.forEach(addSubview)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not drawn from a nib") }

    func preferredHeight(forWidth width: CGFloat) -> CGFloat {
        pictures?.size(within: width).height ?? chip?.measureHeight(forWidth: width) ?? 0
    }

    override func layout() {
        super.layout()
        subviews.forEach { $0.frame = bounds }
    }
}

// MARK: - 1. MacProseCell

/// Native AppKit cell for `.prose` rows + optional `TurnClosingWords`.
@MainActor
final class MacProseCell: MacFeedCell {
    private enum PartView {
        case text(MacProseBlockListView)
        case attachment(MacAttachedView)

        var view: NSView {
            switch self {
            case .text(let v): v
            case .attachment(let v): v
            }
        }
    }

    private var partViews: [PartView] = []
    private var closingView: MacSelectableTextView?
    private var lastRowId: String?
    private var lastParts: [ProsePart] = []
    private var lastStreaming = false
    private var lastQuiet = false
    private var lastClosing: TurnClosing?
    private var lastHighlighting = CodeHighlighting.plain
    private var lastAttachments = 0

    init() { super.init(kind: .prose) }

    override func prepareForReuse() {
        super.prepareForReuse()
        if partViews.count == 1, case .text(let v) = partViews[0] {
            v.isHidden = true
        } else {
            for p in partViews {
                if case .text(let v) = p { v.prepareForReuse() }
                p.view.removeFromSuperview()
            }
            partViews.removeAll(keepingCapacity: true)
        }
        closingView?.isHidden = true
        lastRowId = nil
        lastParts = []
        lastClosing = nil
    }

    func configure(row: Row, highlighting: CodeHighlighting, attachments: Int, links: MessageLinks) {
        guard case .prose(let parts, let streaming, let workingNote) = row.kind else { return }
        if lastRowId == row.id && lastParts == parts && lastStreaming == streaming
            && lastQuiet == workingNote && lastClosing == row.closing && lastHighlighting == highlighting
            && lastAttachments == attachments
        {
            return
        }
        lastRowId = row.id
        lastParts = parts
        lastStreaming = streaming
        lastQuiet = workingNote
        lastClosing = row.closing
        lastHighlighting = highlighting
        lastAttachments = attachments

        var next: [PartView] = []
        next.reserveCapacity(parts.count)
        for (i, part) in parts.enumerated() {
            switch part {
            case .text(let markdown):
                let view: MacProseBlockListView
                if i < partViews.count, case .text(let existing) = partViews[i] {
                    view = existing
                    view.isHidden = false
                } else {
                    if i < partViews.count { partViews[i].view.removeFromSuperview() }
                    view = MacProseBlockListView()
                    addSubview(view)
                }
                view.configure(
                    blocks: markdown.blocks,
                    streaming: streaming && i == parts.count - 1,
                    quiet: workingNote,
                    highlighting: highlighting)
                next.append(.text(view))
            case .attachment(let view):
                if i < partViews.count { partViews[i].view.removeFromSuperview() }
                let attached = MacAttachedView(view, links: links)
                addSubview(attached)
                next.append(.attachment(attached))
            }
        }
        if partViews.count > parts.count {
            for i in parts.count..<partViews.count {
                if case .text(let v) = partViews[i] { v.prepareForReuse() }
                partViews[i].view.removeFromSuperview()
            }
        }
        partViews = next

        if let closing = row.closing {
            let tv = closingView ?? {
                let v = MacSelectableTextView()
                addSubview(v)
                closingView = v
                return v
            }()
            tv.isHidden = false
            let attrs: [NSAttributedString.Key: Any] = [
                .font: MacFeedTypography.stepFont,
                .foregroundColor: closing.failed ? Palette.nsFailure : Palette.nsTextSecondary,
            ]
            tv.setAttributedText(NSAttributedString(string: closing.words, attributes: attrs))
        } else {
            closingView?.isHidden = true
        }
        contentDirty = true
    }

    override func preferredHeight(forWidth width: CGFloat) -> CGFloat {
        var y: CGFloat = 0
        for (i, part) in partViews.enumerated() {
            switch part {
            case .text(let v): y += v.preferredHeight(forWidth: width)
            case .attachment(let v): y += v.preferredHeight(forWidth: width)
            }
            if i < partViews.count - 1 { y += 10 }
        }
        y += 14 // bottom padding after prose
        if let closingView, !closingView.isHidden {
            y += closingView.measureHeight(forWidth: width) + 14
        }
        return y
    }

    override func layout() {
        super.layout()
        contentDirty = false
        let w = bounds.width
        var y: CGFloat = 0
        for (i, part) in partViews.enumerated() {
            switch part {
            case .text(let v):
                let h = v.preferredHeight(forWidth: w)
                v.stand(at: CGRect(x: 0, y: y, width: w, height: h))
                y += h
            case .attachment(let v):
                let h = v.preferredHeight(forWidth: w)
                v.frame = CGRect(x: 0, y: y, width: w, height: h)
                y += h
            }
            if i < partViews.count - 1 { y += 10 }
        }
        y += 14
        if let closingView, !closingView.isHidden {
            let ch = closingView.measureHeight(forWidth: w)
            closingView.frame = CGRect(x: 0, y: y, width: w, height: ch)
        }
    }
}

// MARK: - 2. MacFoldLineCell (TurnLine & EarlierWork)

/// Native AppKit cell for folded turn lines ("Worked for 1m 31s ›") and
/// running turn "Earlier work ›" rows: 1 label + 1 chevron + optional spinner + hairline.
@MainActor
final class MacFoldLineCell: MacFeedCell {
    /// 10 above the words, the words, 10 to the rule, the rule, 14 under it.
    private static let lineHeight: CGFloat = 10 + GridLine.line + 10 + 1 + 14

    private let wordsLabel = makeLabel(font: MacFeedTypography.proseFont, color: Palette.nsTextSecondary)
    private let chevronView = MacIconView()
    private var spinner: NSProgressIndicator?
    private let stateLabel = makeLabel(font: MacFeedTypography.metaFont, color: Palette.nsTextTertiary)
    private let rule = MacColorView(color: Palette.nsLine)
    private var closingView: MacSelectableTextView?
    private var onToggle: (() -> Void)?
    private var isOpen = false
    private var hovering = false
    private var tracking: NSTrackingArea?
    private var cachedWordsWidth: CGFloat = 0

    init() {
        super.init(kind: .foldLine)
        chevronView.configure(name: .chevronRight, size: 12, tint: Palette.nsTextTertiary)
        addSubview(wordsLabel)
        addSubview(chevronView)
        addSubview(stateLabel)
        addSubview(rule)
        setAccessibilityElement(true)
        setAccessibilityRole(.button)
    }

    override func prepareForReuse() {
        super.prepareForReuse()
        onToggle = nil
        hovering = false
        spinner?.stopAnimation(nil)
        spinner?.isHidden = true
        closingView?.isHidden = true
    }

    func configure(row: Row, host: String, toggle: @escaping () -> Void) {
        let words: String
        let failed: Bool
        let open: Bool
        let loading: Bool
        let state: String?
        let help: String
        // Whether the row opens anything: a turn with no work behind it is
        // words alone.
        let opens: Bool
        switch row.kind {
        case .turnLine(let line):
            opens = line.work
            words = ChatWords.turnLine(line)
            failed = line.outcome == .failed
            open = line.open
            loading = line.loading && !line.unreachable && !line.failed
            state = ChatWords.turnLineState(line, host: host)
            help = line.open ? "Hide the turn’s work" : "Show the turn’s work"
        case .earlierWork(_, let isOpen, let isLoading, let unreachable, let isFailed):
            opens = true
            words = ChatWords.earlierWork
            failed = false
            open = isOpen
            loading = isLoading && !unreachable && !isFailed
            state = ChatWords.readingState(unreachable: unreachable, failed: isFailed, loading: isLoading, host: host)
            help = isOpen ? "Hide the earlier work" : "Show the earlier work"
        default:
            return
        }
        onToggle = opens ? toggle : nil
        chevronView.isHidden = !opens
        setAccessibilityRole(opens ? .button : .staticText)
        self.isOpen = open
        if wordsLabel.stringValue != words {
            wordsLabel.stringValue = words
            cachedWordsWidth = wordsLabel.wordsWidth
        }
        wordsLabel.textColor = failed ? Palette.nsFailure : Palette.nsTextSecondary
        stateLabel.stringValue = state ?? ""
        stateLabel.isHidden = state == nil
        toolTip = opens ? help : nil
        setAccessibilityLabel(state.map { "\(words), \($0)" } ?? words)

        if loading {
            let sp = spinner ?? {
                let ind = NSProgressIndicator()
                ind.style = .spinning
                ind.controlSize = .mini
                addSubview(ind)
                spinner = ind
                return ind
            }()
            sp.isHidden = false
            sp.startAnimation(nil)
        } else {
            spinner?.stopAnimation(nil)
            spinner?.isHidden = true
        }

        if let closing = row.closing {
            let tv = closingView ?? {
                let v = MacSelectableTextView()
                addSubview(v)
                closingView = v
                return v
            }()
            tv.isHidden = false
            tv.setAttributedText(NSAttributedString(string: closing.words, attributes: [
                .font: MacFeedTypography.stepFont,
                .foregroundColor: closing.failed ? Palette.nsFailure : Palette.nsTextSecondary,
            ]))
        } else {
            closingView?.isHidden = true
        }
        updateChevron()
        contentDirty = true
    }

    private func updateChevron() {
        chevronView.setTint(hovering ? Palette.nsTextSecondary : Palette.nsTextTertiary, rotated: isOpen)
    }

    override func preferredHeight(forWidth width: CGFloat) -> CGFloat {
        var h = Self.lineHeight
        if let closingView, !closingView.isHidden {
            h += closingView.measureHeight(forWidth: width) + 14
        }
        return h
    }

    override func layout() {
        super.layout()
        contentDirty = false
        let w = bounds.width
        let y: CGFloat = 10
        let wordsW = min(w - 30, cachedWordsWidth)
        // The label's own inset is let out past the edge, so its words line
        // up with the prose under them.
        wordsLabel.frame = CGRect(x: -2, y: y + GridLine.words, width: wordsW, height: GridLine.line)
        var x = wordsW + 1
        chevronView.frame = CGRect(x: x, y: y + 4, width: 12, height: 12)
        x += 18
        if let spinner, !spinner.isHidden {
            spinner.frame = CGRect(x: x, y: y + 4, width: 12, height: 12)
            x += 18
        }
        if !stateLabel.isHidden {
            stateLabel.frame = CGRect(x: x, y: y + 1, width: max(0, w - x), height: 16)
        }
        rule.frame = CGRect(x: 0, y: y + GridLine.line + 10, width: w, height: 1)
        if let closingView, !closingView.isHidden {
            let ch = closingView.measureHeight(forWidth: w)
            closingView.frame = CGRect(x: 0, y: Self.lineHeight, width: w, height: ch)
        }
    }

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        if let tracking { removeTrackingArea(tracking) }
        let area = NSTrackingArea(
            rect: bounds, options: [.mouseEnteredAndExited, .activeInKeyWindow, .inVisibleRect],
            owner: self, userInfo: nil)
        addTrackingArea(area)
        tracking = area
    }

    override func mouseEntered(with event: NSEvent) {
        hovering = true
        updateChevron()
    }

    override func mouseExited(with event: NSEvent) {
        hovering = false
        updateChevron()
    }

    override func mouseUp(with event: NSEvent) {
        let pt = convert(event.locationInWindow, from: nil)
        if bounds.contains(pt) { onToggle?() }
    }

    override func accessibilityPerformPress() -> Bool {
        guard let onToggle else { return false }
        onToggle()
        return true
    }
}

// MARK: - 3. MacPromptCell (Prompt & Landing)

/// Native AppKit cell for `.prompt` rows and `.landing` prompts on their way.
@MainActor
final class MacPromptCell: MacFeedCell {
    private static let inset = NSSize(width: 14, height: 10)
    private static let top: CGFloat = 6

    private let bubble = MacWellView(fill: Palette.nsWell, border: nil, cornerRadius: Radius.panel)
    private let message = MacMessageView()
    private let captionLabel = makeLabel(font: MacFeedTypography.captionFont, color: Palette.nsTextTertiary)
    private var hasCaption = false
    private var bottomPad: CGFloat = 14

    init() {
        super.init(kind: .prompt)
        bubble.addSubview(message)
        addSubview(bubble)
        addSubview(captionLabel)
    }

    func configure(
        parts: [ProsePart], steered: Bool, underway: String? = nil, expanded: Bool = false,
        toggle: (() -> Void)? = nil, highlighting: CodeHighlighting, attachments: Int = 0, links: MessageLinks
    ) {
        message.configure(
            parts: parts, expanded: expanded, toggle: toggle, highlighting: highlighting, revision: attachments,
            links: links)
        let caption = underway ?? (steered ? "steered" : nil)
        captionLabel.stringValue = caption ?? ""
        captionLabel.isHidden = caption == nil
        hasCaption = caption != nil
        bottomPad = underway == nil ? 14 : 12
        contentDirty = true
    }

    /// Lights the bubble and lets it fade back.
    func brighten() {
        guard let layer = bubble.layer else { return }
        let fade = CAKeyframeAnimation(keyPath: "backgroundColor")
        effectiveAppearance.performAsCurrentDrawingAppearance {
            let lit = Palette.nsContent.blended(withFraction: 0.26, of: Palette.nsText) ?? Palette.nsWell
            fade.values = [lit.cgColor, lit.cgColor, Palette.nsWell.cgColor]
        }
        fade.keyTimes = [0, 0.27, 1]
        fade.timingFunctions = [CAMediaTimingFunction(name: .linear), CAMediaTimingFunction(name: .easeOut)]
        fade.duration = 0.96
        layer.add(fade, forKey: "brighten")
    }

    override func prepareForReuse() {
        super.prepareForReuse()
        bubble.layer?.removeAnimation(forKey: "brighten")
    }

    private func bubbleSize(forWidth width: CGFloat) -> NSSize {
        let widest = max(80, width - Metrics.reading / 5)
        let size = message.size(within: max(20, widest - 2 * Self.inset.width))
        return NSSize(width: size.width + 2 * Self.inset.width, height: size.height + 2 * Self.inset.height)
    }

    override func preferredHeight(forWidth width: CGFloat) -> CGFloat {
        Self.top + bubbleSize(forWidth: width).height + (hasCaption ? 4 + 14 : 0) + bottomPad
    }

    override func layout() {
        super.layout()
        let w = bounds.width
        let size = bubbleSize(forWidth: w)
        bubble.frame = CGRect(x: max(0, w - size.width), y: Self.top, width: size.width, height: size.height)
        message.frame = bubble.bounds.insetBy(dx: Self.inset.width, dy: Self.inset.height)
        message.layout()
        if hasCaption {
            let cw = min(w, captionLabel.wordsWidth)
            captionLabel.frame = CGRect(x: max(0, w - cw), y: Self.top + size.height + 4, width: cw, height: 14)
        }
    }
}

// MARK: - 4. MacRuleCell (Compaction & Boundary)

/// Native AppKit cell for horizontal divider rules with centered caption.
@MainActor
final class MacRuleCell: MacFeedCell {
    private let leftLine = MacColorView(color: Palette.nsLine)
    private let rightLine = MacColorView(color: Palette.nsLine)
    private let label = makeLabel(font: MacFeedTypography.captionFont, color: Palette.nsTextTertiary)

    init() {
        super.init(kind: .rule)
        addSubview(leftLine)
        addSubview(label)
        addSubview(rightLine)
    }

    func configure(label text: String) {
        label.stringValue = text
        contentDirty = true
    }

    override func preferredHeight(forWidth width: CGFloat) -> CGFloat { 38 }

    override func layout() {
        super.layout()
        let w = bounds.width
        let lw = min(w - 40, label.wordsWidth)
        let lx = (w - lw) / 2
        label.frame = CGRect(x: lx, y: 12, width: lw, height: 14)
        let lineY: CGFloat = 19
        leftLine.frame = CGRect(x: 0, y: lineY, width: max(0, lx - 10), height: 1)
        let rx = lx + lw + 10
        rightLine.frame = CGRect(x: rx, y: lineY, width: max(0, w - rx), height: 1)
    }
}

// MARK: - 5. MacNoticeCell (Older, Loading, Blank, Activity)

/// Native AppKit cell for feed notices (`.older`, `.loading`, `.blank`, `.activity`).
@MainActor
final class MacNoticeCell: MacFeedCell {
    private let label = makeLabel(font: MacFeedTypography.stepFont, color: Palette.nsTextTertiary, maxLines: 2)
    private let spinner: NSProgressIndicator = {
        let ind = NSProgressIndicator()
        ind.style = .spinning
        ind.controlSize = .small
        ind.isHidden = true
        return ind
    }()
    private var workingDot: MacWorkingDotView?
    private var failureMark: MacIconView?
    private var tickTask: Task<Void, Never>?
    private var mode: Mode = .empty

    private enum Mode: Equatable {
        case empty
        case older(String)
        case loading(String)
        case blank
        case activity(Activity, Int, GroupState?)
        /// Why the agent failed: the composer under it says nothing of it.
        case ended(String)
    }

    init() {
        super.init(kind: .notice)
        addSubview(label)
        addSubview(spinner)
    }

    deinit {
        tickTask?.cancel()
    }

    override func prepareForReuse() {
        super.prepareForReuse()
        tickTask?.cancel()
        tickTask = nil
        spinner.stopAnimation(nil)
        spinner.isHidden = true
        workingDot?.stopPulsing()
        workingDot?.isHidden = true
        failureMark?.isHidden = true
        mode = .empty
        label.stringValue = ""
    }

    func configure(item: FeedItem, chat: any ChatSurface, host: String) {
        let nextMode: Mode
        switch item {
        case .older:
            guard let text = chat.olderNotice else { nextMode = .empty; break }
            nextMode = .older(text)
        case .loading:
            nextMode = .loading(host)
        case .blank:
            nextMode = .blank
        case .activity:
            if let activity = chat.activity {
                nextMode = .activity(activity, chat.backgroundJobs, chat.liveSubagents)
            } else if let ended = chat.failedExit {
                nextMode = .ended(ended)
            } else {
                nextMode = .empty
            }
        default:
            nextMode = .empty
        }
        guard nextMode != mode else { return }
        prepareForReuse()
        mode = nextMode
        switch nextMode {
        case .empty:
            return
        case .older(let text):
            label.font = MacFeedTypography.metaFont
            label.textColor = Palette.nsTextTertiary
            label.alignment = .center
            label.stringValue = text
        case .loading(let hostName):
            label.font = MacFeedTypography.stepFont
            label.textColor = Palette.nsTextSecondary
            label.alignment = .left
            label.stringValue = "Loading chat from \(hostName)…"
            spinner.isHidden = false
            spinner.startAnimation(nil)
        case .blank:
            label.font = MacFeedTypography.stepFont
            label.textColor = Palette.nsTextTertiary
            label.alignment = .center
            label.stringValue = "Nothing here yet. Write to the agent below to start."
        case .ended(let why):
            let mark = failureMark ?? {
                let made = MacIconView()
                addSubview(made)
                failureMark = made
                return made
            }()
            mark.isHidden = false
            mark.configure(name: .circleAlert, size: 14, tint: Palette.nsFailure)
            label.font = MacFeedTypography.stepFont
            label.textColor = Palette.nsTextSecondary
            label.alignment = .left
            label.stringValue = why
        case .activity:
            let dot = workingDot ?? {
                let d = MacWorkingDotView()
                addSubview(d)
                workingDot = d
                return d
            }()
            dot.isHidden = false
            dot.startPulsing()
            label.alignment = .left
            refreshActivityText()
            tickTask = Task { @MainActor [weak self] in
                while !Task.isCancelled {
                    try? await Task.sleep(for: .seconds(1))
                    guard !Task.isCancelled, let self else { break }
                    self.refreshActivityText()
                }
            }
        }
        contentDirty = true
    }

    private func refreshActivityText() {
        guard case .activity(let activity, let bgJobs, let subagents) = mode else { return }
        let parts = ChatWords.activityRow(activity, at: Date(), subagents: subagents)
        let words = parts.words
        let time = parts.time
        let out = NSMutableAttributedString(string: words, attributes: [
            .font: MacFeedTypography.stepFont,
            .foregroundColor: Palette.nsTextSecondary,
        ])
        if let subject = parts.subject {
            out.append(NSAttributedString(string: "  \(subject)", attributes: [
                .font: MacFeedTypography.metaMono,
                .foregroundColor: Palette.nsTextSecondary,
            ]))
        }
        if let time {
            out.append(NSAttributedString(string: "  \(time)", attributes: [
                .font: MacFeedTypography.stepDigitFont,
                .foregroundColor: Palette.nsTextTertiary,
            ]))
        }
        if bgJobs > 0, !activity.kind.isBackground {
            out.append(NSAttributedString(string: "  \(ChatWords.inBackground(bgJobs))", attributes: [
                .font: MacFeedTypography.stepFont,
                .foregroundColor: Palette.nsTextTertiary,
            ]))
        }
        label.attributedStringValue = out
    }

    override func preferredHeight(forWidth width: CGFloat) -> CGFloat {
        switch mode {
        case .empty: 0
        case .older: 28
        case .loading, .blank: 60
        case .activity, .ended: 28
        }
    }

    override func layout() {
        super.layout()
        let w = bounds.width
        switch mode {
        case .empty:
            break
        case .older:
            label.frame = CGRect(x: 0, y: 0, width: w, height: 16)
        case .loading:
            let textW = min(w - 30, label.wordsWidth)
            let totalW = 16 + 8 + textW
            let sx = max(0, (w - totalW) / 2)
            spinner.frame = CGRect(x: sx, y: 41, width: 16, height: 16)
            label.frame = CGRect(x: sx + 24, y: 39 + GridLine.words, width: textW, height: GridLine.line)
        case .blank:
            label.frame = CGRect(x: 0, y: 39, width: w, height: GridLine.line)
        case .activity:
            workingDot?.frame = CGRect(x: 0, y: 0, width: GridLine.cell, height: GridLine.line)
            label.frame = CGRect(
                x: GridLine.text, y: GridLine.words, width: max(0, w - GridLine.text), height: GridLine.line)
        case .ended:
            failureMark?.frame = CGRect(x: 0, y: 0, width: GridLine.cell, height: GridLine.line)
            label.frame = CGRect(
                x: GridLine.text, y: GridLine.words, width: max(0, w - GridLine.text), height: GridLine.line)
        }
    }
}

// MARK: - 6. MacGridCell (All GridLine / Step / Tool / Command / File / Subagent / Ask / Image rows)

/// Descriptor for one native grid line inside `MacGridCell`.
struct MacGridLineSpec {
    var glyph: AmuxIcon
    var accented = false
    var failed = false
    var you = false
    var working = false
    var rail: RailJoin
    var verb = ""
    var subject = ""
    var proseSubject = false
    /// The file the subject names, which a click on it opens.
    var file: FileLink?
    var meta = ""
    var metaAttributed: NSAttributedString?
    var change: (UInt32, UInt32)?
    var note: String?
    var codeNote = false
    var headTruncation = false
    var quote: String?
    var detail: String?
    var proseDetail = false
    var detailLines: Int?
    var tail: StepTail?
    var live: Activity?
    var opens = false
    var open = false
    var onward = false
    var chevron = true
    var toggle: (() -> Void)?
}

/// One native AppKit grid line (glyph + header line + optional note/quote/tail/detail).
@MainActor
final class MacGridLineView: NSView {
    private let glyphView = MacIconView()
    private var workingDot: MacWorkingDotView?
    private let headerLabel = makeLabel(font: MacFeedTypography.stepFont, color: Palette.nsTextSecondary)
    private let chevronView = MacIconView()
    private var noteLabel: NSTextField?
    private var quoteLabel: NSTextField?
    private var detailWell: MacWellView?
    private var detailTextView: MacSelectableTextView?
    private var detailLabel: NSTextField?
    private var tailWell: MacWellView?
    private var tailHeaderLabel: NSTextField?
    private var tailTextView: MacSelectableTextView?
    private var liveTask: Task<Void, Never>?
    private var spec: MacGridLineSpec?
    private var cachedHeaderWidth: CGFloat = 0
    /// Where the subject is along the header, before any of it is cut.
    private var subjectSpan: ClosedRange<CGFloat> = 0...0
    private var hovering = false
    private var tracking: NSTrackingArea?

    override var isFlipped: Bool { true }

    override init(frame frameRect: NSRect) {
        super.init(frame: frameRect)
        addSubview(glyphView)
        addSubview(headerLabel)
        chevronView.configure(name: .chevronRight, size: 12, tint: Palette.nsTextTertiary)
        addSubview(chevronView)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not drawn from a nib") }

    deinit {
        liveTask?.cancel()
    }

    override func prepareForReuse() {
        super.prepareForReuse()
        liveTask?.cancel()
        liveTask = nil
        workingDot?.stopPulsing()
        workingDot?.isHidden = true
        noteLabel?.isHidden = true
        quoteLabel?.isHidden = true
        if detailWell != nil {
            detailWell?.removeFromSuperview()
            detailWell = nil
            detailTextView = nil
            detailLabel = nil
        } else {
            detailTextView?.removeFromSuperview()
            detailTextView = nil
            detailLabel?.removeFromSuperview()
            detailLabel = nil
        }
        if tailWell != nil {
            tailWell?.removeFromSuperview()
            tailWell = nil
            tailHeaderLabel = nil
            tailTextView = nil
        }
        hovering = false
        spec = nil
    }

    func configure(_ spec: MacGridLineSpec) {
        self.spec = spec

        let glyphTint: NSColor = if spec.failed {
            Palette.nsFailure
        } else if spec.you {
            Palette.nsYou
        } else if spec.accented {
            Palette.nsAccent
        } else {
            Palette.nsTextSecondary
        }

        if spec.working || spec.live != nil {
            glyphView.isHidden = true
            let dot = workingDot ?? {
                let d = MacWorkingDotView()
                addSubview(d)
                workingDot = d
                return d
            }()
            dot.isHidden = false
            dot.startPulsing()
        } else {
            glyphView.isHidden = false
            workingDot?.stopPulsing()
            workingDot?.isHidden = true
            glyphView.configure(name: spec.glyph, size: 14, tint: glyphTint)
        }

        headerLabel.lineBreakMode = spec.headTruncation ? .byTruncatingHead : .byTruncatingTail
        buildHeaderAttributed(spec)

        chevronView.isHidden = !(spec.opens && spec.chevron)
        updateChevron()
        toolTip = spec.onward && spec.opens ? "Open chat" : nil

        if let note = spec.note {
            let lbl = noteLabel ?? {
                let l = makeLabel()
                addSubview(l)
                noteLabel = l
                return l
            }()
            lbl.isHidden = false
            lbl.font = spec.codeNote ? MacFeedTypography.metaMono : MacFeedTypography.metaFont
            lbl.textColor = spec.codeNote ? Palette.nsTextTertiary : Palette.nsTextSecondary
            lbl.lineBreakMode = .byTruncatingTail
            lbl.maximumNumberOfLines = spec.codeNote ? 1 : 3
            lbl.usesSingleLineMode = spec.codeNote
            lbl.cell?.wraps = !spec.codeNote
            lbl.stringValue = note
        } else {
            noteLabel?.isHidden = true
        }

        if let quote = spec.quote {
            let lbl = quoteLabel ?? {
                let l = makeLabel(font: MacFeedTypography.metaItalicFont, color: Palette.nsTextSecondary, maxLines: 2)
                addSubview(l)
                quoteLabel = l
                return l
            }()
            lbl.isHidden = false
            lbl.stringValue = "“\(quote)”"
        } else {
            quoteLabel?.isHidden = true
        }

        if let tail = spec.tail {
            let well = tailWell ?? {
                let w = MacWellView(fill: Palette.nsInset, border: Palette.nsLine, cornerRadius: Radius.well)
                addSubview(w)
                tailWell = w
                return w
            }()
            var headers: [String] = []
            if tail.trimmed { headers.append("… earlier output trimmed") }
            if tail.earlier > 0 { headers.append(ChatWords.earlierLines(tail.earlier)) }
            if !headers.isEmpty {
                let hl = tailHeaderLabel ?? {
                    let l = makeLabel(font: MacFeedTypography.captionFont, color: Palette.nsTextTertiary, maxLines: 2)
                    well.addSubview(l)
                    tailHeaderLabel = l
                    return l
                }()
                hl.stringValue = headers.joined(separator: "\n")
            } else if let hl = tailHeaderLabel {
                hl.removeFromSuperview()
                tailHeaderLabel = nil
            }
            let tv = tailTextView ?? {
                let v = MacSelectableTextView()
                well.addSubview(v)
                tailTextView = v
                return v
            }()
            tv.setAttributedText(NSAttributedString(string: tail.lines.joined(separator: "\n"), attributes: [
                .font: MacFeedTypography.smallMono,
                .foregroundColor: spec.failed ? Palette.nsFailure : Palette.nsTextSecondary,
            ]), preservingSelection: true)
        } else if tailWell != nil {
            tailWell?.removeFromSuperview()
            tailWell = nil
            tailHeaderLabel = nil
            tailTextView = nil
        }

        if let detail = spec.detail {
            let needsWell = !spec.proseDetail
            let needsLabel = spec.detailLines != nil
            let existingMatches = (detailWell != nil) == needsWell
                && (detailLabel != nil) == needsLabel
                && (detailTextView != nil) == !needsLabel
            if !existingMatches {
                if detailWell != nil {
                    detailWell?.removeFromSuperview()
                    detailWell = nil
                    detailTextView = nil
                    detailLabel = nil
                } else {
                    detailTextView?.removeFromSuperview()
                    detailTextView = nil
                    detailLabel?.removeFromSuperview()
                    detailLabel = nil
                }
            }
            let font = spec.proseDetail ? MacFeedTypography.stepFont : MacFeedTypography.smallMono
            let container: NSView
            if needsWell {
                container = detailWell ?? {
                    let w = MacWellView(fill: Palette.nsInset, border: Palette.nsLine, cornerRadius: Radius.well)
                    addSubview(w)
                    detailWell = w
                    return w
                }()
            } else {
                container = self
            }
            if let limit = spec.detailLines {
                let lbl = detailLabel ?? {
                    let l = makeLabel(font: font, color: Palette.nsTextSecondary, maxLines: limit)
                    container.addSubview(l)
                    detailLabel = l
                    return l
                }()
                lbl.font = font
                lbl.maximumNumberOfLines = limit
                // A field on a single line draws only the first, yet
                // measures as tall as every line break in its words.
                lbl.stringValue = limit == 1 ? ChatWords.firstLine(detail) : detail
            } else {
                let tv = detailTextView ?? {
                    let v = MacSelectableTextView()
                    container.addSubview(v)
                    detailTextView = v
                    return v
                }()
                tv.setAttributedText(NSAttributedString(string: detail, attributes: [
                    .font: font,
                    .foregroundColor: Palette.nsTextSecondary,
                ]), preservingSelection: true)
            }
        } else if detailWell != nil || detailTextView != nil || detailLabel != nil {
            if detailWell != nil {
                detailWell?.removeFromSuperview()
                detailWell = nil
                detailTextView = nil
                detailLabel = nil
            } else {
                detailTextView?.removeFromSuperview()
                detailTextView = nil
                detailLabel?.removeFromSuperview()
                detailLabel = nil
            }
        }

        if spec.live != nil {
            if liveTask == nil {
                liveTask = Task { @MainActor [weak self] in
                    while !Task.isCancelled {
                        try? await Task.sleep(for: .seconds(1))
                        guard !Task.isCancelled, let self, let spec = self.spec else { break }
                        self.buildHeaderAttributed(spec)
                        self.layout()
                    }
                }
            }
        } else {
            liveTask?.cancel()
            liveTask = nil
        }

        setAccessibilityElement(spec.opens || spec.file != nil)
        if spec.opens || spec.file != nil {
            setAccessibilityRole(.button)
            setAccessibilityLabel(headerLabel.attributedStringValue.string)
        }
        setAccessibilityCustomActions(spec.opens && spec.file != nil
            ? [NSAccessibilityCustomAction(name: "Open File") { [weak self] in self?.openFile() ?? false }]
            : nil)
        window?.invalidateCursorRects(for: self)
    }

    private func buildHeaderAttributed(_ spec: MacGridLineSpec) {
        let out = NSMutableAttributedString()
        subjectSpan = 0...0
        func gap() {
            if out.length > 0 {
                out.append(NSAttributedString(string: "  ", attributes: [.font: MacFeedTypography.stepFont]))
            }
        }
        if !spec.verb.isEmpty {
            out.append(NSAttributedString(string: spec.verb, attributes: [
                .font: MacFeedTypography.stepFont,
                .foregroundColor: spec.failed ? Palette.nsFailure : Palette.nsTextSecondary,
            ]))
        }
        if !spec.subject.isEmpty {
            gap()
            var attributes: [NSAttributedString.Key: Any] = [
                .font: spec.proseSubject ? MacFeedTypography.stepFont : MacFeedTypography.calloutMono,
                .foregroundColor: spec.live != nil ? Palette.nsText : Palette.nsTextSecondary,
            ]
            if spec.file != nil {
                attributes[.underlineStyle] = NSUnderlineStyle([.single, .patternDot]).rawValue
                attributes[.underlineColor] = Palette.nsTextTertiary
            }
            let start = out.size().width
            out.append(NSAttributedString(string: spec.subject, attributes: attributes))
            subjectSpan = start...max(start, out.size().width)
        }
        if let change = spec.change {
            gap()
            out.append(NSAttributedString(string: "+\(change.0)", attributes: [
                .font: MacFeedTypography.stepDigitFont,
                .foregroundColor: Palette.nsAdded,
            ]))
            if change.1 > 0 {
                out.append(NSAttributedString(string: " −\(change.1)", attributes: [
                    .font: MacFeedTypography.stepDigitFont,
                    .foregroundColor: Palette.nsRemoved,
                ]))
            }
        }
        if let live = spec.live {
            gap()
            let elapsed = ChatWords.elapsedMs(live, at: Date())
            out.append(NSAttributedString(string: ChatWords.duration(elapsed / 1_000 * 1_000), attributes: [
                .font: MacFeedTypography.stepDigitFont,
                .foregroundColor: Palette.nsTextTertiary,
            ]))
        } else if let metaAttr = spec.metaAttributed {
            gap()
            out.append(metaAttr)
        } else if !spec.meta.isEmpty {
            gap()
            out.append(NSAttributedString(string: spec.meta, attributes: [
                .font: MacFeedTypography.stepFont,
                .foregroundColor: Palette.nsTextTertiary,
            ]))
        }
        headerLabel.attributedStringValue = out
        cachedHeaderWidth = headerLabel.wordsWidth
    }

    private func updateChevron() {
        guard let spec else { return }
        chevronView.setTint(
            hovering ? Palette.nsTextSecondary : Palette.nsTextTertiary,
            rotated: !spec.onward && spec.open)
    }

    func preferredHeight(forWidth width: CGFloat) -> CGFloat {
        guard let spec else { return 0 }
        let textW = max(1, width - GridLine.text)
        var y = GridLine.line
        if let noteLabel, !noteLabel.isHidden {
            y += 4 + ceil(noteLabel.sizeThatFits(NSSize(width: textW, height: .greatestFiniteMagnitude)).height)
        }
        if let quoteLabel, !quoteLabel.isHidden {
            y += 4 + ceil(quoteLabel.sizeThatFits(NSSize(width: textW, height: .greatestFiniteMagnitude)).height)
        }
        if let tailTextView {
            let innerW = max(1, textW - 24)
            var wellH: CGFloat = 18
            if let hl = tailHeaderLabel {
                wellH += ceil(hl.sizeThatFits(NSSize(width: innerW, height: .greatestFiniteMagnitude)).height) + 2
            }
            wellH += tailTextView.measureHeight(forWidth: innerW)
            y += 4 + wellH
        }
        if detailWell != nil {
            let innerW = max(1, textW - 24)
            let contentH: CGFloat
            if let tv = detailTextView {
                contentH = tv.measureHeight(forWidth: innerW)
            } else if let lbl = detailLabel {
                contentH = ceil(lbl.sizeThatFits(NSSize(width: innerW, height: .greatestFiniteMagnitude)).height)
            } else {
                contentH = 0
            }
            y += 4 + contentH + 18
        } else if let tv = detailTextView {
            y += 4 + tv.measureHeight(forWidth: textW)
        } else if let lbl = detailLabel {
            y += 4 + ceil(lbl.sizeThatFits(NSSize(width: textW, height: .greatestFiniteMagnitude)).height)
        }
        y += spec.rail.continues ? 8 : 14
        return y
    }

    override func layout() {
        super.layout()
        guard let spec else { return }
        let w = bounds.width
        let textW = max(1, w - GridLine.text)

        if let dot = workingDot, !dot.isHidden {
            dot.frame = CGRect(x: 0, y: 0, width: GridLine.cell, height: GridLine.line)
        } else {
            glyphView.frame = CGRect(x: 2, y: 3, width: 14, height: 14)
        }

        let showChevron = spec.opens && spec.chevron
        let headerMaxW = showChevron ? max(1, textW - 18) : textW
        let headerW = min(headerMaxW, cachedHeaderWidth)
        headerLabel.frame = CGRect(x: GridLine.text, y: GridLine.words, width: headerW, height: GridLine.line)
        if showChevron {
            chevronView.frame = CGRect(x: GridLine.text + headerW + 4, y: 4, width: 12, height: 12)
        }

        var y = GridLine.line
        if let noteLabel, !noteLabel.isHidden {
            y += 4
            let nh = ceil(noteLabel.sizeThatFits(NSSize(width: textW, height: .greatestFiniteMagnitude)).height)
            noteLabel.frame = CGRect(x: GridLine.text, y: y, width: textW, height: nh)
            y += nh
        }
        if let quoteLabel, !quoteLabel.isHidden {
            y += 4
            let qh = ceil(quoteLabel.sizeThatFits(NSSize(width: textW, height: .greatestFiniteMagnitude)).height)
            quoteLabel.frame = CGRect(x: GridLine.text, y: y, width: textW, height: qh)
            y += qh
        }
        if let tailWell, let tv = tailTextView {
            y += 4
            let innerW = max(1, textW - 24)
            var iy: CGFloat = 9
            if let hl = tailHeaderLabel {
                let hh = ceil(hl.sizeThatFits(NSSize(width: innerW, height: .greatestFiniteMagnitude)).height)
                hl.frame = CGRect(x: 12, y: iy, width: innerW, height: hh)
                iy += hh + 2
            }
            let th = tv.measureHeight(forWidth: innerW)
            tv.frame = CGRect(x: 12, y: iy, width: innerW, height: th)
            let wellH = iy + th + 9
            tailWell.frame = CGRect(x: GridLine.text, y: y, width: textW, height: wellH)
            y += wellH
        }
        if let detailWell {
            y += 4
            let innerW = max(1, textW - 24)
            let contentH: CGFloat
            if let tv = detailTextView {
                contentH = tv.measureHeight(forWidth: innerW)
                tv.frame = CGRect(x: 12, y: 9, width: innerW, height: contentH)
            } else if let lbl = detailLabel {
                contentH = ceil(lbl.sizeThatFits(NSSize(width: innerW, height: .greatestFiniteMagnitude)).height)
                lbl.frame = CGRect(x: 12, y: 9, width: innerW, height: contentH)
            } else {
                contentH = 0
            }
            let wellH = contentH + 18
            detailWell.frame = CGRect(x: GridLine.text, y: y, width: textW, height: wellH)
        } else if let tv = detailTextView {
            y += 4
            let h = tv.measureHeight(forWidth: textW)
            tv.frame = CGRect(x: GridLine.text, y: y, width: textW, height: h)
        } else if let lbl = detailLabel {
            y += 4
            let h = ceil(lbl.sizeThatFits(NSSize(width: textW, height: .greatestFiniteMagnitude)).height)
            lbl.frame = CGRect(x: GridLine.text, y: y, width: textW, height: h)
        }
    }

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        if let tracking { removeTrackingArea(tracking) }
        let area = NSTrackingArea(
            rect: bounds, options: [.mouseEnteredAndExited, .activeInKeyWindow, .inVisibleRect],
            owner: self, userInfo: nil)
        addTrackingArea(area)
        tracking = area
    }

    override func mouseEntered(with event: NSEvent) {
        hovering = spec?.opens == true
        updateChevron()
    }

    override func mouseExited(with event: NSEvent) {
        hovering = false
        updateChevron()
    }

    /// The file's name on the header line, where a click opens it. A header
    /// cut at its head has slid left by what was cut.
    var fileRect: CGRect? {
        guard spec?.file != nil, !headerLabel.isHidden else { return nil }
        let cut = min(0, headerLabel.frame.width - cachedHeaderWidth)
        let left = max(0, subjectSpan.lowerBound + cut)
        let right = min(headerLabel.frame.width, subjectSpan.upperBound + cut)
        guard right > left else { return nil }
        return CGRect(x: headerLabel.frame.minX + left, y: GridLine.words, width: right - left, height: headerLabel.frame.height)
    }

    override func resetCursorRects() {
        super.resetCursorRects()
        if let fileRect { addCursorRect(fileRect, cursor: .pointingHand) }
    }

    override func mouseUp(with event: NSEvent) {
        let pt = convert(event.locationInWindow, from: nil)
        if let file = spec?.file, fileRect?.contains(pt) == true {
            fileOpening?.open(file: file)
            return
        }
        guard let spec, spec.opens else { return }
        // Let clicks inside selectable detail/tail text views select text instead of toggling.
        if let well = detailWell, well.frame.contains(pt), detailTextView != nil { return }
        if let well = tailWell, well.frame.contains(pt) { return }
        if bounds.contains(pt) { spec.toggle?() }
    }

    override func accessibilityPerformPress() -> Bool {
        guard let spec else { return false }
        if spec.opens {
            spec.toggle?()
            return true
        }
        return openFile()
    }

    @discardableResult
    private func openFile() -> Bool {
        guard let file = spec?.file, let opening = fileOpening else { return false }
        opening.open(file: file)
        return true
    }
}

/// Native AppKit cell for all grid-based rows, placement headers (`.under`/`.folded`),
/// subagent groups, multi-file edits, inline images, inline plan asks, and closing words.
@MainActor
final class MacGridCell: MacFeedCell {
    private var lines: [MacGridLineView] = []
    private var activeLineCount = 0
    private var inlineProse: MacProseBlockListView?
    private var inlineProseWell: MacWellView?
    private var inlineImageView: NSImageView?
    private var inlineImageAspect: CGFloat = 1
    private var inlinePrompt: MacPromptCell?
    private var inlineFold: MacFoldLineCell?
    private var inlineRule: MacRuleCell?
    private var closingView: MacSelectableTextView?

    private var lastRow: Row?
    private var lastRail: RailJoin?
    private var lastExpanded = false
    private var lastLive: Activity?
    private var lastPulsing = false
    private var lastOpened: OpenedAgent?
    private var lastGroupState: GroupState?
    private var lastHost = ""
    private var lastHighlighting = CodeHighlighting.plain
    private var lastAttachmentRevision = -1

    init() { super.init(kind: .grid) }

    override func prepareForReuse() {
        super.prepareForReuse()
        for i in 0..<activeLineCount {
            lines[i].prepareForReuse()
            lines[i].isHidden = true
        }
        activeLineCount = 0
        clearInlines()
        closingView?.isHidden = true
        lastRow = nil
        lastAttachmentRevision = -1
    }

    private func clearInlines() {
        if inlineProse != nil {
            inlineProse?.prepareForReuse()
            inlineProse?.removeFromSuperview()
            inlineProse = nil
        }
        if inlineProseWell != nil {
            inlineProseWell?.removeFromSuperview()
            inlineProseWell = nil
        }
        if inlineImageView != nil {
            inlineImageView?.removeFromSuperview()
            inlineImageView = nil
        }
        if inlinePrompt != nil {
            inlinePrompt?.prepareForReuse()
            inlinePrompt?.removeFromSuperview()
            inlinePrompt = nil
        }
        if inlineFold != nil {
            inlineFold?.prepareForReuse()
            inlineFold?.removeFromSuperview()
            inlineFold = nil
        }
        if inlineRule != nil {
            inlineRule?.prepareForReuse()
            inlineRule?.removeFromSuperview()
            inlineRule = nil
        }
    }

    func configure(
        row: Row, chat: any ChatSurface, live: Activity?, pulsing: Bool, host: String,
        highlighting: CodeHighlighting, openAgent: @escaping @MainActor (AgentKey) -> Void,
        links: MessageLinks
    ) {
        let rail = RailJoin.of(row, next: chat.row(below: row.id))
        let expanded = chat.isExpanded(row.id)
        let opened = chat.opened(by: row)
        let groupState = row.group.flatMap(chat.state(of:))
        let attachmentRevision = chat.attachmentRevision(of: row.id)

        if lastRow == row && lastRail == rail && lastExpanded == expanded
            && lastLive == live && lastPulsing == pulsing && lastOpened == opened && lastGroupState == groupState
            && lastHost == host && lastHighlighting == highlighting
            && lastAttachmentRevision == attachmentRevision
        {
            return
        }
        lastRow = row
        lastRail = rail
        lastExpanded = expanded
        lastLive = live
        lastPulsing = pulsing
        lastOpened = opened
        lastGroupState = groupState
        lastHost = host
        lastHighlighting = highlighting
        lastAttachmentRevision = attachmentRevision

        clearInlines()

        var specs: [MacGridLineSpec] = []

        if let group = row.group, row.id == group.first {
            let standing = groupState.map(ChatWords.subagentGroupStanding)
            specs.append(MacGridLineSpec(
                glyph: standing == .needsYou ? .needsYou : .agent,
                failed: standing == .failed,
                you: standing == .needsYou,
                working: standing == .running,
                rail: group.open ? RailJoin(continues: true) : rail,
                verb: ChatWords.subagentGroup(groupState?.agents ?? UInt32(group.agents.count)),
                metaAttributed: groupState.map(Self.groupMetaAttributed),
                opens: true,
                open: group.open,
                toggle: { chat.toggleGroup(group) }))
            if group.open {
                appendKind(
                    row: row, chat: chat, rail: rail, expanded: expanded, opened: opened, live: live,
                    host: host, highlighting: highlighting, openAgent: openAgent,
                    links: links, into: &specs)
            }
        } else {
            switch row.placement {
            case .own, .kept:
                appendKind(
                    row: row, chat: chat, rail: rail, expanded: expanded, opened: opened, live: live,
                    host: host, highlighting: highlighting, openAgent: openAgent,
                    links: links, into: &specs)
            case .under(let counts, let clauses, let open):
                let words = Self.runWords(row: row, counts: counts, clauses: clauses)
                specs.append(MacGridLineSpec(
                    glyph: .layers, rail: RailJoin(continues: true), verb: words,
                    opens: true, open: open,
                    toggle: { if let run = row.run { chat.toggleRun(run) } }))
                appendKind(
                    row: row, chat: chat, rail: rail, expanded: expanded, opened: opened, live: live,
                    host: host, highlighting: highlighting, openAgent: openAgent,
                    links: links, into: &specs)
            case .folded(let counts, let clauses, let kept):
                let words = Self.runWords(row: row, counts: counts, clauses: clauses)
                specs.append(MacGridLineSpec(
                    glyph: .layers, rail: kept ? RailJoin(continues: true) : rail, verb: words,
                    opens: true, open: false,
                    toggle: { if let run = row.run { chat.toggleRun(run) } }))
                if kept {
                    appendKind(
                        row: row, chat: chat, rail: rail, expanded: expanded, opened: opened, live: live,
                        host: host, highlighting: highlighting, openAgent: openAgent,
                        links: links, into: &specs)
                }
            }
        }

        // The dot goes where the next step will come: on the cell's last line.
        if pulsing, !specs.isEmpty { specs[specs.count - 1].working = true }

        // Reuse existing MacGridLineView subviews in place to avoid addSubview/removeFromSuperview churn.
        for (i, spec) in specs.enumerated() {
            let v: MacGridLineView
            if i < lines.count {
                v = lines[i]
                v.isHidden = false
            } else {
                v = MacGridLineView()
                addSubview(v)
                lines.append(v)
            }
            v.configure(spec)
        }
        if specs.count < activeLineCount {
            for i in specs.count..<activeLineCount {
                lines[i].prepareForReuse()
                lines[i].isHidden = true
            }
        }
        activeLineCount = specs.count

        if let closing = row.closing {
            let tv = closingView ?? {
                let v = MacSelectableTextView()
                addSubview(v)
                closingView = v
                return v
            }()
            tv.isHidden = false
            tv.setAttributedText(NSAttributedString(string: closing.words, attributes: [
                .font: MacFeedTypography.stepFont,
                .foregroundColor: closing.failed ? Palette.nsFailure : Palette.nsTextSecondary,
            ]))
        } else {
            closingView?.isHidden = true
        }
        contentDirty = true
    }

    private func appendKind(
        row: Row, chat: any ChatSurface, rail: RailJoin, expanded: Bool, opened: OpenedAgent?,
        live: Activity?, host: String, highlighting: CodeHighlighting,
        openAgent: @escaping @MainActor (AgentKey) -> Void,
        links: MessageLinks,
        into specs: inout [MacGridLineSpec]
    ) {
        let toggle: () -> Void = { chat.toggle(row.id) }
        let denial: String? = {
            guard let d = row.decision, d.outcome == .denied, let note = d.note, !note.isEmpty else { return nil }
            return ChatWords.firstLine(note)
        }()
        func glyph(_ phase: CallPhase, _ done: AmuxIcon) -> AmuxIcon {
            switch phase {
            case .asking: .needsYou
            case .denied, .cancelled: .ban
            case .pending, .running, .succeeded, .failed: done
            }
        }
        func accented(_ phase: CallPhase) -> Bool { row.attention && phase == .asking }

        switch row.kind {
        case .prompt(let text, let steered):
            let p = MacPromptCell()
            p.configure(
                parts: text, steered: steered, expanded: expanded, toggle: toggle, highlighting: highlighting,
                attachments: lastAttachmentRevision, links: links)
            addSubview(p)
            inlinePrompt = p

        case .prose(let parts, let streaming, let workingNote):
            let prose = MacProseBlockListView()
            let allBlocks = parts.flatMap { part -> [ProseBlock] in
                if case .text(let md) = part { return md.blocks }
                return []
            }
            prose.configure(blocks: allBlocks, streaming: streaming, quiet: workingNote, highlighting: highlighting)
            addSubview(prose)
            inlineProse = prose

        case .turnLine, .earlierWork:
            let f = MacFoldLineCell()
            f.configure(row: row, host: host) {
                if let turn = row.foldedTurn { chat.toggleTurn(turn, at: row.id) }
            }
            addSubview(f)
            inlineFold = f

        case .compaction(let before, let after, let automatic, let idle):
            let r = MacRuleCell()
            r.configure(label: ChatWords.compaction(before: before, after: after, automatic: automatic, idle: idle))
            addSubview(r)
            inlineRule = r

        case .boundary(let kind, let cause):
            let r = MacRuleCell()
            r.configure(label: ChatWords.boundary(kind, cause: cause))
            addSubview(r)
            inlineRule = r

        case .thinking(let text, let open, let durationMs):
            specs.append(MacGridLineSpec(
                glyph: .brain, rail: rail,
                verb: ChatWords.thinking(open: open, durationMs: durationMs),
                detail: expanded && !text.isEmpty ? text : nil, proseDetail: true,
                live: live, opens: !text.isEmpty, open: expanded, toggle: toggle))

        case .toolCall(let server, let tool, let fact, let state, let result):
            specs.append(MacGridLineSpec(
                glyph: glyph(state, .wrench), accented: accented(state), failed: state == .failed,
                rail: rail,
                verb: ChatWords.verb(state, row, wants: "Wants to use", doing: "Using", done: "Used"),
                subject: server.isEmpty ? tool : "\(server) · \(tool)",
                meta: ChatWords.meta([fact, state == .failed ? "failed" : ""], row, verbPhase: state, note: false),
                quote: denial, detail: expanded && !result.isEmpty ? result : nil,
                live: live, opens: !result.isEmpty, open: expanded, toggle: toggle))

        case .child(let action, let name, let hostName, let kind, let state, let result):
            let verb: String = switch (action, state) {
            case (.start, .failed), (.startTopLevel, .failed): "Couldn’t start"
            case (.stop, .failed): "Couldn’t stop"
            case (.start, _), (.startTopLevel, _): ChatWords.verb(state, row, wants: "Wants to start", doing: "Starting", done: "Started")
            case (.stop, _): ChatWords.verb(state, row, wants: "Wants to stop", doing: "Stopping", done: "Stopped")
            }
            let who = !name.isEmpty ? name
                : action == .startTopLevel ? "an agent" : "a subagent"
            if let opened {
                let standing = opened.standing
                let text = [ChatWords.meta([kind], row, verbPhase: state, note: false), standing.words]
                    .filter { !$0.isEmpty }.joined(separator: " · ")
                specs.append(MacGridLineSpec(
                    glyph: standing == .needsYou ? .needsYou : glyph(state, .userPlus),
                    accented: accented(state), failed: state == .failed, you: standing == .needsYou,
                    rail: rail, verb: verb, subject: hostName.isEmpty ? who : "\(who) on \(hostName)",
                    metaAttributed: NSAttributedString(string: text, attributes: [
                        .font: MacFeedTypography.stepFont, .foregroundColor: Self.standingInk(standing),
                    ]),
                    quote: denial, live: live, opens: true, onward: true,
                    toggle: { openAgent(opened.agent) }))
            } else {
                specs.append(MacGridLineSpec(
                    glyph: glyph(state, action == .stop ? .userMinus : .userPlus),
                    accented: accented(state), failed: state == .failed, rail: rail, verb: verb,
                    subject: hostName.isEmpty ? who : "\(who) on \(hostName)",
                    meta: ChatWords.meta([kind], row, verbPhase: state, note: false),
                    quote: denial, detail: expanded && !result.isEmpty ? result : nil,
                    live: live, opens: !result.isEmpty, open: expanded, toggle: toggle))
            }

        case .fileChange(let files, let state):
            let tail = ChatWords.meta([ChatWords.state(state, decided: row.decision != nil) ?? ""], row, note: false)
            if files.isEmpty {
                specs.append(MacGridLineSpec(
                    glyph: glyph(state, .filePen), accented: accented(state), failed: state == .failed,
                    rail: rail, verb: "Editing", meta: tail, quote: denial, live: live))
            } else {
                for (index, file) in files.enumerated() {
                    let words = Self.fileWords(file)
                    specs.append(MacGridLineSpec(
                        glyph: glyph(state, words.glyph), accented: accented(state), failed: state == .failed,
                        rail: index == files.count - 1 ? rail : RailJoin(continues: true),
                        verb: words.verb, subject: file.path,
                        file: state == .succeeded ? fileRowLink(file: file) : nil, meta: index == 0 ? tail : "",
                        change: words.change, headTruncation: true, quote: index == 0 ? denial : nil,
                        live: index == 0 ? live : nil))
                }
            }

        case .command(let command, let description, let state, let exitCode, let trimmed, let tail, let lineCount, let durationMs):
            var meta: [String] = []
            if let exitCode, exitCode != 0 { meta.append("exit \(exitCode)") }
            else if exitCode == nil, state == .failed { meta.append("failed") }
            if let durationMs { meta.append(ChatWords.duration(durationMs)) }
            let openedTail = expanded ? StepTail(lines: tail, total: Int(lineCount), trimmed: trimmed) : nil
            if let said = ChatWords.described(description) {
                specs.append(MacGridLineSpec(
                    glyph: glyph(state, .terminal), accented: accented(state), failed: state == .failed,
                    rail: rail, verb: said,
                    meta: ChatWords.meta(meta + [ChatWords.describedState(state, decided: row.decision != nil) ?? ""], row, note: false),
                    note: ChatWords.commandLine(command), codeNote: true,
                    quote: denial, tail: openedTail, live: live, opens: !tail.isEmpty, open: expanded, toggle: toggle))
            } else {
                specs.append(MacGridLineSpec(
                    glyph: glyph(state, .terminal), accented: accented(state), failed: state == .failed,
                    rail: rail,
                    verb: ChatWords.verb(state, row, wants: "Wants to run", doing: "Running", done: "Ran"),
                    subject: ChatWords.firstLine(command),
                    meta: ChatWords.meta(meta, row, verbPhase: state, note: false),
                    quote: denial, tail: openedTail, live: live, opens: !tail.isEmpty, open: expanded, toggle: toggle))
            }

        case .explore(let verb, let subject, let state, let result):
            specs.append(MacGridLineSpec(
                glyph: glyph(state, verb.symbol), accented: accented(state), failed: state == .failed,
                rail: rail, verb: ChatWords.explore(verb), subject: subject,
                file: row.reads,
                meta: ChatWords.meta([ChatWords.state(state, decided: row.decision != nil) ?? ""], row, note: false),
                headTruncation: true, quote: denial, detail: expanded && !result.isEmpty ? result : nil,
                live: live, opens: !result.isEmpty, open: expanded, toggle: toggle))

        case .subagent(let description, let continued, _, let state, let answer, let durationMs):
            let standing = AgentStanding.of(opened, call: state)
            let verb = continued ? "Continued" : "Subagent"
            if row.opens != nil {
                specs.append(MacGridLineSpec(
                    glyph: standing == .needsYou ? .needsYou : .agent,
                    failed: standing == .failed, you: standing == .needsYou, working: standing.live,
                    rail: rail, verb: verb,
                    subject: description.isEmpty ? opened?.name ?? "" : ChatWords.firstLine(description),
                    proseSubject: true,
                    metaAttributed: NSAttributedString(string: standing.words, attributes: [
                        .font: MacFeedTypography.stepFont, .foregroundColor: Self.standingInk(standing),
                    ]),
                    detail: standing.live || answer.isEmpty ? nil : answer, proseDetail: true, detailLines: 2,
                    live: live, opens: opened != nil, onward: true,
                    toggle: { if let opened { openAgent(opened.agent) } }))
            } else {
                specs.append(MacGridLineSpec(
                    glyph: .agent, failed: standing == .failed, rail: rail, verb: verb,
                    subject: ChatWords.firstLine(description), proseSubject: true,
                    meta: [standing.words, standing.live ? "" : durationMs.map(ChatWords.duration) ?? ""]
                        .filter { !$0.isEmpty }.joined(separator: " · "),
                    detail: standing.live || answer.isEmpty ? nil : answer, proseDetail: true,
                    detailLines: expanded ? nil : 2, live: live, opens: true, open: expanded, toggle: toggle))
            }

        case .task(let description, let state, let result, let exitCode):
            specs.append(MacGridLineSpec(
                glyph: glyph(state, .cog), failed: state == .failed, rail: rail,
                verb: ChatWords.backgroundTask(state, description),
                meta: state == .failed ? exitCode.map { "exit \($0)" } ?? "" : "",
                detail: expanded && !result.isEmpty ? result : nil,
                live: live, opens: !result.isEmpty, open: expanded, toggle: toggle))

        case .background(let command, let description, let running, _):
            let said = ChatWords.described(description)
            specs.append(MacGridLineSpec(
                glyph: .play, rail: rail, verb: said ?? "In background",
                subject: said == nil ? ChatWords.firstLine(command) : "",
                meta: said == nil
                    ? (running ? "running" : "finished")
                    : (running ? "in background · running" : "in background · finished"),
                note: said == nil ? nil : ChatWords.commandLine(command), codeNote: true, live: live))

        case .image(let image, let path, let generated):
            specs.append(MacGridLineSpec(
                glyph: .image, rail: rail, verb: generated ? "Generated image" : "Image",
                subject: path.isEmpty ? image?.name ?? "" : path,
                meta: image.map { ChatWords.bytes($0.size) } ?? "", live: live))
            if let image, let data = chat.bytes(of: image), let picture = NSImage(data: data) {
                let iv = NSImageView(image: picture)
                iv.imageScaling = .scaleProportionallyUpOrDown
                iv.wantsLayer = true
                iv.layer?.cornerRadius = Radius.well
                iv.layer?.masksToBounds = true
                addSubview(iv)
                inlineImageView = iv
                let sz = picture.size
                inlineImageAspect = (sz.width > 0 && sz.height > 0) ? (sz.height / sz.width) : 0.75
            }

        case .slashOutput(let command, let args, let output):
            specs.append(MacGridLineSpec(
                glyph: .slash, rail: rail, verb: command, subject: args,
                detail: output.isEmpty ? nil : output, detailLines: expanded ? nil : 6,
                live: live, opens: !output.isEmpty, open: expanded, toggle: toggle))

        case .ask(let ask):
            appendAsk(ask, rail: rail, live: live, highlighting: highlighting, into: &specs)

        case .error(let errorKind, let message, let attempts, let gaveUp):
            let detailed = !errorKind.isEmpty && !message.isEmpty
            specs.append(MacGridLineSpec(
                glyph: .triangleAlert, failed: true, rail: rail,
                verb: errorKind.isEmpty ? ChatWords.firstLine(message) : errorKind,
                meta: attempts <= 1 ? "" : gaveUp ? "gave up after \(attempts) tries" : "\(attempts) tries",
                detail: detailed ? message : nil, detailLines: expanded ? nil : 3,
                live: live, opens: detailed, open: expanded, toggle: toggle))

        case .modelSwitch(let to, let reason):
            specs.append(MacGridLineSpec(
                glyph: .arrowLeftRight, rail: rail, verb: "Switched to", subject: to,
                note: reason.isEmpty ? nil : reason, live: live))

        case .agentMessage(let from, let kind, let text, let to, let sent, let rejection):
            let meta: String = switch (kind, sent) {
            case (.finished, _): "finished"
            case (.failed, _): "failed"
            case (_, .sending): "sending"
            case (_, .rejected): "not delivered · \(rejection)"
            default: ""
            }
            specs.append(MacGridLineSpec(
                glyph: to.isEmpty ? .cornerDownLeft : .cornerUpRight, failed: sent == .rejected,
                rail: rail, verb: to.isEmpty ? "From" : "To", subject: to.isEmpty ? from : to,
                meta: meta,
                detail: ChatWords.text(of: text).trimmingCharacters(in: .whitespacesAndNewlines),
                proseDetail: true, detailLines: expanded ? nil : 1,
                live: live, opens: true, open: expanded, toggle: toggle))

        case .autoReview(let status, let statusWord, let risk, let rationale, _):
            specs.append(MacGridLineSpec(
                glyph: .shieldCheck, rail: rail, verb: ChatWords.autoReview(status, statusWord),
                meta: risk.isEmpty ? "" : "\(risk) risk",
                detail: expanded && !rationale.isEmpty ? rationale : nil, proseDetail: true,
                live: live, opens: !rationale.isEmpty, open: expanded, toggle: toggle))

        case .notice(let reason, let severity, let title, let text):
            let said = ChatWords.notice(reason, title: title, text: text)
            let g: AmuxIcon = switch severity {
            case .error: .triangleAlert
            case .warning: .circleAlert
            case .info: .info
            }
            specs.append(MacGridLineSpec(
                glyph: g, failed: severity == .error, rail: rail, verb: said.subject,
                detail: said.rest.isEmpty ? nil : said.rest, proseDetail: true,
                detailLines: expanded ? nil : 3, live: live, opens: !said.rest.isEmpty,
                open: expanded, toggle: toggle))

        case .unrecognized(let what, let summary):
            specs.append(MacGridLineSpec(
                glyph: .fileQuestion, rail: rail, verb: "Can’t show", subject: what,
                note: summary.isEmpty ? nil : ChatWords.firstLine(summary), live: live))

        case .hidden:
            break
        }
    }

    private func appendAsk(
        _ ask: AskRow, rail: RailJoin, live: Activity?, highlighting: CodeHighlighting,
        into specs: inout [MacGridLineSpec]
    ) {
        switch ask {
        case .plan(let title, let body, let verdict, _, _, let note, let writing):
            let verb: String = switch verdict {
            case .open: "Plan proposed"
            case .approved, .approvedSwitching: "Plan approved"
            case .sentBack: "Plan sent back"
            case .dismissed: "Plan dismissed"
            }
            specs.append(MacGridLineSpec(
                glyph: .listChecks, accented: verdict == .open, rail: rail,
                verb: verb, subject: title ?? "", meta: writing ? "writing" : "", note: note, live: live))
            let well = MacWellView(fill: Palette.nsWell, border: nil, cornerRadius: Radius.card)
            let prose = MacProseBlockListView()
            prose.configure(blocks: body.blocks, streaming: writing, quiet: false, highlighting: highlighting)
            well.addSubview(prose)
            addSubview(well)
            inlineProseWell = well
            inlineProse = prose
        case .questions(let questions, let answers, _, let reply, let resolution):
            for (index, q) in questions.enumerated() {
                let answered = index < answers.count ? ChatWords.answer(answers[index]) : ""
                specs.append(MacGridLineSpec(
                    glyph: resolution == .open ? .needsYou : .circleHelp,
                    accented: resolution == .open,
                    rail: index == questions.count - 1 && reply == nil ? rail : RailJoin(continues: true),
                    verb: q.header.isEmpty ? "Asked" : q.header, subject: q.question,
                    meta: ChatWords.resolution(resolution, answered: answered), proseDetail: true))
            }
            if let reply {
                specs.append(MacGridLineSpec(glyph: .messageSquareText, rail: rail, verb: "You replied", note: reply))
            }
        case .form(let server, let message, let fields, let resolution):
            specs.append(MacGridLineSpec(
                glyph: .listChecks, accented: resolution == .open, rail: rail,
                verb: server, subject: message,
                meta: ChatWords.resolution(resolution, answered: "Sent \(fields.count) fields")))
        case .link(let server, let message, let url, let resolution):
            specs.append(MacGridLineSpec(
                glyph: .link, accented: resolution == .open, rail: rail,
                verb: server, subject: message,
                meta: ChatWords.resolution(resolution, answered: "Opened"), note: url))
        case .grant(let reason, _, _, _, _, _, let resolution):
            specs.append(MacGridLineSpec(
                glyph: .lockOpen, accented: resolution == .open, rail: rail,
                verb: "Asked for access", subject: reason,
                meta: ChatWords.resolution(resolution, answered: "Granted")))
        }
    }

    private static func runWords(row: Row, counts: RunCounts, clauses: [RunClause]) -> String {
        if !clauses.isEmpty { return ChatWords.run(clauses: clauses) }
        return row.run.map { ChatWords.run($0, counts: counts) } ?? ""
    }

    private static func standingInk(_ standing: AgentStanding) -> NSColor {
        switch standing {
        case .needsYou: Palette.nsYou
        case .failed: Palette.nsFailure
        case .running, .idle, .done, .stopped: Palette.nsTextTertiary
        }
    }

    private static func groupMetaAttributed(_ state: GroupState) -> NSAttributedString {
        let out = NSMutableAttributedString()
        for (i, part) in ChatWords.subagentGroupParts(state).enumerated() {
            if i > 0 {
                out.append(NSAttributedString(string: " · ", attributes: [
                    .font: MacFeedTypography.stepFont, .foregroundColor: Palette.nsTextTertiary,
                ]))
            }
            out.append(NSAttributedString(string: part.standing.countWords(part.count), attributes: [
                .font: MacFeedTypography.stepFont, .foregroundColor: standingInk(part.standing),
            ]))
        }
        return out
    }

    private static func fileWords(_ file: FileRow) -> (glyph: AmuxIcon, verb: String, change: (UInt32, UInt32)?) {
        switch file.change {
        case .edited: (.filePen, "", (file.added, file.removed))
        case .created(let lines): (.filePlus, "Created", (lines, 0))
        case .deleted: (.fileX, "Deleted", nil)
        case .moved(let to): (.fileSymlink, "Moved to \(to)", nil)
        case .writing(let lines): (.filePlus, "Writing", (lines, 0))
        }
    }

    override func preferredHeight(forWidth width: CGFloat) -> CGFloat {
        var y: CGFloat = 0
        for i in 0..<activeLineCount { y += lines[i].preferredHeight(forWidth: width) }
        if inlineProseWell != nil, let prose = inlineProse {
            let innerW = max(1, width - GridLine.text - 24)
            y += 8 + prose.preferredHeight(forWidth: innerW) + 24 + 12
        } else if let prose = inlineProse {
            y += prose.preferredHeight(forWidth: width) + 14
        }
        if inlineImageView != nil {
            let maxW = min(420, max(1, width - GridLine.text))
            let imgH = min(320, maxW * inlineImageAspect)
            y += 6 + imgH + 10
        }
        if let p = inlinePrompt { y += p.preferredHeight(forWidth: width) }
        if let f = inlineFold { y += f.preferredHeight(forWidth: width) }
        if let r = inlineRule { y += r.preferredHeight(forWidth: width) }
        if let closingView, !closingView.isHidden { y += closingView.measureHeight(forWidth: width) + 14 }
        return y
    }

    override func layout() {
        super.layout()
        contentDirty = false
        let w = bounds.width
        var y: CGFloat = 0
        for i in 0..<activeLineCount {
            let line = lines[i]
            let h = line.preferredHeight(forWidth: w)
            line.stand(at: CGRect(x: 0, y: y, width: w, height: h))
            y += h
        }
        if let well = inlineProseWell, let prose = inlineProse {
            y += 8
            let wellW = max(1, w - GridLine.text)
            let innerW = max(1, wellW - 24)
            let ph = prose.preferredHeight(forWidth: innerW)
            well.frame = CGRect(x: GridLine.text, y: y, width: wellW, height: ph + 24)
            prose.stand(at: CGRect(x: 12, y: 12, width: innerW, height: ph))
            y += ph + 24 + 12
        } else if let prose = inlineProse {
            let ph = prose.preferredHeight(forWidth: w)
            prose.stand(at: CGRect(x: 0, y: y, width: w, height: ph))
            y += ph + 14
        }
        if let iv = inlineImageView {
            y += 6
            let maxW = min(420, max(1, w - GridLine.text))
            let imgH = min(320, maxW * inlineImageAspect)
            let imgW = min(maxW, imgH / max(0.01, inlineImageAspect))
            iv.frame = CGRect(x: GridLine.text, y: y, width: imgW, height: imgH)
            y += imgH + 10
        }
        if let p = inlinePrompt {
            let h = p.preferredHeight(forWidth: w)
            p.place(at: CGRect(x: 0, y: y, width: w, height: h))
            y += h
        }
        if let f = inlineFold {
            let h = f.preferredHeight(forWidth: w)
            f.place(at: CGRect(x: 0, y: y, width: w, height: h))
            y += h
        }
        if let r = inlineRule {
            let h = r.preferredHeight(forWidth: w)
            r.place(at: CGRect(x: 0, y: y, width: w, height: h))
            y += h
        }
        if let closingView, !closingView.isHidden {
            let ch = closingView.measureHeight(forWidth: w)
            closingView.frame = CGRect(x: 0, y: y, width: w, height: ch)
        }
    }
}
