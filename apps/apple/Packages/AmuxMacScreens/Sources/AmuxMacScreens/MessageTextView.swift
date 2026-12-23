import func AmuxAppCore.draftRuns
import func AmuxAppCore.pastesAsAttachment
import AmuxValues
import AppKit

/// A key the field offers to what is listed over it before taking it.
enum DraftKey: Equatable {
    case up
    case down
    case tab
    case escape
}

/// The field from outside it: gives it the keys and puts files where its
/// caret is.
@MainActor
final class DraftFieldHandle {
    weak var view: MessageTextView?
    private var wanted = false

    /// Gives the field the keys, once it is in a window.
    func focus() {
        wanted = true
        take()
    }

    /// Gives the field the keys now, if they were asked for and it is in a
    /// window.
    func take() {
        guard wanted, let view, let window = view.window else { return }
        wanted = false
        if window.firstResponder !== view { window.makeFirstResponder(view) }
    }

    /// Ends what an input method is composing, so that what is done next is
    /// done with the last word in.
    func finish() { view?.finish() }

    /// Attaches files where the caret is, and the keys go to the field.
    func attach(_ files: [URL]) {
        view?.attach(files)
        focus()
    }
}

/// Scrolls the field once it holds more than it shows.
@MainActor
final class MessageScrollView<Field: MessageTextView>: NSScrollView {
    let field: Field
    var lines: ClosedRange<Int> {
        didSet {
            if lines != oldValue { updateHeight() }
        }
    }
    var onHeightChanged: (@MainActor () -> Void)?
    private var heightConstraint: NSLayoutConstraint?
    private var lastMeasuredWidth: CGFloat = 0

    init(_ field: Field, lines: ClosedRange<Int> = 2...12) {
        self.field = field
        self.lines = lines
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        drawsBackground = false
        borderType = .noBorder
        hasVerticalScroller = true
        autohidesScrollers = true
        scrollerStyle = .overlay
        verticalScrollElasticity = .none
        documentView = field
        let initialHeight = field.height(forWidth: 600, lines: lines)
        let constraint = heightAnchor.constraint(equalToConstant: initialHeight)
        constraint.priority = .defaultHigh
        constraint.isActive = true
        heightConstraint = constraint
        field.onHeightInvalidated = { [weak self] in self?.updateHeight() }
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not drawn from a nib") }

    func updateHeight() {
        let width = bounds.width > 1 ? bounds.width : (lastMeasuredWidth > 1 ? lastMeasuredWidth : 600)
        lastMeasuredWidth = width
        let next = field.height(forWidth: width, lines: lines)
        guard let heightConstraint, abs(heightConstraint.constant - next) > 0.5 else { return }
        heightConstraint.constant = next
        invalidateIntrinsicContentSize()
        onHeightChanged?()
    }

    override var intrinsicContentSize: NSSize {
        NSSize(width: NSView.noIntrinsicMetric, height: heightConstraint?.constant ?? 48)
    }

    override func layout() {
        super.layout()
        if bounds.width > 1, abs(bounds.width - lastMeasuredWidth) > 0.5 {
            updateHeight()
        }
    }

    /// The field's height follows its words a moment after they change: the
    /// caret is brought back into view in the room there is now.
    override func tile() {
        super.tile()
        let size = contentSize
        guard size.width > 0 else { return }
        field.fit(size)
        field.revealCaret()
    }
}

/// The text view a message is written in, whoever keeps the message: how it
/// looks, how tall it stands, what its keys do and what may be put in it.
/// What becomes of the words is its subclass's.
@MainActor
class MessageTextView: PreviewlessTextView {
    var submit: () -> Void = {}
    var key: (DraftKey) -> Bool = { _ in false }
    var dropFolder: (URL) -> Bool = { _ in false }
    var focused: (Bool) -> Void = { _ in }
    var dropping: (Bool) -> Void = { _ in }
    var onHeightInvalidated: (@MainActor () -> Void)?
    weak var handle: DraftFieldHandle?
    var placeholder = "" {
        didSet {
            guard placeholder != oldValue else { return }
            setAccessibilityLabel(placeholder)
            needsDisplay = true
        }
    }
    /// What ⌘V reads; a test hands in its own.
    var pasteboard = NSPasteboard.general

