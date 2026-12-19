import func AmuxAppCore.draftRuns
import func AmuxAppCore.pastesAsAttachment
import AmuxCore
import AmuxDesign
import AmuxValues
import AmuxWords
import UIKit

/// A chip in the field as what is drawn over it reads it: where it stands
/// in the field as it shows now, and where its ✕ is.
struct DraftChipPlace: Equatable {
    /// The character it stands at among the field's.
    let at: Int
    let label: String
    let frame: CGRect
    let cross: CGRect
}

/// The field from outside it: puts a picked photo or file where its caret
/// is, and takes a chip out.
@MainActor
public final class DraftFieldHandle {
    fileprivate weak var view: DraftTextView?

    public init() {}

    /// Attaches a photo or file to `surface`'s message where the field's
    /// caret is, or after everything while the field is not on screen. One
    /// the surface refuses is left out; the surface says why.
    public func attach(_ data: Data, name: String, mime: String, image: Bool, to surface: any DraftSurface) {
        guard let attachment = surface.take(data, name: name, mime: mime, image: image) else { return }
        if let view, view.shows(surface) {
            view.place([attachment])
        } else {
            var message = surface.message
            if case .text(let words) = message.parts.last, let last = words.last, !last.isWhitespace {
                message.parts[message.parts.count - 1] = .text(words + " ")
            }
            message.parts.append(.attachment(attachment))
            surface.message = message
        }
    }

    /// Takes out the chip standing at character `at`, as its ✕ does.
    func remove(at index: Int) {
        view?.remove(at: index)
    }

    func bind(_ view: DraftTextView) {
        self.view = view
    }
}

/// Transparent overlay over a composer text view that exposes each attachment
/// chip (`chat.attachment`) and its expanded 44×44 remove button
/// (`chat.attachment.remove`) to VoiceOver and touch targets while letting all
/// other touches pass through to the text view below.
@MainActor
final class DraftChipOverlayView: UIView {
    var onRemove: ((Int) -> Void)?
    private var chips: [DraftChipPlace] = []
    private var removeButtons: [AmuxButton] = []
    private let design: Design

    init(design: Design = .app) {
        self.design = design
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        backgroundColor = .clear
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("init(coder:) is not supported") }

    func update(chips: [DraftChipPlace]) {
        guard chips != self.chips else { return }
        self.chips = chips
        for subview in subviews { subview.removeFromSuperview() }
        removeButtons.removeAll(keepingCapacity: true)
        for chip in chips {
            let marker = UIView(frame: chip.frame)
            marker.backgroundColor = .clear
            marker.isUserInteractionEnabled = false
            marker.isAccessibilityElement = true
            marker.accessibilityIdentifier = "chat.attachment"
            marker.accessibilityLabel = chip.label
            marker.setAmuxReport("chat.attachment", label: chip.label)
            addSubview(marker)

            let removeBtn = AmuxButton(
                identifier: "chat.attachment.remove",
                label: String(localized: "Remove \(chip.label)"),
                style: .control,
                design: design
            )
            removeBtn.translatesAutoresizingMaskIntoConstraints = true
            removeBtn.frame = chip.cross
            removeBtn.setAmuxReport("chat.attachment.remove", label: String(localized: "Remove"))
            let index = chip.at
            removeBtn.onTap = { [weak self] in self?.onRemove?(index) }
            addSubview(removeBtn)
            removeButtons.append(removeBtn)
        }
    }

    override func hitTest(_ point: CGPoint, with event: UIEvent?) -> UIView? {
        for button in removeButtons {
            let converted = button.convert(point, from: self)
            if button.point(inside: converted, with: event) {
                return button
            }
        }
        return nil
    }
}

