import AmuxValues
import AmuxWords
import AppKit
import SwiftUI
import UniformTypeIdentifiers

/// A message being written, to an agent or for one not started yet.
@MainActor
public protocol DraftSurface: AnyObject {
    /// The words, each attachment at its place among them.
    var message: Draft { get set }
    /// Takes a file or a picture to go with the message, for the field to
    /// place; nil when it is refused, which the screen says.
    func take(_ data: Data, name: String, mime: String, image: Bool) -> DraftAttachment?
    /// Whether words pasted at once stand as one attachment rather than in
    /// the line.
    func pastesAsAttachment(_ words: String) -> Bool
    /// An attachment's bytes, once they are here.
    func bytes(of blob: BlobRef) -> Data?
}

/// A key the field offers to what is listed over it before taking it.
enum DraftKey: Equatable {
    case up
    case down
    case tab
}

/// The field from outside it: gives it the keys and puts files where its
/// caret is.
@MainActor
final class DraftFieldHandle {
    fileprivate weak var view: DraftTextView?
    private var wanted = false

    /// Gives the field the keys, once it is in a window.
    func focus() {
        wanted = true
        take()
    }

    fileprivate func take() {
        guard wanted, let view, let window = view.window else { return }
        wanted = false
        if window.firstResponder !== view { window.makeFirstResponder(view) }
    }

    /// Attaches files where the caret is, and the keys go to the field.
    func attach(_ files: [URL]) {
        view?.attach(files)
        focus()
    }
}

/// The composer's field: words with their attachments standing among them
/// as chips, where each was put, its markdown shown as it will read. It
/// grows with what it holds up to `lines`, then scrolls, keeping the caret
/// in view.
///
/// An AppKit text view: SwiftUI's editor takes no views among its words,
/// tells nobody where a file was dropped, and does not follow its own caret
/// when a line break is put in for it.
struct DraftField: NSViewRepresentable {
    let surface: any DraftSurface
    /// The message as it was when the composer last drew, so the field is
    /// updated and measured again when it changes.
    let message: Draft
    let placeholder: String
    let lines: ClosedRange<Int>
    let handle: DraftFieldHandle
    let submit: () -> Void
    let key: (DraftKey) -> Bool
    /// Takes a folder dropped on the field; says whether it did.
    let dropFolder: (URL) -> Bool
    /// The field gained or lost the keys.
    let focused: (Bool) -> Void
    /// Files are being dragged over the field, or no longer are.
    let dropping: (Bool) -> Void

    func makeNSView(context: Context) -> DraftScrollView { DraftScrollView() }

    func updateNSView(_ scroll: DraftScrollView, context: Context) {
        let view = scroll.field
        view.submit = submit
        view.key = key
        view.dropFolder = dropFolder
        view.focused = focused
        view.dropping = dropping
        view.placeholder = placeholder
        handle.view = view
        view.handle = handle
        view.show(surface)
        handle.take()
    }

    func sizeThatFits(_ proposal: ProposedViewSize, nsView: DraftScrollView, context: Context) -> CGSize? {
        guard let width = proposal.width, width.isFinite, width > 0 else { return nil }
        return CGSize(width: width, height: nsView.field.height(forWidth: width, lines: lines))
    }
}

/// Scrolls the field once it holds more than it shows.
@MainActor
final class DraftScrollView: NSScrollView {
    let field = DraftTextView()