    fileprivate let undos = UndoManager()
    let words = NSTextStorage()
    fileprivate let manager = NSLayoutManager()
    fileprivate let container = NSTextContainer(size: NSSize(width: 100, height: CGFloat.greatestFiniteMagnitude))

    static let plain: [NSAttributedString.Key: Any] = {
        let paragraph = NSMutableParagraphStyle()
        paragraph.lineSpacing = 6
        return [.font: Faces.ui(.prose), .foregroundColor: Palette.nsText, .paragraphStyle: paragraph]
    }()

    init() {
        container.lineFragmentPadding = 0
        container.widthTracksTextView = false
        manager.addTextContainer(container)
        words.addLayoutManager(manager)
        super.init(frame: .zero, textContainer: container)
        drawsBackground = false
        isRichText = true
        importsGraphics = false
        allowsUndo = true
        usesFontPanel = false
        usesRuler = false
        usesInspectorBar = false
        textContainerInset = .zero
        isVerticallyResizable = true
        isHorizontallyResizable = false
        maxSize = NSSize(width: CGFloat.greatestFiniteMagnitude, height: CGFloat.greatestFiniteMagnitude)
        // Code, commands, paths and identifiers are typed here: curly quotes,
        // long dashes, replacements and spelling corrections all rewrite them
        // behind the person's back, whatever the Mac's own setting. Nor is
        // anything underlined: a message to an agent is full of identifiers,
        // paths and commands the spelling dictionary marks as wrong.
        isAutomaticQuoteSubstitutionEnabled = false
        isAutomaticDashSubstitutionEnabled = false
        isAutomaticLinkDetectionEnabled = false
        isAutomaticDataDetectionEnabled = false
        isAutomaticSpellingCorrectionEnabled = false
        isAutomaticTextReplacementEnabled = false
        isContinuousSpellCheckingEnabled = false
        isGrammarCheckingEnabled = false
        smartInsertDeleteEnabled = false
        typingAttributes = Self.plain
        insertionPointColor = Palette.nsText
        delegate = self
        registerForDraggedTypes(acceptableDragTypes)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not drawn from a nib") }

    // MARK: - What its subclass does

    /// The words changed, whether a person or the subclass changed them.
    func changed() {}

    /// Ends what an input method is composing.
    func finish() {}

    /// Puts files where the caret is.
    func attach(_ files: [URL]) {}

    /// Puts a picture that is in no file where the caret is, as PNG.
    func attach(picture png: Data) {}

    /// Puts words pasted at once in as one attachment.
    func attach(pasted words: String) {}

    // MARK: - How it looks

    override func didChangeText() {
        super.didChangeText()
        // Words still being composed by an input method keep its marks.
        if !hasMarkedText() { restyle() }
        changed()
        resized()
    }

    func forgetUndo() { undos.removeAllActions() }

    func resized() {
        needsDisplay = true
        onHeightInvalidated?()
        enclosingScrollView?.invalidateIntrinsicContentSize()
        revealCaret()
    }

    /// The words' markdown shown as it will read: only styles, over the
    /// characters as typed (`draftRuns`, the reading every client shares).
    ///
    /// Only characters whose style changed are touched: any attribute set
    /// has the text laid out again from there, and setting the whole of a
    /// long message's on every key had each key lay out all of it.
    func restyle() {
        var at = 0
        words.beginEditing()
        for run in draftRuns(text: words.string) {
            let start = max(Int(run.start), at)
            let end = min(Int(run.end), words.length)
            guard start < end else { continue }
            if at < start { style(NSRange(location: at, length: start - at), Self.plain) }
            style(NSRange(location: start, length: end - start), Self.plain.merging(Self.style(run.ink)) { $1 })
            at = end
        }
        if at < words.length { style(NSRange(location: at, length: words.length - at), Self.plain) }
        words.endEditing()
        typingAttributes = Self.plain
    }

    /// Gives `range` the style `wanted` wherever it has another.
    private func style(_ range: NSRange, _ wanted: [NSAttributedString.Key: Any]) {
        var at = range.location
        while at < NSMaxRange(range) {
            var same = NSRange()
            let has = words.attributes(at: at, longestEffectiveRange: &same, in: range)
            let differs = wanted.contains { key, value in
                (has[key] as? NSObject)?.isEqual(value) != true
            }
            if differs { words.addAttributes(wanted, range: same) }
            at = NSMaxRange(same)
        }
    }

    private static func style(_ ink: DraftInk) -> [NSAttributedString.Key: Any] {
        var out: [NSAttributedString.Key: Any] = [:]
        if ink.mark || ink.rail {
            out[.foregroundColor] = Palette.nsTextTertiary
        } else if ink.code || ink.quote {
            out[.foregroundColor] = Palette.nsTextSecondary
        }
        if ink.code {
            out[.font] = Faces.mono(.callout, weight: ink.bold ? .semibold : .regular, italic: ink.italic)
        } else if ink.bold || ink.italic {
            out[.font] = Faces.ui(.prose, weight: ink.bold ? .semibold : .regular, italic: ink.italic)
        }
        return out
    }

    // MARK: - Its size

    /// How tall the field stands at `width`: its words, from the fewest of
    /// `lines` to the most.
    func height(forWidth width: CGFloat, lines: ClosedRange<Int>) -> CGFloat {
        if abs(container.size.width - width) > 0.25 {
            container.size = NSSize(width: width, height: CGFloat.greatestFiniteMagnitude)
        }
        manager.ensureLayout(for: container)
        let used = max(manager.usedRect(for: container).maxY, manager.extraLineFragmentRect.maxY)
        let line = manager.defaultLineHeight(for: Faces.ui(.prose)) + 6
        return ceil(min(max(used, line * CGFloat(lines.lowerBound)), line * CGFloat(lines.upperBound)))
    }

    func fit(_ size: NSSize) {
        if abs(container.size.width - size.width) > 0.25 {
            container.size = NSSize(width: size.width, height: CGFloat.greatestFiniteMagnitude)
        }
        minSize = size
        sizeToFit()
        if frame.width != size.width { setFrameSize(NSSize(width: size.width, height: frame.height)) }
    }

    /// Scrolls to the caret; to the top when everything shows.
    func revealCaret() {
        guard let scroll = enclosingScrollView, scroll.contentSize.height > 0 else { return }
        manager.ensureLayout(for: container)
        if frame.height <= scroll.contentSize.height + 0.5 {
            if scroll.contentView.bounds.origin != .zero { scroll.contentView.setBoundsOrigin(.zero) }
        } else {
            scrollRangeToVisible(selectedRange())
        }
        scroll.reflectScrolledClipView(scroll.contentView)
    }

    override func draw(_ dirtyRect: NSRect) {
        super.draw(dirtyRect)
        guard words.length == 0, !hasMarkedText() else { return }
        var attributes = Self.plain
        attributes[.foregroundColor] = Palette.nsTextTertiary
        NSAttributedString(string: placeholder, attributes: attributes)
            .draw(with: NSRect(origin: .zero, size: bounds.size), options: [.usesLineFragmentOrigin])
    }

    // MARK: - Focus

    /// The caret stands as tall as a line of the words, not their line and
    /// the spacing under it: on a line nothing is written on yet, the one a
    /// new line opens, the text system counted the spacing in and drew a
    /// caret a third taller than the line beside it.
    override func drawInsertionPoint(in rect: NSRect, color: NSColor, turnedOn flag: Bool) {
        var caret = rect
        let font = (typingAttributes[.font] as? NSFont) ?? Faces.ui(.prose)
        caret.size.height = min(rect.height, ceil(manager.defaultLineHeight(for: font)))
        super.drawInsertionPoint(in: caret, color: color, turnedOn: flag)
    }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        handle?.take()
    }