/// The composer's field: words with their attachments standing among them
/// as chips, where each was put, its markdown shown as it will read. It
/// grows with what it holds up to `lines`, then scrolls, keeping the caret
/// in view.
@MainActor
final class DraftTextView: UITextView, UITextViewDelegate {
    var chipsMoved: ([DraftChipPlace]) -> Void = { _ in }
    var focusChanged: (Bool) -> Void = { _ in }
    var heightChanged: (() -> Void)?
    var lines: ClosedRange<Int> = 1...8 {
        didSet { if lines != oldValue { setNeedsLayout(); invalidateIntrinsicContentSize() } }
    }
    var placeholder = "" {
        didSet {
            guard placeholder != oldValue else { return }
            placeholderLabel.text = placeholder
            accessibilityLabel = placeholder
        }
    }
    /// Whether the composer wants the keys here: taken once the field is in
    /// a window, and given up when it no longer does.
    var wantsFocus = false {
        didSet { DispatchQueue.main.async { [weak self] in self?.takeFocus() } }
    }

    private(set) weak var surface: (any DraftSurface)?
    /// The message as the field last wrote it or read it: one that differs
    /// was changed from outside (sent, quoted into, dictated, refused).
    private var known = Draft(parts: [])
    /// What the field was last copied or cut to, so a chip pasted back is
    /// the attachment and not its name.
    private static var copied: Copied?
    private let undos = UndoManager()
    private let words = NSTextStorage()
    private let manager = NSLayoutManager()
    private let container = NSTextContainer(size: CGSize(width: 100, height: CGFloat.greatestFiniteMagnitude))
    private let placeholderLabel = UILabel()
    private var styled: (design: String, category: UIContentSizeCategory)?
    private var plain: [NSAttributedString.Key: Any] = [:]
    private var design = Design.app
    private var contentSizeCategory: UIContentSizeCategory = .large
    private var chipStyle: ChipStyle?
    /// The caret is brought into view at the next layout: the words or the
    /// field's height changed. Not at every layout, which a scroll also is.
    private var reveal = false
    private var shownChips: [DraftChipPlace] = []

    private struct Copied {
        let board: UIPasteboard.Name
        let change: Int
        let text: NSAttributedString
        weak var from: (any DraftSurface)?
    }