    init() {
        super.init(frame: .zero)
        drawsBackground = false
        borderType = .noBorder
        hasVerticalScroller = true
        autohidesScrollers = true
        scrollerStyle = .overlay
        verticalScrollElasticity = .none
        documentView = field
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not drawn from a nib") }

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

/// The text view a ``DraftField`` is made of.
@MainActor
final class DraftTextView: PreviewlessTextView {
    var submit: () -> Void = {}
    var key: (DraftKey) -> Bool = { _ in false }
    var dropFolder: (URL) -> Bool = { _ in false }
    var focused: (Bool) -> Void = { _ in }
    var dropping: (Bool) -> Void = { _ in }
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

    private weak var surface: (any DraftSurface)?
    /// The message as the field last wrote it or read it: one that differs
    /// was changed from outside (sent, quoted into, an attachment refused).
    private var known = Draft(parts: [])
    /// What the field was last copied or cut to, so a chip pasted back is
    /// the attachment and not its name.
    private static var copied: Copied?
    private let undos = UndoManager()
    private let words = NSTextStorage()
    private let manager = NSLayoutManager()
    private let container = NSTextContainer(size: NSSize(width: 100, height: CGFloat.greatestFiniteMagnitude))

    private struct Copied {
        let board: NSPasteboard.Name
        let change: Int
        let text: NSAttributedString
        weak var from: (any DraftSurface)?
    }

    private static let plain: [NSAttributedString.Key: Any] = {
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

    // MARK: - The message

    /// Shows the surface's message, unless it is the one the field wrote.
    func show(_ surface: any DraftSurface) {
        let other = self.surface !== surface
        self.surface = surface
        let message = surface.message
        guard other || message != known else { return }
        known = message
        let text = NSMutableAttributedString()
        for part in message.parts {
            switch part {
            case .text(let words): text.append(NSAttributedString(string: words, attributes: Self.plain))
            case .attachment(let attachment): text.append(chip(attachment))
            }
        }
        undos.removeAllActions()
        words.setAttributedString(text)
        restyle()
        setSelectedRange(NSRange(location: words.length, length: 0))
        resized()
    }

    /// The field's text as the message it is.
    private var written: Draft {
        var parts: [DraftPart] = []
        words.enumerateAttribute(.attachment, in: NSRange(location: 0, length: words.length)) { value, range, _ in
            if let drafted = (value as? AttachmentChip)?.drafted {
                parts.append(.attachment(drafted))
            } else {
                let said = (words.string as NSString).substring(with: range).filter { $0 != "\u{FFFC}" }
                guard !said.isEmpty else { return }
                if case .text(let before) = parts.last {
                    parts[parts.count - 1] = .text(before + said)
                } else {
                    parts.append(.text(said))
                }
            }
        }
        return Draft(parts: parts)
    }

    override func didChangeText() {
        super.didChangeText()
        // Words still being composed by an input method keep its marks.
        if !hasMarkedText() { restyle() }
        known = written
        surface?.message = known
        resized()
    }

    private func resized() {
        needsDisplay = true
        enclosingScrollView?.invalidateIntrinsicContentSize()
        revealCaret()
    }

    private func chip(_ attachment: DraftAttachment) -> NSAttributedString {
        AttachmentChip(attachment.view, drafted: attachment) { [weak surface] in surface?.bytes(of: $0) }
            .text(Self.plain)
    }

    /// The words' markdown shown as it will read: only styles, over the
    /// characters as typed (`draftRuns`, the reading every client shares).
    private func restyle() {
        let whole = NSRange(location: 0, length: words.length)
        words.beginEditing()
        words.addAttributes(Self.plain, range: whole)
        for run in draftRuns(text: words.string) {
            let start = Int(run.start)
            let end = min(Int(run.end), words.length)
            guard start < end else { continue }
            words.addAttributes(Self.style(run.ink), range: NSRange(location: start, length: end - start))
        }
        words.endEditing()
        typingAttributes = Self.plain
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
        // field takes it, or nothing does.
        case #selector(insertTab(_:)): _ = key(.tab)
        case #selector(insertBacktab(_:)): break
        // The text view would open its list of completions.
        case #selector(cancelOperation(_:)): nextResponder?.tryToPerform(selector, with: self)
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
    private func replace(_ range: NSRange, with text: NSAttributedString) {
        breakUndoCoalescing()
        guard shouldChangeText(in: range, replacementString: text.string) else { return }
        words.replaceCharacters(in: range, with: text)
        setSelectedRange(NSRange(location: range.location + text.length, length: 0))
        didChangeText()
        breakUndoCoalescing()
    }

    /// Puts attachments over the selection, parted by spaces from each other
    /// and from the words beside them, the caret after them.
    private func place(_ attachments: [DraftAttachment]) {
        guard !attachments.isEmpty else { return }
        let range = selectedRange()
        let space = NSAttributedString(string: " ", attributes: Self.plain)
        let text = NSMutableAttributedString()
        if range.location > 0, !isSpace(at: range.location - 1) { text.append(space) }
        for (index, attachment) in attachments.enumerated() {
            if index > 0 { text.append(space) }
            text.append(chip(attachment))
        }
        let before = NSMaxRange(range)
        let spaced = before < words.length && isSpace(at: before)
        if !spaced { text.append(space) }
        replace(range, with: text)
        if spaced { setSelectedRange(NSRange(location: selectedRange().location + 1, length: 0)) }
    }

    private func isSpace(at index: Int) -> Bool {
        guard let scalar = Unicode.Scalar((words.string as NSString).character(at: index)) else { return false }
        return scalar.properties.isWhitespace
    }

    /// Attaches files where the caret is, each read from disk now.
    func attach(_ files: [URL]) {
        guard let surface else { return }
        place(files.compactMap { url in
            // Mapped: one too large is refused by its size, unread.
            guard let data = try? Data(contentsOf: url, options: .mappedIfSafe) else { return nil }
            let type = UTType(filenameExtension: url.pathExtension)
            return surface.take(
                data, name: url.lastPathComponent, mime: type?.preferredMIMEType ?? "application/octet-stream",
                image: type?.conforms(to: .image) ?? false)
        })
    }

    // MARK: - Pasting, dropping and copying

    override var readablePasteboardTypes: [NSPasteboard.PasteboardType] { [.fileURL, .png, .tiff, .string] }
    override var acceptableDragTypes: [NSPasteboard.PasteboardType] { readablePasteboardTypes }
    override var writablePasteboardTypes: [NSPasteboard.PasteboardType] { [.string] }

    override func paste(_ sender: Any?) { take(pasteboard) }
    override func pasteAsPlainText(_ sender: Any?) { take(pasteboard) }
    override func pasteAsRichText(_ sender: Any?) { take(pasteboard) }

    /// A Service's answer, and what is dropped from elsewhere in the field.
    override func readSelection(from board: NSPasteboard, type: NSPasteboard.PasteboardType) -> Bool { take(board) }

    /// Puts what is on `board` over the selection: chips copied here as the
    /// attachments they are, files and pictures attached, a long run of
    /// words as one attachment, and anything else as words.
    @discardableResult
    private func take(_ board: NSPasteboard) -> Bool {
        guard let surface else { return false }
        if let copied = Self.copied, copied.board == board.name, copied.change == board.changeCount {
            replace(selectedRange(), with: own(copied, for: surface))
            return true
        }
        switch Pasted.on(board) {
        case .files(let files):
            attach(files)
        case .image(let png):
            place([surface.take(png, name: freshName(), mime: "image/png", image: true)].compactMap { $0 })
        case .words(let pasted):
            let words = pasted.replacingOccurrences(of: "\r\n", with: "\n").replacingOccurrences(of: "\r", with: "\n")
                .filter { $0 != "\u{FFFC}" }
            if surface.pastesAsAttachment(words) {
                place([.text(name: String(localized: "Pasted text"), text: words)])
            } else {
                insertText(words, replacementRange: selectedRange())
            }
        case nil:
            return false
        }
        return true
    }

    /// What was copied, its chips made this field's. A file copied from
    /// another agent's message is on that agent's host, so it is attached
    /// again here; one whose bytes are gone is left as its name.
    private func own(_ copied: Copied, for surface: any DraftSurface) -> NSAttributedString {
        let out = NSMutableAttributedString()
        copied.text.enumerateAttribute(.attachment, in: NSRange(location: 0, length: copied.text.length)) { value, range, _ in
            let run = copied.text.attributedSubstring(from: range)
            guard let drafted = (value as? AttachmentChip)?.drafted else {
                out.append(NSAttributedString(string: run.string, attributes: Self.plain))
                return
            }
            guard let blob = drafted.blob, copied.from !== surface else {
                out.append(chip(drafted))
                return
            }
            let image = if case .image = drafted { true } else { false }
            if let data = copied.from?.bytes(of: blob),
                let taken = surface.take(data, name: blob.name, mime: blob.mime, image: image)
            {
                out.append(chip(taken))
            } else {
                out.append(NSAttributedString(string: run.wordsWithChips, attributes: Self.plain))
            }
        }
        return out
    }

    /// "Pasted image.png", numbered past those the message already has, so
    /// each can be told from the others.
    private func freshName() -> String {
        let taken = Set((written.attachments ?? []).compactMap(\.blob?.name))
        let name = String(localized: "Pasted image")
        return ([name + ".png"] + (2...max(2, taken.count + 2)).map { "\(name) \($0).png" })
            .first { !taken.contains($0) } ?? name + ".png"
    }

    override func writeSelection(to board: NSPasteboard, types: [NSPasteboard.PasteboardType]) -> Bool {
        let text = words.attributedSubstring(from: selectedRange())
        guard text.length > 0 else { return false }
        board.clearContents()
        guard board.setString(text.wordsWithChips, forType: .string) else { return false }
        Self.copied = Copied(board: board.name, change: board.changeCount, text: text, from: surface)
        return true
    }

    override func copy(_ sender: Any?) {
        if selectedRange().length > 0 { _ = writeSelection(to: pasteboard, types: writablePasteboardTypes) }
    }

    override func cut(_ sender: Any?) {
        guard selectedRange().length > 0 else { return }
        copy(sender)
        replace(selectedRange(), with: NSAttributedString())
    }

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

extension DraftTextView: NSTextViewDelegate {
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