    override func becomeFirstResponder() -> Bool {
        let took = super.becomeFirstResponder()
        if took { tell(true) }
        return took
    }

    override func resignFirstResponder() -> Bool {
        let gave = super.resignFirstResponder()
        if gave { tell(false) }
        return gave
    }

    /// Said once the keys have moved: they may move while the composer is
    /// being drawn.
    private func tell(_ has: Bool) {
        DispatchQueue.main.async { [weak self] in MainActor.assumeIsolated { self?.focused(has) } }
    }

    // MARK: - Keys

    /// Return submits, and with Shift or Option starts a new line. Both stay
    /// the input method's while it composes a word.
    override func keyDown(with event: NSEvent) {
        let isReturn = event.keyCode == 36 || event.keyCode == 76
        let held = event.modifierFlags.intersection([.command, .control, .option, .shift])
        guard isReturn, !hasMarkedText(), held.isDisjoint(with: [.command, .control]) else {
            return super.keyDown(with: event)
        }
        if held.isEmpty {
            if !event.isARepeat { submit() }
        } else {
            insertText("\n", replacementRange: selectedRange())
        }
    }

    override func doCommand(by selector: Selector) {
        switch selector {
        case #selector(moveUp(_:)): if !key(.up) { super.doCommand(by: selector) }
        case #selector(moveDown(_:)): if !key(.down) { super.doCommand(by: selector) }
        // A tab typed into a prompt is never wanted: what is listed over the
        // field takes it, or the keyboard goes on to the next control.
        case #selector(insertTab(_:)): if !key(.tab) { window?.selectNextKeyView(self) }
        case #selector(insertBacktab(_:)): window?.selectPreviousKeyView(self)
        // The text view would open its list of completions.
        case #selector(cancelOperation(_:)):
            if !key(.escape) { nextResponder?.tryToPerform(selector, with: self) }
        default: super.doCommand(by: selector)
        }
    }