    init(design: Design = .app) {
        self.design = design
        container.lineFragmentPadding = 0
        container.widthTracksTextView = true
        manager.addTextContainer(container)
        words.addLayoutManager(manager)
        super.init(frame: .zero, textContainer: container)
        backgroundColor = .clear
        textContainerInset = UIEdgeInsets(top: Self.inset, left: 0, bottom: Self.inset, right: 0)
        isScrollEnabled = true
        alwaysBounceVertical = false
        showsVerticalScrollIndicator = true
        // Code and commands are typed here: curly quotes and long dashes
        // would break them.
        smartQuotesType = .no
        smartDashesType = .no
        smartInsertDeleteType = .no
        autocapitalizationType = .sentences
        dataDetectorTypes = []
        adjustsFontForContentSizeCategory = false
        delegate = self
        placeholderLabel.numberOfLines = 1
        placeholderLabel.isAccessibilityElement = false
        addSubview(placeholderLabel)
        let tap = UITapGestureRecognizer(target: self, action: #selector(tappedCross(_:)))
        crossTap.view = self
        tap.delegate = crossTap
        addGestureRecognizer(tap)
        style(design: design, category: traitCollection.preferredContentSizeCategory)
        registerForTraitChanges([
            UITraitUserInterfaceStyle.self,
            UITraitPreferredContentSizeCategory.self,
        ]) { (self: Self, _) in
            self.style(design: self.design, category: self.traitCollection.preferredContentSizeCategory)
            self.manager.invalidateDisplay(forCharacterRange: NSRange(location: 0, length: self.words.length))
        }
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not drawn from a nib") }

    /// How far the words stand from the field's top and bottom.
    static let inset: CGFloat = 3

    override var undoManager: UndoManager? { undos }

    // MARK: - The message

    func shows(_ surface: any DraftSurface) -> Bool { self.surface === surface }

    /// The words as VoiceOver reads them: each chip by its name rather than
    /// the placeholder character it stands on.
    override var accessibilityValue: String? {
        get { words.length == 0 ? super.accessibilityValue : words.wordsWithChips }
        set { super.accessibilityValue = newValue }
    }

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
            case .text(let said): text.append(NSAttributedString(string: said, attributes: plain))
            case .attachment(let attachment): text.append(chip(attachment))
            }
        }
        undos.removeAllActions()
        words.setAttributedString(text)
        restyle()
        selectedRange = NSRange(location: words.length, length: 0)
        resized()
    }

    /// The field's text as the message it is.
    private var written: Draft {
        var parts: [DraftPart] = []
        words.enumerateAttribute(.attachment, in: NSRange(location: 0, length: words.length)) { value, range, _ in
            if let drafted = (value as? IOSAttachmentChip)?.drafted {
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

    func textViewDidChange(_ textView: UITextView) { changed() }

    private func changed() {
        // Words still being composed by the keyboard keep its marks.
        if markedTextRange == nil { restyle() }
        known = written
        surface?.message = known
        resized()
    }

    private func resized() {
        placeholderLabel.isHidden = words.length > 0
        reveal = true
        invalidateIntrinsicContentSize()
        heightChanged?()
        setNeedsLayout()
    }

    private func chip(_ attachment: DraftAttachment) -> NSAttributedString {
        guard let chipStyle else { return NSAttributedString() }
        return IOSAttachmentChip(attachment.view, drafted: attachment, style: chipStyle) { [weak self] in
            self?.surface?.bytes(of: $0)
        }.text(plain)
    }

    // MARK: - Its look

    /// Sets the words in `design`'s faces at the reader's text size.
    func style(design: Design, category: UIContentSizeCategory? = nil) {
        let resolvedCategory = category ?? traitCollection.preferredContentSizeCategory
        guard styled.map({ $0.design != design.name || $0.category != resolvedCategory }) ?? true else { return }
        styled = (design.name, resolvedCategory)
        self.design = design
        self.contentSizeCategory = resolvedCategory
        let traits = UITraitCollection(preferredContentSizeCategory: resolvedCategory)
        let font = design.uiFont(.body, traits: traits)
        let paragraph = NSMutableParagraphStyle()
        paragraph.lineSpacing = 3
        plain = [.font: font, .foregroundColor: design.ink.uiColor, .paragraphStyle: paragraph]
        chipStyle = ChipStyle(
            words: font, ink: design.ink.uiColor, muted: design.inkMuted.uiColor, faint: design.inkFaint.uiColor,
            fill: design.raised.uiColor, border: design.hairline.uiColor, waiting: design.sunken.uiColor)
        tintColor = design.accent.uiColor
        placeholderLabel.font = font
        placeholderLabel.textColor = design.inkFaint.uiColor
        // The chips are drawn in the words' size: they are made again.
        if words.length > 0, let surface {
            known = Draft(parts: [])
            show(surface)
        }
        typingAttributes = plain
        invalidateIntrinsicContentSize()
        heightChanged?()
        setNeedsLayout()
    }

    /// The words' markdown shown as it will read: only styles, over the
    /// characters as typed (`draftRuns`, the reading every client shares).
    private func restyle() {
        var at = 0
        words.beginEditing()
        for run in draftRuns(text: words.string) {
            let start = max(Int(run.start), at)
            let end = min(Int(run.end), words.length)
            guard start < end else { continue }
            if at < start { style(NSRange(location: at, length: start - at), plain) }
            style(NSRange(location: start, length: end - start), plain.merging(style(run.ink)) { $1 })
            at = end
        }
        if at < words.length { style(NSRange(location: at, length: words.length - at), plain) }
        words.endEditing()
        typingAttributes = plain
    }

    /// Gives `range` the style `wanted` wherever it has another; the chips
    /// keep their attachment.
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

    private func style(_ ink: DraftInk) -> [NSAttributedString.Key: Any] {
        var out: [NSAttributedString.Key: Any] = [:]
        if ink.mark || ink.rail {
            out[.foregroundColor] = design.inkFaint.uiColor
        } else if ink.code || ink.quote {
            out[.foregroundColor] = design.inkMuted.uiColor
        }
        let weight: UIFont.Weight = ink.bold ? .semibold : .regular
        let traits = UITraitCollection(preferredContentSizeCategory: contentSizeCategory)
        if ink.code {
            // A step under the words, as the chat draws inline code.
            out[.font] = design.uiCode(
                beside: .body, traits: traits, weight: weight, italic: ink.italic)
        } else if ink.bold || ink.italic {
            out[.font] = design.uiFont(.body, traits: traits, weight: weight, italic: ink.italic)
        }
        return out
    }

    // MARK: - Its size

    private var lineHeight: CGFloat {
        let font = plain[.font] as? UIFont ?? .preferredFont(forTextStyle: .body)
        return font.lineHeight + 3
    }

    override var intrinsicContentSize: CGSize {
        let width = bounds.width > 1 ? bounds.width : 300
        return CGSize(width: UIView.noIntrinsicMetric, height: height(forWidth: width, lines: lines))
    }

    /// How tall the field stands at `width`: its words, from the fewest of
    /// `lines` to the most.
    func height(forWidth width: CGFloat, lines: ClosedRange<Int>) -> CGFloat {
        let inner = max(1, width - textContainerInset.left - textContainerInset.right)
        if abs(container.size.width - inner) > 0.25 {
            container.size = CGSize(width: inner, height: .greatestFiniteMagnitude)
        }
        manager.ensureLayout(for: container)
        let used = words.length == 0 ? lineHeight : max(
            manager.usedRect(for: container).maxY,
            manager.extraLineFragmentTextContainer === container ? manager.extraLineFragmentRect.maxY : 0)
        let line = lineHeight
        let clamped = min(max(used, line * CGFloat(lines.lowerBound)), line * CGFloat(lines.upperBound))
        return ceil(clamped + textContainerInset.top + textContainerInset.bottom)
    }

    private var lastHeight: CGFloat = 0

    /// The caret stands as tall as a line of the words, not their line and
    /// the spacing under it, which the text system counts in on a line
    /// nothing is written on yet.
    override func caretRect(for position: UITextPosition) -> CGRect {
        var caret = super.caretRect(for: position)
        let font = (typingAttributes[.font] as? UIFont) ?? font
        if let font { caret.size.height = min(caret.height, ceil(font.lineHeight)) }
        return caret
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        placeholderLabel.frame = CGRect(
            x: textContainerInset.left, y: textContainerInset.top,
            width: max(0, bounds.width - textContainerInset.left - textContainerInset.right), height: lineHeight)
        if abs(bounds.height - lastHeight) > 0.5 {
            lastHeight = bounds.height
            reveal = true
        }
        if reveal {
            reveal = false
            revealCaret()
        }
        tellChips()
    }

    /// Scrolls to the caret; to the top when everything shows.
    func revealCaret() {
        guard bounds.height > 0 else { return }
        manager.ensureLayout(for: container)
        let content = manager.usedRect(for: container).maxY + textContainerInset.top + textContainerInset.bottom
        if content <= bounds.height + 0.5 {
            if contentOffset != .zero { contentOffset = .zero }
            return
        }
        guard let range = selectedTextRange else { return }
        let caret = caretRect(for: range.end)
        guard !caret.isNull, !caret.isInfinite else { return }
        let low = caret.maxY + textContainerInset.bottom - bounds.height
        let high = caret.minY - textContainerInset.top
        var y = contentOffset.y
        if y < low { y = low }
        if y > high { y = high }
        y = min(max(0, y), max(0, contentSize.height - bounds.height))
        if abs(y - contentOffset.y) > 0.5 { contentOffset.y = y }
    }

    /// Whether the caret stands inside what the field shows.
    var caretShows: Bool {
        guard let range = selectedTextRange else { return false }
        let caret = caretRect(for: range.end)
        return caret.minY >= bounds.minY - 0.5 && caret.maxY <= bounds.maxY + 0.5
    }

    private func tellChips() {
        var places: [DraftChipPlace] = []
        let shown = bounds
        words.enumerateAttribute(.attachment, in: NSRange(location: 0, length: words.length)) { value, range, _ in
            guard let chip = value as? IOSAttachmentChip else { return }
            let glyph = manager.glyphIndexForCharacter(at: range.location)
            let box = manager.attachmentBox(forGlyph: glyph, below: chip.below)
                .offsetBy(dx: textContainerInset.left, dy: textContainerInset.top)
            guard box.intersects(shown) else { return }
            let seen = box.offsetBy(dx: -contentOffset.x, dy: -contentOffset.y)
            places.append(DraftChipPlace(
                at: range.location, label: ChatWords.chip(chip.view), frame: seen, cross: chip.cross(in: seen)))
        }
        guard places != shownChips else { return }
        shownChips = places
        accessibilityCustomActions = places.map { place in
            UIAccessibilityCustomAction(name: String(localized: "Remove \(place.label)")) { [weak self] _ in
                self?.remove(at: place.at)
                return true
            }
        }
        let told = chipsMoved
        DispatchQueue.main.async { told(places) }
    }

    func scrollViewDidScroll(_ scrollView: UIScrollView) { tellChips() }

    // MARK: - Focus

    override func didMoveToWindow() {
        super.didMoveToWindow()
        takeFocus()
    }

    private func takeFocus() {
        guard window != nil else { return }
        if wantsFocus, !isFirstResponder {
            _ = becomeFirstResponder()
        } else if !wantsFocus, isFirstResponder {
            _ = resignFirstResponder()
        }
    }

    func textViewDidBeginEditing(_ textView: UITextView) { focusChanged(true) }
    func textViewDidEndEditing(_ textView: UITextView) { focusChanged(false) }

    // MARK: - Chips

    /// Changes the text as typing would, told to the surface, as one undo
    /// step of its own: the typing either side of it undoes apart from it.
    func replace(_ range: NSRange, with text: NSAttributedString) {
        let removed = words.attributedSubstring(from: range)
        let selection = selectedRange
        undos.registerUndo(withTarget: self) { view in
            view.replace(NSRange(location: range.location, length: text.length), with: removed)
            view.selectedRange = selection
        }
        inputDelegate?.textWillChange(self)
        words.replaceCharacters(in: range, with: text)
        inputDelegate?.textDidChange(self)
        selectedRange = NSRange(location: range.location + text.length, length: 0)
        changed()
    }

    /// Puts attachments over the selection, parted by spaces from each other
    /// and from the words beside them, the caret after them.
    func place(_ attachments: [DraftAttachment]) {
        guard !attachments.isEmpty else { return }
        let range = selectedRange
        let space = NSAttributedString(string: " ", attributes: plain)
        let text = NSMutableAttributedString()
        if range.location > 0, !isSpace(at: range.location - 1) { text.append(space) }
        for (index, attachment) in attachments.enumerated() {
            if index > 0 { text.append(space) }
            text.append(chip(attachment))
        }
        let after = NSMaxRange(range)
        let spaced = after < words.length && isSpace(at: after)
        if !spaced { text.append(space) }
        replace(range, with: text)
        if spaced { selectedRange = NSRange(location: selectedRange.location + 1, length: 0) }
    }

    /// Takes out the chip at character `index`.
    func remove(at index: Int) {
        guard index < words.length, words.attribute(.attachment, at: index, effectiveRange: nil) is IOSAttachmentChip
        else { return }
        replace(NSRange(location: index, length: 1), with: NSAttributedString())
    }

    private func isSpace(at index: Int) -> Bool {
        guard let scalar = Unicode.Scalar((words.string as NSString).character(at: index)) else { return false }
        return scalar.properties.isWhitespace
    }

    /// A tap on a chip's ✕ takes the chip out; any other tap is the text
    /// view's.
    private final class CrossTap: NSObject, UIGestureRecognizerDelegate {
        weak var view: DraftTextView?

        func gestureRecognizerShouldBegin(_ recognizer: UIGestureRecognizer) -> Bool {
            MainActor.assumeIsolated {
                guard let view else { return false }
                return view.crossHit(recognizer.location(in: view)) != nil
            }
        }
    }

    private let crossTap = CrossTap()

    fileprivate func crossHit(_ point: CGPoint) -> Int? {
        let inContainer = CGPoint(x: point.x - textContainerInset.left, y: point.y - textContainerInset.top)
        guard let hit = manager.chip(at: inContainer, in: container), hit.cross else { return nil }
        return hit.at
    }

    @objc private func tappedCross(_ recognizer: UITapGestureRecognizer) {
        guard let at = crossHit(recognizer.location(in: self)) else { return }
        remove(at: at)
    }

    // MARK: - Pasting and copying

    /// What Paste reads; a test hands in its own.
    var pasteboard = UIPasteboard.general

    override func canPerformAction(_ action: Selector, withSender sender: Any?) -> Bool {
        if action == #selector(paste(_:)) { return pasteboard.hasStrings || pasteboard.hasImages }
        return super.canPerformAction(action, withSender: sender)
    }

    /// Puts what was copied over the selection: chips copied here as the
    /// attachments they are, a picture attached, a long run of words as one
    /// attachment, and anything else as words.
    override func paste(_ sender: Any?) {
        guard let surface else { return }
        if let copied = Self.copied, copied.board == pasteboard.name, copied.change == pasteboard.changeCount {
            replace(selectedRange, with: own(copied, for: surface))
            return
        }
        if let pasted = pasteboard.string {
            let said = pasted.replacingOccurrences(of: "\r\n", with: "\n").replacingOccurrences(of: "\r", with: "\n")
                .filter { $0 != "\u{FFFC}" }
            if surface.pastesAsAttachment(said) {
                place([.text(name: String(localized: "Pasted text"), text: said)])
            } else {
                insertText(said)
            }
        } else if let picture = pasteboard.image, let png = picture.pngData() {
            place([surface.take(png, name: freshName(), mime: "image/png", image: true)].compactMap { $0 })
        }
    }

    /// What was copied, its chips made this field's. A file copied from
    /// another agent's draft is attached again here; one whose bytes are
    /// gone is left as its name.
    private func own(_ copied: Copied, for surface: any DraftSurface) -> NSAttributedString {
        let out = NSMutableAttributedString()
        copied.text.enumerateAttribute(.attachment, in: NSRange(location: 0, length: copied.text.length)) { value, range, _ in
            let run = copied.text.attributedSubstring(from: range)
            guard let drafted = (value as? IOSAttachmentChip)?.drafted else {
                out.append(NSAttributedString(string: run.string, attributes: plain))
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
                out.append(NSAttributedString(string: run.wordsWithChips, attributes: plain))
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

    override func copy(_ sender: Any?) {
        let text = words.attributedSubstring(from: selectedRange)
        guard text.length > 0 else { return }
        pasteboard.string = text.wordsWithChips
        Self.copied = Copied(board: pasteboard.name, change: pasteboard.changeCount, text: text, from: surface)
    }

    override func cut(_ sender: Any?) {
        guard selectedRange.length > 0 else { return }
        copy(sender)
        replace(selectedRange, with: NSAttributedString())
    }
}