    // MARK: - Chips

    override func mouseDown(with event: NSEvent) {
        let point = convert(event.locationInWindow, from: nil)
        if let hit = manager.chip(at: point, in: container), hit.cross {
            replace(NSRange(location: hit.at, length: 1), with: NSAttributedString())
            window?.makeFirstResponder(self)
            return
        }
        super.mouseDown(with: event)
    }

    /// Changes the text as typing would, told to the surface. One ⌘Z undoes
    /// it alone: the text view otherwise takes it into the typing before.
    final func replace(_ range: NSRange, with text: NSAttributedString) {
        breakUndoCoalescing()
        guard shouldChangeText(in: range, replacementString: text.string) else { return }
        words.replaceCharacters(in: range, with: text)
        setSelectedRange(NSRange(location: range.location + text.length, length: 0))
        didChangeText()
        breakUndoCoalescing()
    }

    // MARK: - Pasting and dropping

    override var readablePasteboardTypes: [NSPasteboard.PasteboardType] { [.fileURL, .png, .tiff, .string] }
    override var acceptableDragTypes: [NSPasteboard.PasteboardType] { readablePasteboardTypes }
    override var writablePasteboardTypes: [NSPasteboard.PasteboardType] { [.string] }

    /// Puts what is on `board` over the selection: files and pictures
    /// attached, a long run of words as one attachment, and anything else as
    /// words.
    @discardableResult
    func take(_ board: NSPasteboard) -> Bool {
        switch Pasted.on(board) {
        case .files(let files): attach(files)
        case .image(let png): attach(picture: png)
        case .words(let pasted):
            let words = pasted.replacingOccurrences(of: "\r\n", with: "\n").replacingOccurrences(of: "\r", with: "\n")
                .filter { $0 != "\u{FFFC}" }
            if pastesAsAttachment(pasted: words) {
                attach(pasted: words)
            } else {
                insertText(words, replacementRange: selectedRange())
            }
        case nil: return false
        }
        return true
    }

    /// "Pasted image.png", numbered past those the message already has, so
    /// each can be told from the others.
    static func pastedName(besides taken: Set<String>) -> String {
        let name = String(localized: "Pasted image")
        return ([name + ".png"] + (2...max(2, taken.count + 2)).map { "\(name) \($0).png" })
            .first { !taken.contains($0) } ?? name + ".png"
    }

    /// Chips are copied as their names.
    override func writeSelection(to board: NSPasteboard, types: [NSPasteboard.PasteboardType]) -> Bool {
        let text = words.attributedSubstring(from: selectedRange())
        guard text.length > 0 else { return false }
        board.clearContents()
        return board.setString(text.wordsWithChips, forType: .string)
    }

    override func copy(_ sender: Any?) {
        if selectedRange().length > 0 { _ = writeSelection(to: pasteboard, types: writablePasteboardTypes) }
    }

    override func cut(_ sender: Any?) {
        guard selectedRange().length > 0 else { return }
        copy(sender)
        replace(selectedRange(), with: NSAttributedString())
    }

    override func paste(_ sender: Any?) { take(pasteboard) }
    override func pasteAsPlainText(_ sender: Any?) { take(pasteboard) }
    override func pasteAsRichText(_ sender: Any?) { take(pasteboard) }

    /// A Service's answer, and what is dropped from elsewhere in the field.
    override func readSelection(from board: NSPasteboard, type: NSPasteboard.PasteboardType) -> Bool { take(board) }

    override func draggingEntered(_ sender: any NSDraggingInfo) -> NSDragOperation {
        if Self.attaches(sender) { dropping(true) }
        return super.draggingEntered(sender)
    }

    override func draggingExited(_ sender: (any NSDraggingInfo)?) {
        dropping(false)
        super.draggingExited(sender)
    }

    override func draggingEnded(_ sender: any NSDraggingInfo) {
        dropping(false)
        super.draggingEnded(sender)
    }

    /// Files land where they are dropped among the words; words are the text
    /// view's to move.
    override func performDragOperation(_ sender: any NSDraggingInfo) -> Bool {
        guard Self.attaches(sender) else { return super.performDragOperation(sender) }
        dropping(false)
        let board = sender.draggingPasteboard
        if case .files(let files) = Pasted.on(board), let folder = files.first(where: \.hasDirectoryPath) {
            return dropFolder(folder)
        }
        let point = convert(sender.draggingLocation, from: nil)
        setSelectedRange(NSRange(location: characterIndexForInsertion(at: point), length: 0))
        guard take(board) else { return false }
        window?.makeFirstResponder(self)
        return true
    }

    private static func attaches(_ sender: any NSDraggingInfo) -> Bool {
        switch Pasted.on(sender.draggingPasteboard) {
        case .files, .image: true
        case .words, nil: false
        }
    }
}

extension MessageTextView: NSTextViewDelegate {
    func undoManager(for view: NSTextView) -> UndoManager? { undos }
}

/// What on a pasteboard the composer takes.
enum Pasted: Equatable {
    /// Files copied in the Finder, or dragged from it.
    case files([URL])
    /// An image copied without words, such as a screenshot, as PNG. Words
    /// copied with an image are words to paste.
    case image(Data)
    case words(String)

    static func on(_ board: NSPasteboard) -> Pasted? {
        let options: [NSPasteboard.ReadingOptionKey: Any] = [.urlReadingFileURLsOnly: true]
        if let urls = board.readObjects(forClasses: [NSURL.self], options: options) as? [URL], !urls.isEmpty {
            return .files(urls)
        }
        if let words = board.string(forType: .string) { return .words(words) }
        if let png = board.data(forType: .png) { return .image(png) }
        if let tiff = board.data(forType: .tiff), let image = NSBitmapImageRep(data: tiff),
            let png = image.representation(using: .png, properties: [:])
        {
            return .image(png)
        }
        return nil
    }
}
