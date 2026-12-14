import AmuxCore
import AmuxDesign
import AmuxFeed
import AmuxTerminal
import AmuxWords
import SwiftUI
import UIKit

/// Reuse pool & cell-registration kind for native UIKit transcript cells.
enum IOSFeedCellKind: Hashable, CaseIterable {
    case prose
    case foldLine
    case grid
    case prompt
    case rule
    case notice
    case activity

    @MainActor
    static func of(_ item: ListItem, model: ChatModel) -> IOSFeedCellKind {
        switch item {
        case .notice:
            return .notice
        case .activity:
            return .activity
        case .landing:
            return .prompt
        case .row(let id):
            guard let row = model.cell(for: id).row else { return .notice }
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

// MARK: - Cached Dynamic-Type & Design Typography

/// Pre-resolved UIKit fonts, colors, and `NativeProseTheme` for a `(Design, DynamicTypeSize)` pair.
@MainActor
final class IOSFeedTheme {
    private struct Key: Hashable {
        let designName: String
        let bodySize: CGFloat
        let dynamicTypeSize: DynamicTypeSize
        let scale: CGFloat
    }

    private static var cache: [Key: IOSFeedTheme] = [:]

    /// `scale` makes the words larger or smaller than the reader's text size
    /// has them: a prose file follows the size of their code.
    static func of(design: Design, dynamicTypeSize: DynamicTypeSize, scale: CGFloat = 1) -> IOSFeedTheme {
        let key = Key(
            designName: design.name,
            bodySize: design.type.bodySize,
            dynamicTypeSize: dynamicTypeSize, scale: scale)
        if let existing = cache[key] { return existing }
        let theme = IOSFeedTheme(design: design, dynamicTypeSize: dynamicTypeSize, scale: scale)
        cache[key] = theme
        return theme
    }

    let design: Design
    let dynamicTypeSize: DynamicTypeSize
    let isAccessibilitySize: Bool
    let gutter: CGFloat
    let hairlineHeight: CGFloat
    let controlRadius: CGFloat

    let bodyFont: UIFont
    let bodyBoldFont: UIFont
    let bodyItalicFont: UIFont
    let bodyBoldItalicFont: UIFont
    let detailFont: UIFont
    let detailItalicFont: UIFont
    let captionFont: UIFont
    let sectionTitleFont: UIFont
    let monoFont: UIFont
    let monoSmallFont: UIFont
    let heading1Font: UIFont
    let heading2Font: UIFont
    let heading3Font: UIFont

    let inkColor: UIColor
    let inkMutedColor: UIColor
    let inkFaintColor: UIColor
    let accentColor: UIColor
    let addedColor: UIColor
    let removedColor: UIColor
    let hairlineColor: UIColor
    let sunkenColor: UIColor
    let raisedColor: UIColor

    let proseTheme: NativeProseTheme
    let mutedProseTheme: NativeProseTheme

    private init(design: Design, dynamicTypeSize: DynamicTypeSize, scale: CGFloat) {
        BundledFonts.register()
        func sized(_ font: UIFont) -> UIFont { scale == 1 ? font : font.withSize(font.pointSize * scale) }
        self.design = design
        self.dynamicTypeSize = dynamicTypeSize
        self.isAccessibilitySize = dynamicTypeSize.isAccessibilitySize
        self.gutter = design.metrics.gutter
        self.hairlineHeight = design.metrics.hairline
        self.controlRadius = design.metrics.controlRadius

        func scaled(_ role: Design.Role, italic: Bool = false) -> UIFont {
            sized(design.uiFont(role, at: dynamicTypeSize, italic: italic))
        }

        self.bodyFont = scaled(.body)
        self.bodyBoldFont = scaled(.bodyEmphasis)
        self.bodyItalicFont = scaled(.body, italic: true)
        self.bodyBoldItalicFont = scaled(.bodyEmphasis, italic: true)
        self.detailFont = scaled(.detail)
        self.detailItalicFont = scaled(.detail, italic: true)
        self.captionFont = scaled(.caption)
        self.sectionTitleFont = scaled(.sectionTitle)
        self.monoFont = scaled(.mono)
        self.monoSmallFont = scaled(.monoSmall)
        // Inline code a step under the words around it: its lowercase stands
        // taller than theirs at one size. Scaled with the words, not as a
        // block of code is.
        let body = design.spec(.body)
        let traits = UITraitCollection(preferredContentSizeCategory: Design.category(dynamicTypeSize))
        let inlineCodeFont = sized(UIFontMetrics(forTextStyle: Design.style(body.relativeTo)).scaledFont(
            for: Faces.font(family: design.faces.mono, size: design.spec(.mono).size, weight: .regular, italic: false),
            compatibleWith: traits))

        func scaledHeading(size: CGFloat, style: UIFont.TextStyle) -> UIFont {
            let base = Faces.font(family: design.faces.display, size: size, weight: .semibold, italic: false)
            return sized(UIFontMetrics(forTextStyle: style).scaledFont(for: base, compatibleWith: traits))
        }
        self.heading1Font = scaledHeading(size: 21, style: .title3)
        self.heading2Font = scaledHeading(size: 18, style: .headline)
        self.heading3Font = scaledHeading(size: 17, style: .headline)

        self.inkColor = design.ink.uiColor
        self.inkMutedColor = design.inkMuted.uiColor
        self.inkFaintColor = design.inkFaint.uiColor
        self.accentColor = design.accent.uiColor
        self.addedColor = design.added.uiColor
        self.removedColor = design.removed.uiColor
        self.hairlineColor = design.hairline.uiColor
        self.sunkenColor = design.sunken.uiColor
        self.raisedColor = design.raised.uiColor

        self.proseTheme = NativeProseTheme(
            bodyFont: bodyFont,
            boldFont: bodyBoldFont,
            italicFont: bodyItalicFont,
            boldItalicFont: bodyBoldItalicFont,
            monoFont: inlineCodeFont,
            heading1Font: heading1Font,
            heading2Font: heading2Font,
            heading3Font: heading3Font,
            markerFont: NativeProseTheme.tabularDigits(bodyFont),
            ink: inkColor,
            headingInk: inkColor,
            secondaryInk: inkMutedColor,
            tertiaryInk: inkFaintColor,
            codeInk: inkMutedColor,
            linkColor: accentColor,
            underlineLinks: false)

        self.mutedProseTheme = NativeProseTheme(
            bodyFont: bodyFont,
            boldFont: bodyBoldFont,
            italicFont: bodyItalicFont,
            boldItalicFont: bodyBoldItalicFont,
            monoFont: inlineCodeFont,
            heading1Font: heading1Font,
            heading2Font: heading2Font,
            heading3Font: heading3Font,
            markerFont: NativeProseTheme.tabularDigits(bodyFont),
            ink: inkMutedColor,
            headingInk: inkMutedColor,
            secondaryInk: inkMutedColor,
            tertiaryInk: inkFaintColor,
            codeInk: inkColor,
            linkColor: accentColor,
            underlineLinks: false)
    }

    /// Nil for what is drawn in the code's own ink.
    func tokenColor(_ kind: TokenKind) -> UIColor? {
        kind == .plain || kind == .variable ? nil : design.ink(kind).uiColor
    }

    func metaAttributed(_ meta: RowMeta) -> NSAttributedString {
        let out = NSMutableAttributedString()
        for run in meta.runs {
            let color: UIColor = switch run.ink {
            case .faint: inkFaintColor
            case .added: addedColor
            case .removed: removedColor
            case .accent: accentColor
            }
            out.append(NSAttributedString(string: run.text, attributes: [
                .font: captionFont,
                .foregroundColor: color,
            ]))
        }
        return out
    }
}

// MARK: - Reported Element Helper

@MainActor
private func makeReported(
    identifier: String,
    label: String? = nil,
    value: String? = nil,
    view: UIView?,
    in cell: UICollectionViewCell,
    prefix: String?,
    includeGeometry: Bool,
    rect: CGRect? = nil,
    into out: inout [IdentifiedElement]
) {
    if let prefix, !identifier.hasPrefix(prefix) { return }
    let frame: CGRect
    if includeGeometry, let view, view.window != nil {
        frame = view.convert(rect ?? view.bounds, to: nil)
    } else if includeGeometry, let view {
        frame = view.convert(rect ?? view.bounds, to: cell.contentView)
    } else {
        frame = .zero
    }
    out.append(IdentifiedElement(identifier: identifier, label: label, value: value, frame: frame, enabled: true))
}

// MARK: - Base Native UIKit Feed Cell

/// Base `UICollectionViewCell` for all native iOS transcript rows.
/// Uses manual frame layout inside `contentView` with zero SwiftUI hosting,
/// while overriding `preferredLayoutAttributesFitting` and supporting
/// `contentView.systemLayoutSizeFitting` for tests.
@MainActor
class IOSFeedCell: UICollectionViewCell {
    let bodyView = UIView()
    private let sizer = UIView()
    private var sizerHeightConstraint: NSLayoutConstraint!
    var cellKind: IOSFeedCellKind { .notice }
    var currentTheme: IOSFeedTheme = IOSFeedTheme.of(design: .app, dynamicTypeSize: .large)

    override init(frame: CGRect) {
        super.init(frame: frame)
        backgroundColor = .clear
        contentView.backgroundColor = .clear
        sizer.backgroundColor = .clear
        sizer.isUserInteractionEnabled = false
        sizer.translatesAutoresizingMaskIntoConstraints = false
        contentView.addSubview(sizer)
        sizerHeightConstraint = sizer.heightAnchor.constraint(equalToConstant: 0)
        sizerHeightConstraint.priority = .defaultHigh
        NSLayoutConstraint.activate([
            sizer.leadingAnchor.constraint(equalTo: contentView.leadingAnchor),
            sizer.trailingAnchor.constraint(equalTo: contentView.trailingAnchor),
            sizer.topAnchor.constraint(equalTo: contentView.topAnchor),
            sizer.bottomAnchor.constraint(equalTo: contentView.bottomAnchor),
            sizerHeightConstraint,
        ])
        bodyView.backgroundColor = .clear
        contentView.addSubview(bodyView)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not drawn from a nib") }

    override func preferredLayoutAttributesFitting(
        _ layoutAttributes: UICollectionViewLayoutAttributes
    ) -> UICollectionViewLayoutAttributes {
        layoutAttributes
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        let g = currentTheme.gutter
        let inner = CGRect(x: g, y: 0, width: max(0, contentView.bounds.width - 2 * g), height: contentView.bounds.height)
        bodyView.frame = inner
        layoutBody(width: inner.width)
        if contentView.bounds.width > 0 {
            let h = preferredHeight(forWidth: contentView.bounds.width)
            if abs(sizerHeightConstraint.constant - h) > 0.25 {
                sizerHeightConstraint.constant = h
            }
        }
    }

    func preferredHeight(forWidth width: CGFloat) -> CGFloat {
        let contentW = max(1, width - 2 * currentTheme.gutter)
        return ceil(preferredBodyHeight(forWidth: contentW))
    }

    func preferredBodyHeight(forWidth width: CGFloat) -> CGFloat { 0 }

    func layoutBody(width: CGFloat) {}

    /// The lines in this cell a press acts on.
    var headlines: [IOSRowHeadline] { [] }

    /// Collects `IdentifiedElement` entries for the driving door when
    /// `environment.reportsElements` is true (zero cost when false).
    func collectReportedElements(prefix: String?, includeGeometry: Bool, into out: inout [IdentifiedElement]) {}
}

// MARK: - TextKit 1 Non-Scrolling Selectable UITextView

/// What a selection in a message offers past the system's own actions:
/// Reply, which quotes the selection into the composer, where the composer
/// takes words; and Copy Message, the whole message as it was written.
@MainActor
struct IOSMessageActions {
    /// Quotes words into the draft, or nil while the composer takes none:
    /// asked as the menu opens, since the composer can stop or start taking
    /// words while the message's cell stands unchanged.
    let reply: () -> ((String) -> Void)?
    let copyMessage: () -> Void
}

extension IOSMessageActions {
    /// What a selection in a message of these parts offers in `model`'s
    /// chat. A weak hold: a menu kept past the chat does nothing.
    static func message(_ parts: [ProsePart], model: ChatModel) -> IOSMessageActions {
        let source = parts.compactMap { part -> String? in
            if case .text(let markdown) = part { return markdown.source }
            return nil
        }.joined(separator: "\n\n")
        return IOSMessageActions(
            reply: { [weak model] in
                guard let model, model.takesReplies else { return nil }
                return { [weak model] words in model?.reply(quoting: words) }
            },
            copyMessage: { UIPasteboard.general.string = source })
    }
}

/// A cell drawing one message, which says what a selection in it offers.
@MainActor
protocol IOSMessageActionsProviding: AnyObject {
    var messageActions: IOSMessageActions? { get }
}

/// A view a file link in the text below it opens through: the chat's list,
/// and a file's own page.
@MainActor
protocol IOSFileOpening: AnyObject {
    func open(file: FileLink)
    /// Opens a web link: in a browser page when it means the agent's
    /// machine and the agent can be previewed, else in the system's browser.
    func open(web url: URL)
    /// The device a link would open as a preview on, from its menu; nil
    /// where links do not preview.
    var previewDevice: String? { get }
    func openAsPreview(_ url: URL)
}

extension IOSFileOpening {
    func open(web url: URL) { UIApplication.shared.open(url) }
    var previewDevice: String? { nil }
    func openAsPreview(_ url: URL) {}
}

/// A link to a web page, as against a file's or a chip's.
private func webLink(_ item: UITextItem) -> URL? {
    guard case .link(let url) = item.content else { return nil }
    return webURL(url)
}

private func webURL(_ url: URL) -> URL? {
    guard FileLink(url: url) == nil, ["http", "https"].contains(url.scheme?.lowercased() ?? "") else { return nil }
    return url
}

/// Links in a chat's words, for a driver that presses one by what it says.
@MainActor public enum TranscriptLinks {
    /// Presses the link reading `text` in any message under `root`, as a
    /// finger does; false when none reads so.
    public static func tap(reading text: String, under root: UIView) -> Bool {
        for view in views(under: root) {
            if let url = view.link(reading: text) { return view.activate(url) }
        }
        return false
    }

    private static func views(under root: UIView) -> [IOSSelectableTextView] {
        var found: [IOSSelectableTextView] = []
        var queue = [root]
        while let view = queue.popLast() {
            if let text = view as? IOSSelectableTextView { found.append(text) }
            queue.append(contentsOf: view.subviews)
        }
        return found
    }
}

extension UIView {
    /// The nearest view above this one that opens files.
    var fileOpening: (any IOSFileOpening)? {
        var view = superview
        while let current = view {
            if let opening = current as? any IOSFileOpening { return opening }
            view = current.superview
        }
        return nil
    }
}

/// Lightweight TextKit 1 `UITextView` sized directly via `NSLayoutManager.usedRect`
/// with incremental `NSTextStorage` updates for streaming prose.
@MainActor
final class IOSSelectableTextView: UITextView, UITextViewDelegate {
    private let tkStorage: NSTextStorage
    private let tkLayout: NSLayoutManager
    private let tkContainer: NSTextContainer

    init() {
        tkStorage = NSTextStorage()
        tkLayout = NSLayoutManager()
        tkContainer = NSTextContainer(size: CGSize(width: 100, height: CGFloat.greatestFiniteMagnitude))
        tkContainer.lineFragmentPadding = 0
        tkContainer.widthTracksTextView = false
        tkContainer.heightTracksTextView = false
        tkLayout.addTextContainer(tkContainer)
        tkStorage.addLayoutManager(tkLayout)
        super.init(frame: .zero, textContainer: tkContainer)
        backgroundColor = .clear
        isEditable = false
        isSelectable = true
        isScrollEnabled = false
        showsVerticalScrollIndicator = false
        showsHorizontalScrollIndicator = false
        textContainerInset = .zero
        contentInset = .zero
        dataDetectorTypes = []
        adjustsFontForContentSizeCategory = false
        // The text says what each link looks like: a web page's in the
        // accent, a file's in its sentence's own ink.
        linkTextAttributes = [:]
        delegate = self
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not drawn from a nib") }

    var storage: NSTextStorage { tkStorage }

    /// Opens what a chip or a picture among the words names.
    var openChip: ((AttachmentView) -> Void)?

    /// A tap on a file opens it here, and a tap on a chip or a picture shows
    /// what it names; any other link is the system's.
    func textView(
        _ textView: UITextView, primaryActionFor textItem: UITextItem, defaultAction: UIAction
    ) -> UIAction? {
        if case .textAttachment(let attachment) = textItem.content {
            guard let view = Self.opened(attachment), let openChip else { return nil }
            return UIAction { _ in openChip(view) }
        }
        guard case .link(let url) = textItem.content, opens(url) else { return defaultAction }
        return UIAction { [weak self] _ in _ = self?.activate(url) }
    }

    /// Whether a tap on `url` is this app's to open: a file, or a web page
    /// in a chat that opens its links itself.
    private func opens(_ url: URL) -> Bool {
        FileLink(url: url) != nil || (fileOpening != nil && webURL(url) != nil)
    }

    /// Opens what a link among the words names, as a tap on it does.
    func activate(_ url: URL) -> Bool {
        guard let opening = fileOpening else { return false }
        if let file = FileLink(url: url) {
            opening.open(file: file)
        } else if let web = webURL(url) {
            opening.open(web: web)
        } else {
            return false
        }
        return true
    }

    /// The link whose words read `text`, as the text view holds it.
    func link(reading text: String) -> URL? {
        var found: URL?
        tkStorage.enumerateAttribute(.link, in: NSRange(location: 0, length: tkStorage.length)) { value, range, stop in
            guard let url = value as? URL else { return }
            let words = (tkStorage.string as NSString).substring(with: range)
            if words.trimmingCharacters(in: .whitespacesAndNewlines) == text {
                found = url
                stop.pointee = true
            }
        }
        return found
    }

    private static func opened(_ attachment: NSTextAttachment) -> AttachmentView? {
        if let chip = attachment as? IOSAttachmentChip { return chip.opens ? chip.view : nil }
        if let picture = attachment as? IOSPictureAttachment { return .image(picture.blob) }
        return nil
    }

    /// Where each chip and picture among the words is drawn, in this view.
    func attachmentFrames() -> [(view: AttachmentView, frame: CGRect)] {
        tkLayout.attachmentBoxes(in: tkContainer).map { ($0.view, $0.box.offsetBy(dx: textContainerInset.left, dy: textContainerInset.top)) }
    }

    /// Holding a file offers its path: the URL its text carries is this
    /// app's own and means nothing elsewhere. Holding a chip offers
    /// nothing: a tap opens it.
    func textView(
        _ textView: UITextView, menuConfigurationFor textItem: UITextItem, defaultMenu: UIMenu
    ) -> UITextItem.MenuConfiguration? {
        if case .textAttachment = textItem.content { return nil }
        if let url = webLink(textItem), let opening = fileOpening, let device = opening.previewDevice {
            let preview = UIAction(
                title: String(localized: "Open as Preview on \(device)"), image: AmuxIcon.globe.uiImage(size: 22)
            ) { [weak opening] _ in opening?.openAsPreview(url) }
            return .init(menu: UIMenu(children: [preview] + defaultMenu.children))
        }
        guard let file = Self.file(textItem) else { return .init(menu: defaultMenu) }
        return .init(menu: UIMenu(children: [
            UIAction(title: String(localized: "Open File"), image: AmuxIcon.fileText.uiImage(size: 22)) { [weak self] _ in
                self?.fileOpening?.open(file: file)
            },
            UIAction(title: String(localized: "Copy Path"), image: AmuxIcon.copy.uiImage(size: 22)) { _ in
                UIPasteboard.general.string = file.path
            },
        ]))
    }

    private static func file(_ item: UITextItem) -> FileLink? {
        guard case .link(let url) = item.content else { return nil }
        return FileLink(url: url)
    }

    func setAttributedText(_ text: NSAttributedString) {
        keepingSelection {
            tkStorage.beginEditing()
            tkStorage.setAttributedString(text)
            tkStorage.endEditing()
        }
    }

    /// Runs `edit` on the text and puts back a selection the reader holds,
    /// where it still fits: a message streaming in under a selection grows
    /// at its end, and the selection and its menu stay where they were.
    func keepingSelection(_ edit: () -> Void) {
        let held = selectedRange
        edit()
        guard held.length > 0, NSMaxRange(held) <= tkStorage.length, selectedRange != held else { return }
        selectedRange = held
    }

    /// The system's menu for a selection, with Reply and Copy Message first
    /// where the message's cell offers them.
    func textView(
        _ textView: UITextView, editMenuForTextIn range: NSRange, suggestedActions: [UIMenuElement]
    ) -> UIMenu? {
        var view: UIView? = superview
        while let current = view, !(current is IOSMessageActionsProviding) { view = current.superview }
        guard let actions = (view as? IOSMessageActionsProviding)?.messageActions else { return nil }
        let words = tkStorage.attributedSubstring(from: range).wordsWithChips
        var own: [UIMenuElement] = []
        if let reply = actions.reply() {
            own.append(UIAction(
                title: String(localized: "Reply"), image: AmuxIcon.reply.uiImage(size: 22)
            ) { _ in reply(words) })
        }
        own.append(UIAction(
            title: String(localized: "Copy Message"), image: AmuxIcon.copy.uiImage(size: 22)
        ) { _ in actions.copyMessage() })
        return UIMenu(children: [UIMenu(options: .displayInline, children: own)] + suggestedActions)
    }

    /// Copying puts the words as they were written: the marks that hold
    /// short code together and break lines are drawing, not text.
    override func copy(_ sender: Any?) {
        guard selectedRange.length > 0 else { return }
        UIPasteboard.general.string = tkStorage.attributedSubstring(from: selectedRange).wordsWithChips
    }

    func measureHeight(forWidth width: CGFloat) -> CGFloat {
        let w = max(1, width)
        // UITextView resets tkContainer.size to frame.size when its frame changes,
        // so ensure height is unconstrained before measuring grown or reused text.
        if abs(tkContainer.size.width - w) > 0.25 || tkContainer.size.height < 1_000_000 {
            tkContainer.size = CGSize(width: w, height: .greatestFiniteMagnitude)
        }
        tkLayout.ensureLayout(for: tkContainer)
        let used = tkLayout.usedRect(for: tkContainer)
        return ceil(used.height)
    }

    func measureSize(maxWidth: CGFloat) -> CGSize {
        let w = max(1, maxWidth)
        if abs(tkContainer.size.width - w) > 0.25 || tkContainer.size.height < 1_000_000 {
            tkContainer.size = CGSize(width: w, height: .greatestFiniteMagnitude)
        }
        tkLayout.ensureLayout(for: tkContainer)
        let used = tkLayout.usedRect(for: tkContainer)
        return CGSize(width: ceil(min(used.width, w)), height: ceil(used.height))
    }

    func measureUnwrappedSize() -> CGSize {
        tkContainer.size = CGSize(width: CGFloat.greatestFiniteMagnitude, height: CGFloat.greatestFiniteMagnitude)
        tkLayout.ensureLayout(for: tkContainer)
        let used = tkLayout.usedRect(for: tkContainer)
        return CGSize(width: ceil(used.width), height: ceil(used.height))
    }
}

@MainActor
private func makeUILabel(
    font: UIFont,
    color: UIColor,
    lines: Int = 1,
    lineBreak: NSLineBreakMode = .byTruncatingTail
) -> UILabel {
    let label = UILabel(frame: .zero)
    label.font = font
    label.textColor = color
    label.numberOfLines = lines
    label.lineBreakMode = lineBreak
    label.backgroundColor = .clear
    return label
}

@MainActor
private func glyphImage(_ icon: AmuxIcon, pointSize: CGFloat) -> UIImage {
    icon.uiImage(size: (pointSize * 1.3).rounded())
}

// MARK: - Native Prose Subviews (RichText, CodeBlock, Quote, Table, Rule, Attachments)

@MainActor
private final class IOSRichTextSegmentView: UIView {
    private let textView = IOSSelectableTextView()
    private var blocks: [ProseBlock] = []
    private var blockLengths: [Int] = []
    private var muted = false
    private var markerColumn: CGFloat?
    private var themeKey: ObjectIdentifier?
    private var lastMeasuredWidth: CGFloat = -1
    private var cachedHeight: CGFloat = 0

    override init(frame: CGRect) {
        super.init(frame: frame)
        backgroundColor = .clear
        addSubview(textView)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not drawn from a nib") }

    func reset() {
        blocks = []
        blockLengths = []
        themeKey = nil
        lastMeasuredWidth = -1
        cachedHeight = 0
    }

    func configure(
        blocks newBlocks: [ProseBlock], muted: Bool, markerColumn: CGFloat? = nil, theme: IOSFeedTheme
    ) {
        let newThemeKey = ObjectIdentifier(theme)
        let proseTheme = muted ? theme.mutedProseTheme : theme.proseTheme
        if themeKey != newThemeKey || muted != self.muted || markerColumn != self.markerColumn || blocks.isEmpty {
            self.themeKey = newThemeKey
            self.muted = muted
            self.markerColumn = markerColumn
            self.blocks = newBlocks
            let built = NativeText.richText(newBlocks, theme: proseTheme, markerColumn: markerColumn)
            textView.setAttributedText(built.text)
            blockLengths = built.blockLengths
            lastMeasuredWidth = -1
            return
        }
        guard newBlocks != blocks else { return }
        textView.keepingSelection {
            blockLengths = NativeText.updateRichText(
                storage: textView.storage,
                oldBlocks: blocks,
                oldLengths: blockLengths,
                newBlocks: newBlocks,
                theme: proseTheme,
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

    func preferredSize(maxWidth: CGFloat) -> CGSize {
        textView.measureSize(maxWidth: maxWidth)
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        let h = preferredHeight(forWidth: bounds.width)
        let target = CGRect(x: 0, y: 0, width: bounds.width, height: h)
        if textView.frame != target { textView.frame = target }
    }
}

/// A fenced code block on the well, scrolling sideways. One that names its
/// language has a line saying so, with Copy on it; one that names none has
/// only Copy, over the end of its first line, which fades out under it.
@MainActor
private final class IOSCodeBlockView: UIView {
    private static let copySize: CGFloat = 28
    private static let copyInset: CGFloat = 6
    private static let fadeWidth: CGFloat = 20

    private let langLabel = UILabel()
    private let scrollView = UIScrollView()
    private let textView = IOSSelectableTextView()
    private let copyButton = IOSReachingButton(type: .system)
    private let fade = CAGradientLayer()
    private var copied = false
    private var copyResetTask: Task<Void, Never>?
    private var highlightState = CodeBlockHighlightState()
    private var codeText: String = ""
    private var theme: IOSFeedTheme = IOSFeedTheme.of(design: .app, dynamicTypeSize: .large)
    private var lastThemeID: ObjectIdentifier?
    private var highlightTask: Task<Void, Never>?
    private var contentSize: CGSize = .zero

    override init(frame: CGRect) {
        super.init(frame: frame)
        layer.cornerCurve = .continuous
        layer.borderWidth = 1
        langLabel.numberOfLines = 1
        langLabel.lineBreakMode = .byTruncatingTail
        addSubview(langLabel)
        scrollView.showsHorizontalScrollIndicator = false
        scrollView.showsVerticalScrollIndicator = false
        scrollView.backgroundColor = .clear
        scrollView.addSubview(textView)
        addSubview(scrollView)
        fade.startPoint = CGPoint(x: 0, y: 0.5)
        fade.endPoint = CGPoint(x: 1, y: 0.5)
        layer.addSublayer(fade)
        copyButton.addTarget(self, action: #selector(copyTapped), for: .touchUpInside)
        addSubview(copyButton)
        registerForTraitChanges([UITraitUserInterfaceStyle.self]) { (self: Self, _) in self.setNeedsLayout() }
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not drawn from a nib") }

    deinit {
        highlightTask?.cancel()
        copyResetTask?.cancel()
    }

    func prepareForReuse() {
        highlightTask?.cancel()
        highlightTask = nil
        copyResetTask?.cancel()
        copyResetTask = nil
        copied = false
        highlightState.reset()
        lastThemeID = nil
        codeText = ""
    }

    func configure(
        language: String?, text: String, streaming: Bool,
        highlighting: CodeHighlighting, theme: IOSFeedTheme
    ) {
        self.theme = theme
        backgroundColor = theme.sunkenColor
        layer.cornerRadius = theme.controlRadius
        layer.borderColor = theme.hairlineColor.cgColor

        let themeID = ObjectIdentifier(theme)
        let themeChanged = themeID != lastThemeID
        let plan = highlightState.prepare(
            language: language, text: text, highlighting: highlighting)
        if plan.unchanged && !themeChanged {
            return
        }

        self.lastThemeID = themeID
        self.codeText = text

        langLabel.font = theme.sectionTitleFont
        langLabel.textColor = theme.inkFaintColor
        if let language, !language.isEmpty {
            langLabel.text = language
            langLabel.isHidden = false
        } else {
            langLabel.text = nil
            langLabel.isHidden = true
        }
        showCopy()

        applyCode(highlighted: plan.resolvedAnswer)

        if !plan.unchanged {
            highlightTask?.cancel()
            highlightTask = nil
            if plan.shouldFollow {
                let req = plan.request
                highlightTask = Task { @MainActor [weak self] in
                    await highlighting.follow(req) { [weak self] answer in
                        guard let self, self.highlightState.recordAnswer(answer, for: req) else { return }
                        self.applyCode(highlighted: answer)
                    }
                }
            }
        }
    }

    private func applyCode(highlighted: HighlightedCode?) {
        let attr = NativeText.highlightedCode(
            codeText,
            highlighted: highlighted,
            font: theme.monoFont,
            baseInk: theme.inkColor,
            lineSpacing: 3,
            colour: { [theme] in theme.tokenColor($0) })
        textView.setAttributedText(attr)
        contentSize = textView.measureUnwrappedSize()
        setNeedsLayout()
    }

    private func showCopy() {
        copyButton.setImage(
            glyphImage(copied ? .check : .copy, pointSize: theme.captionFont.pointSize), for: .normal)
        copyButton.tintColor = copied ? theme.addedColor : theme.inkMutedColor
        copyButton.accessibilityLabel = copied ? String(localized: "Copied") : String(localized: "Copy Code")
    }

    @objc private func copyTapped() {
        UIPasteboard.general.string = codeText
        copied = true
        showCopy()
        copyResetTask?.cancel()
        copyResetTask = Task { @MainActor [weak self] in
            try? await Task.sleep(for: .seconds(1.5))
            guard !Task.isCancelled, let self else { return }
            copied = false
            showCopy()
        }
    }

    private var headerHeight: CGFloat {
        guard !langLabel.isHidden else { return 0 }
        return ceil(theme.sectionTitleFont.lineHeight) + 8
    }

    func preferredHeight(forWidth width: CGFloat) -> CGFloat {
        headerHeight + 20 + max(16, contentSize.height)
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        layer.borderColor = theme.hairlineColor.resolvedColor(with: traitCollection).cgColor
        let w = bounds.width
        let hh = headerHeight
        let named = !langLabel.isHidden
        let size = Self.copySize
        let copyRoom = size + Self.copyInset
        let langHeight = ceil(theme.sectionTitleFont.lineHeight)
        if named {
            langLabel.frame = CGRect(x: 12, y: 8, width: max(0, w - 20 - copyRoom), height: langHeight)
        }
        // On the language line's middle, or on the first code line's.
        let middle = named ? 8 + langHeight / 2 : 10 + theme.monoFont.lineHeight / 2
        copyButton.frame = CGRect(x: w - copyRoom, y: middle - size / 2, width: size, height: size)
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        let ground = theme.sunkenColor.resolvedColor(with: traitCollection)
        let faded = Self.fadeWidth + copyRoom - 2
        fade.isHidden = named
        fade.colors = [ground.withAlphaComponent(0).cgColor, ground.cgColor]
        fade.locations = [0, NSNumber(value: Self.fadeWidth / faded)]
        // Short of the well's edge, clear of its border.
        fade.frame = CGRect(
            x: w - copyRoom - Self.fadeWidth, y: 10, width: faded, height: ceil(theme.monoFont.lineHeight))
        CATransaction.commit()
        let codeH = max(16, contentSize.height)
        let scrollH = codeH + 20
        scrollView.frame = CGRect(x: 0, y: hh, width: w, height: scrollH)
        // With no line of its own for Copy, the code scrolls clear of it.
        let docW = max(w, contentSize.width + 24 + (named ? 0 : copyRoom))
        scrollView.contentSize = CGSize(width: docW, height: scrollH)
        textView.frame = CGRect(x: 12, y: 10, width: max(1, docW - 24), height: codeH)
    }
}

@MainActor
private final class IOSQuoteBlockView: UIView {
    private let bar = UIView()
    private let inner = IOSProseBlockListView()
    private var theme: NativeProseTheme?

    override init(frame: CGRect) {
        super.init(frame: frame)
        backgroundColor = .clear
        bar.layer.cornerCurve = .continuous
        addSubview(bar)
        addSubview(inner)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not drawn from a nib") }

    func prepareForReuse() {
        inner.prepareForReuse()
    }

    func configure(blocks: [ProseBlock], streaming: Bool, highlighting: CodeHighlighting, theme: IOSFeedTheme) {
        self.theme = theme.mutedProseTheme
        bar.backgroundColor = theme.inkFaintColor.withAlphaComponent(0.45)
        inner.configure(blocks: blocks, streaming: streaming, muted: true, highlighting: highlighting, theme: theme)
    }

    private var barWidth: CGFloat { theme?.quoteBar ?? 3 }
    private var inset: CGFloat { barWidth + (theme?.quoteInset ?? 13) }

    func preferredHeight(forWidth width: CGFloat) -> CGFloat {
        inner.preferredHeight(forWidth: max(1, width - inset))
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        let innerW = max(1, bounds.width - inset)
        let h = inner.preferredHeight(forWidth: innerW)
        bar.frame = CGRect(x: 0, y: 0, width: barWidth, height: h)
        bar.layer.cornerRadius = barWidth / 2
        inner.frame = CGRect(x: inset, y: 0, width: innerW, height: h)
    }
}

/// A table set open, as the words around it are: a semibold header over a
/// rule, rows parted by fainter ones, no box. Columns are as wide as what
/// they hold needs; a table wider than the room scrolls sideways.
@MainActor
private final class IOSTableBlockView: UIView {
    private struct Cell {
        let view: IOSSelectableTextView
        let text: NSAttributedString
        let least: CGFloat
        let most: CGFloat

        /// Sets the cell's words for a column `width` wide: held together
        /// where they fit, broken where the text engine would where not.
        @MainActor func fit(_ width: CGFloat) {
            let fitted = least > width + 0.5 ? NativeText.unjoined(text) : text
            if view.storage.string != fitted.string { view.setAttributedText(fitted) }
        }
    }

    private struct Layout {
        var widths: [CGFloat]
        var tableWidth: CGFloat
        var headerHeight: CGFloat
        var rowHeights: [CGFloat]
        var height: CGFloat
    }

    private let scrollView = UIScrollView()
    private var header: [Cell] = []
    private var rows: [[Cell]] = []
    private let headerRule = UIView()
    private var rowRules: [UIView] = []
    private var lastData: ([TableAlign], [[InlineRun]], [[[InlineRun]]], ObjectIdentifier)?
    private var theme: IOSFeedTheme = IOSFeedTheme.of(design: .app, dynamicTypeSize: .large)
    private var cached: (width: CGFloat, layout: Layout)?

    override init(frame: CGRect) {
        super.init(frame: frame)
        backgroundColor = .clear
        scrollView.showsHorizontalScrollIndicator = false
        scrollView.showsVerticalScrollIndicator = false
        scrollView.backgroundColor = .clear
        scrollView.alwaysBounceHorizontal = false
        scrollView.addSubview(headerRule)
        addSubview(scrollView)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not drawn from a nib") }

    func configure(alignments: [TableAlign], header: [[InlineRun]], rows: [[[InlineRun]]], theme: IOSFeedTheme) {
        let themeID = ObjectIdentifier(theme)
        if let last = lastData, last.0 == alignments, last.1 == header, last.2 == rows, last.3 == themeID { return }
        lastData = (alignments, header, rows, themeID)
        self.theme = theme
        cached = nil
        for cell in self.header { cell.view.removeFromSuperview() }
        for row in self.rows { for cell in row { cell.view.removeFromSuperview() } }
        for rule in rowRules { rule.removeFromSuperview() }

        let prose = theme.proseTheme
        headerRule.backgroundColor = theme.inkFaintColor.withAlphaComponent(0.55)
        let columns = max(header.count, rows.map(\.count).max() ?? 0)
        func cell(_ runs: [InlineRun], column: Int, isHeader: Bool) -> Cell {
            let style = NSMutableParagraphStyle()
            style.lineSpacing = (prose.lineSpacing * 0.6).rounded()
            switch column < alignments.count ? alignments[column] : .none {
            case .center: style.alignment = .center
            case .right: style.alignment = .right
            case .left, .none: style.alignment = .left
            }
            let font = isHeader ? prose.tableHeaderFont : prose.tableFont
            let text = NativeText.inline(
                runs, font: font,
                boldFont: isHeader ? font : nil, italicFont: nil, boldItalicFont: nil,
                ink: theme.inkColor, theme: prose, paragraphStyle: style)
            let view = IOSSelectableTextView()
            view.setAttributedText(text)
            scrollView.addSubview(view)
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
            let rule = UIView()
            rule.backgroundColor = theme.hairlineColor
            scrollView.addSubview(rule)
            return rule
        }
        setNeedsLayout()
    }

    private func layout(forWidth width: CGFloat) -> Layout {
        if let cached, abs(cached.width - width) < 0.25 { return cached.layout }
        let columns = header.count
        var least = Array(repeating: CGFloat(0), count: columns)
        var most = Array(repeating: CGFloat(0), count: columns)
        for row in [header] + rows {
            for (column, cell) in row.enumerated() {
                least[column] = max(least[column], cell.least)
                most[column] = max(most[column], cell.most)
            }
        }
        let prose = theme.proseTheme
        let gap = prose.tableColumnGap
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
        let pad = prose.tableRowPadding
        let line = theme.hairlineHeight
        // Header, a pad, the rule, then each row padded above and below,
        // with a hairline between rows and nothing under the last.
        var total = headerHeight + pad + line
        for (index, rowHeight) in rowHeights.enumerated() {
            total += pad + rowHeight + (index < rowHeights.count - 1 ? pad + line : 0)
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

    override func layoutSubviews() {
        super.layoutSubviews()
        guard !header.isEmpty else { return }
        let info = layout(forWidth: bounds.width)
        let prose = theme.proseTheme
        let gap = prose.tableColumnGap
        let pad = prose.tableRowPadding
        let line = theme.hairlineHeight
        scrollView.frame = bounds
        scrollView.contentSize = CGSize(width: max(bounds.width, info.tableWidth), height: info.height)
        func place(_ row: [Cell], y: CGFloat, height: CGFloat) {
            var x: CGFloat = 0
            for (column, cell) in row.enumerated() {
                cell.view.frame = CGRect(x: x, y: y, width: info.widths[column], height: height)
                x += info.widths[column] + gap
            }
        }
        place(header, y: 0, height: info.headerHeight)
        var y = info.headerHeight + pad
        headerRule.frame = CGRect(x: 0, y: y, width: info.tableWidth, height: line)
        y += line
        for (index, row) in rows.enumerated() {
            y += pad
            place(row, y: y, height: info.rowHeights[index])
            y += info.rowHeights[index] + pad
            if index < rowRules.count {
                rowRules[index].frame = CGRect(x: 0, y: y, width: info.tableWidth, height: line)
                y += line
            }
        }
    }
}

/// Reusable vertical stack of partitioned prose segments (richText, quote, code, table, rule).
@MainActor
final class IOSProseBlockListView: UIView {
    @MainActor
    private enum Entry {
        case richText(IOSRichTextSegmentView)
        case quote(IOSQuoteBlockView)
        case code(IOSCodeBlockView)
        case table(IOSTableBlockView)
        case rule(UIView)

        var view: UIView {
            switch self {
            case .richText(let v): v
            case .quote(let v): v
            case .code(let v): v
            case .table(let v): v
            case .rule(let v): v
            }
        }

        func preferredHeight(forWidth width: CGFloat, hairline: CGFloat) -> CGFloat {
            switch self {
            case .richText(let v): v.preferredHeight(forWidth: width)
            case .quote(let v): v.preferredHeight(forWidth: width)
            case .code(let v): v.preferredHeight(forWidth: width)
            case .table(let v): v.preferredHeight(forWidth: width)
            case .rule: hairline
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
            case .richText(let v): v.reset()
            case .code(let v): v.prepareForReuse()
            case .quote(let v): v.prepareForReuse()
            default: break
            }
        }
    }

    private var entries: [Entry] = []
    private var placements: [NativeProsePlacement] = []
    private var proseTheme: NativeProseTheme?
    private var hairlineHeight: CGFloat = 1

    init() {
        super.init(frame: .zero)
        backgroundColor = .clear
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not drawn from a nib") }

    func prepareForReuse() {
        for entry in entries {
            entry.prepareForReuse()
            entry.view.removeFromSuperview()
        }
        entries.removeAll(keepingCapacity: true)
        placements.removeAll(keepingCapacity: true)
    }

    func resetRichText() {
        for entry in entries {
            if case .richText(let v) = entry { v.reset() }
        }
    }

    func configure(
        blocks: [ProseBlock], streaming: Bool, muted: Bool,
        highlighting: CodeHighlighting, theme: IOSFeedTheme
    ) {
        self.hairlineHeight = theme.hairlineHeight
        let prose = muted ? theme.mutedProseTheme : theme.proseTheme
        self.proseTheme = prose
        let placed = NativeProseSegment.placed(blocks, streaming: streaming, theme: prose)
        let segments = placed.map(\.segment)
        var nextEntries: [Entry] = []
        nextEntries.reserveCapacity(segments.count)

        for (i, segment) in segments.enumerated() {
            let entry: Entry
            if i < entries.count && entries[i].matches(segment) {
                entry = entries[i]
            } else {
                if i < entries.count {
                    entries[i].prepareForReuse()
                    entries[i].view.removeFromSuperview()
                }
                entry = makeEntry(for: segment, theme: theme)
                addSubview(entry.view)
            }
            switch (entry, segment) {
            case (.richText(let v), .richText(let sub)):
                v.configure(blocks: sub, muted: muted, markerColumn: placed[i].markerColumn, theme: theme)
            case (.quote(let v), .quote(let sub)):
                v.configure(
                    blocks: sub, streaming: streaming && i == segments.count - 1,
                    highlighting: highlighting, theme: theme)
            case (.code(let v), .code(let lang, let text, let isStreaming)):
                v.configure(
                    language: lang, text: text, streaming: isStreaming,
                    highlighting: highlighting, theme: theme)
            case (.table(let v), .table(let align, let header, let rows)):
                v.configure(alignments: align, header: header, rows: rows, theme: theme)
            case (.rule(let v), .rule):
                v.backgroundColor = theme.hairlineColor
            default:
                break
            }
            nextEntries.append(entry)
        }
        if entries.count > segments.count {
            for i in segments.count..<entries.count {
                entries[i].prepareForReuse()
                entries[i].view.removeFromSuperview()
            }
        }
        entries = nextEntries
        placements = placed
    }

    private func makeEntry(for segment: NativeProseSegment, theme: IOSFeedTheme) -> Entry {
        switch segment {
        case .richText: return .richText(IOSRichTextSegmentView())
        case .quote: return .quote(IOSQuoteBlockView())
        case .code: return .code(IOSCodeBlockView())
        case .table: return .table(IOSTableBlockView())
        case .rule:
            let v = UIView()
            v.backgroundColor = theme.hairlineColor
            return .rule(v)
        }
    }

    /// Where each entry stands at `width`: the spec's space between each
    /// pair, and a block inside a list's item in under the item's words.
    private func frames(forWidth width: CGFloat) -> [CGRect] {
        var out: [CGRect] = []
        out.reserveCapacity(entries.count)
        var y: CGFloat = 0
        for (i, entry) in entries.enumerated() {
            if i > 0, let proseTheme {
                y += NativeProsePlacement.spacing(from: placements[i - 1], to: placements[i], theme: proseTheme)
            }
            let indent = i < placements.count ? placements[i].indent : 0
            let w = max(1, width - indent)
            let h = entry.preferredHeight(forWidth: w, hairline: hairlineHeight)
            out.append(CGRect(x: indent, y: y, width: w, height: h))
            y += h
        }
        return out
    }

    func preferredHeight(forWidth width: CGFloat) -> CGFloat {
        frames(forWidth: width).last?.maxY ?? 0
    }

    /// Shrink-wrapped size for prompt bubbles (single rich-text segment fast path).
    func preferredBubbleSize(maxWidth: CGFloat) -> CGSize {
        if entries.count == 1, case .richText(let rt) = entries[0] {
            return rt.preferredSize(maxWidth: maxWidth)
        }
        return CGSize(width: maxWidth, height: preferredHeight(forWidth: maxWidth))
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        for (entry, target) in zip(entries, frames(forWidth: bounds.width)) {
            if entry.view.frame != target {
                entry.view.frame = target
            } else {
                entry.view.layoutSubviews()
            }
        }
    }
}

// MARK: - Native Attachment Chip & Image Card

// MARK: - A message's attachments

extension IOSFeedTheme {
    /// Chips and pictures among a message's words, in the words' face.
    var chipStyle: ChipStyle {
        ChipStyle(
            words: bodyFont, ink: inkColor, muted: inkMutedColor, faint: inkFaintColor, fill: raisedColor,
            border: hairlineColor, waiting: sunkenColor)
    }
}

/// What a message's attachments read and open in a chat.
@MainActor
struct IOSMessageLinks {
    let bytes: @MainActor (BlobRef) -> Data?
    let failed: @MainActor (BlobRef) -> Bool
    let open: @MainActor (AttachmentView) -> Void

    /// A weak hold on the chat: a cell kept past it opens nothing.
    static func of(_ model: ChatModel) -> IOSMessageLinks {
        IOSMessageLinks(
            bytes: { [weak model] in model?.bytes(of: $0) },
            failed: { [weak model] in model?.fetchFailed(of: $0) ?? false },
            open: { [weak model] view in
                switch view {
                case .image(let blob), .video(let blob), .file(let blob): model?.open(attachment: blob)
                case .sentReview(_, let review, let text): model?.open(round: SentRound(sent: review, text: text))
                case .terminal(let card): if let file = card.file { model?.open(attachment: file) }
                case .text, .page, .empty: break
                }
            })
    }

    /// Whether a tap on an attachment shows what it names.
    static func opens(_ view: AttachmentView) -> Bool {
        switch view {
        case .image, .video, .file, .sentReview: true
        case .terminal(let card): card.file != nil
        case .text, .page, .empty: false
        }
    }
}

/// The person's message as they wrote it, stacked: words with their chips
/// and small pictures in the line, blocks, pastes cut to their first lines,
/// and pictures on lines of their own. The Mac draws a message from the
/// same pieces.
@MainActor
final class IOSMessageView: UIView {
    @MainActor
    private enum Entry {
        case words(IOSSelectableTextView)
        case block(IOSProseBlockListView)
        case paste(IOSPasteView)
        case terminal(IOSTerminalCardView)
        case pictures(IOSPicturesView)

        var view: UIView {
            switch self {
            case .words(let v): v
            case .block(let v): v
            case .paste(let v): v
            case .terminal(let v): v
            case .pictures(let v): v
            }
        }

        func size(within width: CGFloat) -> CGSize {
            switch self {
            case .words(let v): v.measureSize(maxWidth: width)
            case .block(let v): v.preferredBubbleSize(maxWidth: width)
            case .paste(let v): v.size(within: width)
            case .terminal(let v): v.size(within: width)
            case .pictures(let v): v.size(within: width)
            }
        }
    }

    private static let spacing: CGFloat = 10
    private var entries: [Entry] = []
    private var shown: (parts: [ProsePart], expanded: Bool, opens: Bool, highlighting: CodeHighlighting, revision: Int, theme: ObjectIdentifier)?
    private(set) var parts: [ProsePart] = []

    /// - Parameters:
    ///   - toggle: shows the rest of a cut paste, or puts it away; nil where
    ///     it only stays cut, as a message still on its way.
    ///   - revision: moves as an attachment's bytes land.
    func configure(
        parts: [ProsePart], expanded: Bool, toggle: (() -> Void)?, highlighting: CodeHighlighting, revision: Int,
        links: IOSMessageLinks, theme: IOSFeedTheme
    ) {
        // Drawn again only for what it shows, so a selection in it outlasts
        // the rows around it moving.
        if let shown, shown.parts == parts, shown.expanded == expanded, shown.opens == (toggle != nil),
            shown.highlighting == highlighting, shown.revision == revision, shown.theme == ObjectIdentifier(theme)
        {
            return
        }
        shown = (parts, expanded, toggle != nil, highlighting, revision, ObjectIdentifier(theme))
        self.parts = parts
        clear()
        let style = theme.chipStyle
        let pieces = MessagePiece.pieces(
            of: parts, theme: theme.proseTheme,
            attachments: MessageAttachments(
                drawn: { Thumbnail.shape($0, bytes: links.bytes) != .unreadable },
                chip: { IOSAttachmentChip($0, style: style, bytes: links.bytes).text($1) },
                picture: { IOSPictureAttachment($0, style: style, bytes: links.bytes).text($1) }))
        entries = pieces.map { piece in
            switch piece {
            case .words(let text):
                let view = IOSSelectableTextView()
                view.setAttributedText(text)
                view.openChip = links.open
                return .words(view)
            case .block(let block):
                let view = IOSProseBlockListView()
                view.configure(blocks: [block], streaming: false, muted: false, highlighting: highlighting, theme: theme)
                return .block(view)
            case .paste(let text):
                return .paste(IOSPasteView(text, expanded: expanded, toggle: toggle, theme: theme))
            case .terminal(let card):
                return .terminal(IOSTerminalCardView(card, expanded: expanded, toggle: toggle, open: links.open))
            case .pictures(let blobs):
                return .pictures(IOSPicturesView(blobs, links: links, theme: theme))
            }
        }
        entries.forEach { addSubview($0.view) }
        setNeedsLayout()
    }

    func clear() {
        for entry in entries {
            if case .block(let v) = entry { v.prepareForReuse() }
            entry.view.removeFromSuperview()
        }
        entries.removeAll()
    }

    func forget() {
        clear()
        shown = nil
        parts = []
    }

    func size(within width: CGFloat) -> CGSize {
        let sizes = entries.map { $0.size(within: width) }
        return CGSize(
            width: sizes.map(\.width).max() ?? 0,
            height: sizes.map(\.height).reduce(0, +) + Self.spacing * CGFloat(max(0, sizes.count - 1)))
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        var y: CGFloat = 0
        for entry in entries {
            let size = entry.size(within: bounds.width)
            entry.view.frame = CGRect(x: 0, y: y, width: bounds.width, height: size.height)
            y += size.height + Self.spacing
        }
    }

    /// Every attachment the message draws, with where: for the driving door
    /// and for VoiceOver's actions.
    func attachments() -> [(view: AttachmentView, frame: CGRect, in: UIView)] {
        var out: [(AttachmentView, CGRect, UIView)] = []
        for entry in entries {
            switch entry {
            case .words(let v): out += v.attachmentFrames().map { ($0.view, $0.frame, v as UIView) }
            case .pictures(let v): out += v.pictures.map { (.image($0.blob), $0.bounds, $0 as UIView) }
            case .terminal(let v): out.append((.terminal(v.card), v.bounds, v))
            case .block, .paste: break
            }
        }
        return out
    }

    var pastes: [IOSPasteView] {
        entries.compactMap { if case .paste(let v) = $0 { v } else { nil } }
    }
}

/// A terminal's output in a sent message: the command and its last rows in
/// the terminal's colours. A tap shows all of it: in place when it came with
/// the message, else in the system's preview.
@MainActor
final class IOSTerminalCardView: UIView {
    let card: TerminalCard
    private let expanded: Bool
    private let act: (() -> Void)?

    init(
        _ card: TerminalCard, expanded: Bool, toggle: (() -> Void)?, open: @escaping @MainActor (AttachmentView) -> Void
    ) {
        self.card = card
        self.expanded = expanded
        act = if card.file != nil {
            { open(.terminal(card)) }
        } else if TerminalCardPainter.expands(card) {
            toggle
        } else {
            nil
        }
        super.init(frame: .zero)
        backgroundColor = .clear
        contentMode = .redraw
        isAccessibilityElement = true
        accessibilityTraits = act == nil ? .staticText : .button
        accessibilityLabel = ChatWords.chip(.terminal(card))
        accessibilityValue = card.tail.map { $0.map(\.text).joined() }.joined(separator: "\n")
        if act != nil { addGestureRecognizer(UITapGestureRecognizer(target: self, action: #selector(tapped))) }
        registerForTraitChanges([UITraitUserInterfaceStyle.self]) { (self: Self, _) in self.setNeedsDisplay() }
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not drawn from a nib") }

    private var painter: TerminalCardPainter {
        TerminalCardPainter(
            card: card, outcome: TerminalWords.outcome(card), expanded: expanded,
            metrics: TerminalGridView.metrics(UIFontMetrics(forTextStyle: .footnote).scaledValue(for: 11.5)),
            theme: .appearance(dark: traitCollection.userInterfaceStyle == .dark))
    }

    func size(within width: CGFloat) -> CGSize { painter.size(within: width) }

    override func draw(_ rect: CGRect) {
        guard let cg = UIGraphicsGetCurrentContext() else { return }
        let painter = painter
        let ground = CGRect(origin: .zero, size: painter.size(within: bounds.width))
        cg.setFillColor(painter.theme.background.cgColor)
        cg.setStrokeColor(painter.theme.hairline.cgColor)
        let edge = UIBezierPath(roundedRect: ground.insetBy(dx: 0.5, dy: 0.5), cornerRadius: 10)
        edge.fill()
        edge.stroke()
        painter.draw(in: ground.size, on: cg)
    }

    @objc private func tapped() { act?() }

    override func accessibilityActivate() -> Bool {
        act?()
        return act != nil
    }
}

/// A long paste in a sent message: its first lines in the code face, set
/// into the bubble, and a way to the rest.
@MainActor
final class IOSPasteView: UIView {
    private let textView = IOSSelectableTextView()
    private(set) var button: IOSReachingButton?
    private let toggle: (() -> Void)?
    private let border: UIColor
    let expanded: Bool
    let lines: Int

    init(_ text: String, expanded: Bool, toggle: (() -> Void)?, theme: IOSFeedTheme) {
        self.toggle = toggle
        self.expanded = expanded
        lines = DraftAttachment.lines(text)
        border = theme.hairlineColor
        super.init(frame: .zero)
        backgroundColor = theme.raisedColor
        layer.cornerRadius = theme.controlRadius
        layer.cornerCurve = .continuous
        layer.borderWidth = theme.hairlineHeight
        let cut = MessagePiece.cut(text)
        let paragraph = NSMutableParagraphStyle()
        paragraph.lineSpacing = 2
        // Cut short, each line stands on one, so a log's long lines leave
        // its preview as tall as any other.
        if !expanded, toggle == nil || !cut.whole, cut.text.contains("\n") { paragraph.lineBreakMode = .byTruncatingTail }
        let shown = expanded ? (text.hasSuffix("\n") ? String(text.dropLast()) : text) : cut.text
        textView.setAttributedText(NSAttributedString(string: shown, attributes: [
            .font: theme.monoSmallFont, .foregroundColor: theme.inkMutedColor, .paragraphStyle: paragraph,
        ]))
        addSubview(textView)
        if !cut.whole, toggle != nil {
            let button = IOSReachingButton(type: .system)
            button.setAttributedTitle(NSAttributedString(string: title, attributes: [
                .font: theme.captionFont, .foregroundColor: theme.inkColor,
            ]), for: .normal)
            button.contentHorizontalAlignment = .leading
            button.addTarget(self, action: #selector(toggled), for: .touchUpInside)
            addSubview(button)
            self.button = button
        }
        registerForTraitChanges([UITraitUserInterfaceStyle.self]) { (self: Self, _) in self.setNeedsLayout() }
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not drawn from a nib") }

    /// "Show all 40 lines", or "Show less" once it shows them.
    var title: String {
        expanded ? String(localized: "Show less")
            : lines > MessagePiece.pasteLines ? String(localized: "Show all \(lines) lines") : String(localized: "Show all")
    }

    @objc private func toggled() { toggle?() }

    func size(within width: CGFloat) -> CGSize {
        let words = textView.measureSize(maxWidth: max(1, width - 24))
        let least = button.map { ceil($0.intrinsicContentSize.width) } ?? 0
        return CGSize(width: min(width, max(words.width, least) + 24), height: words.height + 18 + (button == nil ? 0 : 30))
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        // A layer's colour is fixed: it follows light and dark from here.
        layer.borderColor = border.resolvedColor(with: traitCollection).cgColor
        let height = textView.measureHeight(forWidth: max(1, bounds.width - 24))
        textView.frame = CGRect(x: 12, y: 9, width: max(1, bounds.width - 24), height: height)
        if let button {
            button.frame = CGRect(x: 12, y: 9 + height + 4, width: ceil(button.intrinsicContentSize.width), height: 26)
        }
    }
}

/// A button drawn small whose target reaches past its edges, so a thumb
/// finds it.
@MainActor
final class IOSReachingButton: UIButton {
    override func point(inside point: CGPoint, with event: UIEvent?) -> Bool {
        let dx = max(0, (44 - bounds.width) / 2)
        let dy = max(0, (44 - bounds.height) / 2)
        return bounds.insetBy(dx: -dx, dy: -dy).contains(point)
    }

    /// Activated as a tap would: inside a message read as one element it
    /// is reached by where it stands, not as an element of its own.
    override func accessibilityActivate() -> Bool {
        sendActions(for: .touchUpInside)
        return true
    }
}

/// The pictures of a message side by side, wrapping: one at a size to be
/// seen, several as a row to pick from. Each opens over the screen.
@MainActor
final class IOSPicturesView: UIView {
    private static let gap: CGFloat = 6
    let pictures: [IOSPictureView]

    init(_ blobs: [BlobRef], links: IOSMessageLinks, theme: IOSFeedTheme, most: CGSize = CGSize(width: 260, height: 200)) {
        let box = blobs.count == 1 ? most : CGSize(width: 120, height: 90)
        pictures = blobs.map { IOSPictureView($0, box: box, fills: blobs.count > 1, links: links, theme: theme) }
        super.init(frame: .zero)
        pictures.forEach(addSubview)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not drawn from a nib") }

    private func frames(within width: CGFloat) -> [CGRect] {
        var frames: [CGRect] = []
        var at = CGPoint.zero
        var row: CGFloat = 0
        for picture in pictures {
            let size = picture.size(within: width)
            if at.x > 0, at.x + size.width > width {
                at = CGPoint(x: 0, y: at.y + row + Self.gap)
                row = 0
            }
            frames.append(CGRect(origin: at, size: size))
            at.x += size.width + Self.gap
            row = max(row, size.height)
        }
        return frames
    }

    func size(within width: CGFloat) -> CGSize {
        let frames = frames(within: width)
        return CGSize(width: frames.map(\.maxX).max() ?? 0, height: frames.map(\.maxY).max() ?? 0)
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        for (picture, frame) in zip(pictures, frames(within: bounds.width)) { picture.frame = frame }
    }
}

/// One attached picture or video, drawn once its bytes are here and opened
/// with a tap; until then the room it will take, marked as what it is.
@MainActor
final class IOSPictureView: UIControl {
    let blob: BlobRef
    private let box: CGSize
    private let fills: Bool
    private let links: IOSMessageLinks
    private let style: ChipStyle
    private let radius: CGFloat

    /// - Parameter fills: cut to `box`, for a row of pictures one size;
    ///   else whole within it.
    init(_ blob: BlobRef, box: CGSize, fills: Bool, links: IOSMessageLinks, theme: IOSFeedTheme) {
        self.blob = blob
        self.box = box
        self.fills = fills
        self.links = links
        style = theme.chipStyle
        radius = theme.controlRadius
        super.init(frame: .zero)
        backgroundColor = .clear
        contentMode = .redraw
        isAccessibilityElement = true
        accessibilityTraits = .button
        accessibilityLabel = ChatWords.chip(.image(blob))
        addTarget(self, action: #selector(tapped), for: .touchUpInside)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not drawn from a nib") }

    func size(within width: CGFloat) -> CGSize {
        let most = CGSize(width: min(box.width, width), height: box.height)
        guard !fills, case .sized(let picture) = Thumbnail.shape(blob, bytes: links.bytes) else { return most }
        // A picture smaller than its box stands at its own size, as a
        // screenshot's points; a sliver keeps enough side to be tapped.
        let scale = min(1, most.width / (picture.width / 2), most.height / (picture.height / 2))
        return CGSize(
            width: min(most.width, max(44, (picture.width / 2 * scale).rounded())),
            height: min(most.height, max(44, (picture.height / 2 * scale).rounded())))
    }

    override func draw(_ rect: CGRect) {
        let picture = Thumbnail.picture(blob, bytes: links.bytes) { [weak self] in self?.setNeedsDisplay() }
        ChipDrawing.picture(
            picture, of: blob, in: bounds, radius: radius, style: style,
            glyph: picture == nil && links.failed(blob) ? .refreshCw : .image)
    }

    @objc private func tapped() { links.open(.image(blob)) }

    override func accessibilityActivate() -> Bool {
        links.open(.image(blob))
        return true
    }
}

// MARK: - 1. IOSProseCell

@MainActor
final class IOSProseCell: IOSFeedCell, IOSMessageActionsProviding {
    private(set) var messageActions: IOSMessageActions?

    private enum PartView {
        case text(IOSProseBlockListView)
        case chip(IOSSelectableTextView)
        case image(IOSPicturesView)

        var view: UIView {
            switch self {
            case .text(let v): v
            case .chip(let v): v
            case .image(let v): v
            }
        }
    }

    override var cellKind: IOSFeedCellKind { .prose }
    private var partViews: [PartView] = []
    private var closingView: IOSSelectableTextView?

    private var lastRowId: String?
    private var lastParts: [ProsePart] = []
    private var lastStreaming = false
    private var lastWorkingNote = false
    private var lastClosing: TurnClosing?
    private var lastAttachmentRevision = -1
    private var lastThemeKey: ObjectIdentifier?
    private var lastHighlighting = CodeHighlighting.plain
    private var hasClosing = false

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
        hasClosing = false
        lastRowId = nil
        lastParts = []
        lastClosing = nil
        lastAttachmentRevision = -1
        lastThemeKey = nil
    }

    func configure(row: Row, model: ChatModel, attachmentRevision: Int, environment: CellEnvironment, theme: IOSFeedTheme) {
        guard case .prose(let parts, let streaming, let workingNote) = row.kind else { return }
        messageActions = .message(parts, model: model)
        let themeKey = ObjectIdentifier(theme)
        if lastRowId == row.id && lastParts == parts && lastStreaming == streaming
            && lastWorkingNote == workingNote && lastClosing == row.closing
            && lastAttachmentRevision == attachmentRevision && lastThemeKey == themeKey
            && lastHighlighting == environment.codeHighlighting
        {
            return
        }
        currentTheme = theme
        let sameRow = (lastRowId == row.id)
        lastRowId = row.id
        lastParts = parts
        lastStreaming = streaming
        lastWorkingNote = workingNote
        lastClosing = row.closing
        lastAttachmentRevision = attachmentRevision
        lastThemeKey = themeKey
        lastHighlighting = environment.codeHighlighting

        var next: [PartView] = []
        next.reserveCapacity(parts.count)
        for (i, part) in parts.enumerated() {
            switch part {
            case .text(let markdown):
                let view: IOSProseBlockListView
                if i < partViews.count, case .text(let existing) = partViews[i] {
                    view = existing
                    view.isHidden = false
                    if !sameRow { view.resetRichText() }
                } else {
                    if i < partViews.count { partViews[i].view.removeFromSuperview() }
                    view = IOSProseBlockListView()
                    bodyView.addSubview(view)
                }
                view.configure(
                    blocks: markdown.blocks,
                    streaming: streaming && i == parts.count - 1,
                    muted: workingNote,
                    highlighting: environment.codeHighlighting,
                    theme: theme)
                next.append(.text(view))
            case .attachment(let attachment):
                if i < partViews.count {
                    if case .text(let oldText) = partViews[i] { oldText.prepareForReuse() }
                    partViews[i].view.removeFromSuperview()
                }
                // A picture or a video as itself, anything else as a chip; a
                // tap opens any of them.
                let links = IOSMessageLinks.of(model)
                if let blob = attachment.pictured, Thumbnail.shape(blob, bytes: links.bytes) != .unreadable {
                    let pictures = IOSPicturesView(
                        [blob], links: links, theme: theme, most: CGSize(width: 340, height: 300))
                    bodyView.addSubview(pictures)
                    next.append(.image(pictures))
                } else {
                    let chip = IOSSelectableTextView()
                    chip.setAttributedText(
                        IOSAttachmentChip(attachment, style: theme.chipStyle, bytes: links.bytes)
                            .text([.font: theme.bodyFont]))
                    chip.openChip = links.open
                    bodyView.addSubview(chip)
                    next.append(.chip(chip))
                }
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
            hasClosing = true
            let tv = closingView ?? {
                let v = IOSSelectableTextView()
                bodyView.addSubview(v)
                closingView = v
                return v
            }()
            tv.isHidden = false
            tv.setAttributedText(NSAttributedString(string: closing.words, attributes: [
                .font: theme.detailFont,
                .foregroundColor: closing.failed ? theme.removedColor : theme.inkMutedColor,
            ]))
        } else {
            hasClosing = false
            closingView?.isHidden = true
        }
        setNeedsLayout()
    }

    override func preferredBodyHeight(forWidth width: CGFloat) -> CGFloat {
        var y: CGFloat = 0
        for (i, part) in partViews.enumerated() {
            switch part {
            case .text(let v): y += v.preferredHeight(forWidth: width)
            case .chip(let v): y += v.measureHeight(forWidth: width)
            case .image(let v): y += v.size(within: width).height
            }
            if i < partViews.count - 1 { y += 8 }
        }
        y += RowGrid.prose
        if hasClosing, let closingView {
            y += 6 + closingView.measureHeight(forWidth: width) + 6
        }
        return y
    }

    override func layoutBody(width: CGFloat) {
        var y: CGFloat = 0
        for (i, part) in partViews.enumerated() {
            switch part {
            case .text(let v):
                let h = v.preferredHeight(forWidth: width)
                let frame = CGRect(x: 0, y: y, width: width, height: h)
                if v.frame != frame { v.frame = frame } else { v.layoutSubviews() }
                y += h
            case .chip(let v):
                let sz = v.measureSize(maxWidth: width)
                v.frame = CGRect(x: 0, y: y, width: sz.width, height: sz.height)
                y += sz.height
            case .image(let v):
                let sz = v.size(within: width)
                v.frame = CGRect(x: 0, y: y, width: sz.width, height: sz.height)
                y += sz.height
            }
            if i < partViews.count - 1 { y += 8 }
        }
        y += RowGrid.prose
        if hasClosing, let closingView {
            y += 6
            let ch = closingView.measureHeight(forWidth: width)
            closingView.frame = CGRect(x: 0, y: y, width: width, height: ch)
        }
    }

    override func collectReportedElements(prefix: String?, includeGeometry: Bool, into out: inout [IdentifiedElement]) {
        let value = lastStreaming ? "streaming" : (lastWorkingNote ? "working-note" : "final")
        makeReported(
            identifier: "chat.row.prose",
            label: ChatWords.text(of: lastParts),
            value: value,
            view: bodyView,
            in: self,
            prefix: prefix,
            includeGeometry: includeGeometry,
            into: &out)
        for p in partViews {
            switch p {
            case .text(let v):
                makeReported(
                    identifier: "chat.prose.render", value: "rendered",
                    view: v, in: self, prefix: prefix, includeGeometry: includeGeometry, into: &out)
            case .chip(let v):
                for chip in v.attachmentFrames() {
                    makeReported(
                        identifier: "chat.attachment", label: ChatWords.chip(chip.view), view: v, in: self,
                        prefix: prefix, includeGeometry: includeGeometry, rect: chip.frame, into: &out)
                }
            case .image(let v):
                for picture in v.pictures {
                    makeReported(
                        identifier: "chat.attachment", label: ChatWords.chip(.image(picture.blob)),
                        view: picture, in: self, prefix: prefix, includeGeometry: includeGeometry, into: &out)
                }
            }
        }
        if let closing = lastClosing, let tv = closingView, !tv.isHidden {
            makeReported(
                identifier: "chat.row.turn-detail", label: closing.words,
                view: tv, in: self, prefix: prefix, includeGeometry: includeGeometry, into: &out)
        }
    }
}

// MARK: - 2. IOSFoldLineCell (TurnLine & EarlierWork)

/// The line a row is named and pressed by. VoiceOver reads it as one element
/// and nothing drawn inside it apart, so it holds only what its label says;
/// what the row opens to stands beside it, an element of its own.
@MainActor
final class IOSRowHeadline: UIControl {
    /// What pressing the line does; nil for a line that only reads.
    var onActivate: (() -> Void)? {
        didSet { isUserInteractionEnabled = onActivate != nil }
    }
    /// What a touch does where that depends on the place it began, in this
    /// view's coordinates; `onActivate` where nil.
    var onTouch: ((CGPoint) -> Void)?
    private var began = CGPoint.zero

    override init(frame: CGRect) {
        super.init(frame: frame)
        isAccessibilityElement = true
        isUserInteractionEnabled = false
        addTarget(self, action: #selector(touched), for: .touchUpInside)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not drawn from a nib") }

    /// Where a thumb reaches the line. One drawn under 44 points tall reaches
    /// into the gaps around it, which leaves the chat drawn as close as it is
    /// (see `FeedView.hitTest`).
    var target: CGRect {
        guard onActivate != nil else { return bounds }
        return bounds.insetBy(dx: 0, dy: -max(0, (44 - bounds.height) / 2))
    }

    override var accessibilityFrame: CGRect {
        get { UIAccessibility.convertToScreenCoordinates(target, in: self) }
        set {}
    }

    override func beginTracking(_ touch: UITouch, with event: UIEvent?) -> Bool {
        began = touch.location(in: self)
        return super.beginTracking(touch, with: event)
    }

    @objc private func touched() {
        if let onTouch { onTouch(began) } else { onActivate?() }
    }

    override func accessibilityActivate() -> Bool {
        guard let onActivate else { return false }
        onActivate()
        return true
    }
}

@MainActor
final class IOSFoldLineCell: IOSFeedCell {
    override var cellKind: IOSFeedCellKind { .foldLine }
    private let buttonArea = IOSRowHeadline()
    private let wordsLabel = UILabel()
    private let chevronView = UIImageView()
    private let stateLabel = UILabel()
    private let hairline = UIView()
    private var closingView: IOSSelectableTextView?
    private var onToggle: (() -> Void)?

    private var reportedIdentifier = ""
    private var reportedWordsIdentifier: String?
    private var reportedLabel = ""
    private var reportedValue = ""
    private var lastClosing: TurnClosing?
    private var isOpen = false
    private var cachedWordsWidth: CGFloat = 0

    override init(frame: CGRect) {
        super.init(frame: frame)
        wordsLabel.numberOfLines = 1
        wordsLabel.lineBreakMode = .byTruncatingTail
        stateLabel.numberOfLines = 1
        stateLabel.lineBreakMode = .byTruncatingTail
        chevronView.contentMode = .scaleAspectFit
        chevronView.image = glyphImage(.chevronRight, pointSize: 10)
        buttonArea.addSubview(wordsLabel)
        buttonArea.addSubview(chevronView)
        buttonArea.addSubview(stateLabel)
        bodyView.addSubview(buttonArea)
        bodyView.addSubview(hairline)
    }

    override func accessibilityActivate() -> Bool {
        buttonArea.accessibilityActivate()
    }

    override func prepareForReuse() {
        super.prepareForReuse()
        onToggle = nil
        closingView?.isHidden = true
        lastClosing = nil
    }

    func configure(row: Row, host: String, theme: IOSFeedTheme, toggle: @escaping () -> Void) {
        currentTheme = theme
        let words: String
        let failed: Bool
        let open: Bool
        let state: String?
        let value: String
        let identifier: String
        let wordsIdentifier: String?
        let hint: String
        // Whether the row opens anything: a turn with no work behind it is
        // words alone.
        let opens: Bool

        switch row.kind {
        case .turnLine(let line):
            opens = line.work
            words = ChatWords.turnLine(line)
            failed = line.outcome == .failed
            open = line.open
            state = ChatWords.turnLineState(line, host: host)
            value = Self.foldValue(open: line.open, loading: line.loading, unreachable: line.unreachable, failed: line.failed)
            identifier = "chat.row.turn-line:\(line.turn)"
            wordsIdentifier = "chat.row.turn-line"
            hint = line.open ? String(localized: "Hides the turn’s work") : String(localized: "Shows the turn’s work")
        case .earlierWork(_, let isOpen, let loading, let unreachable, let isFailed):
            opens = true
            words = ChatWords.earlierWork
            failed = false
            open = isOpen
            state = ChatWords.readingState(unreachable: unreachable, failed: isFailed, loading: loading, host: host)
            value = Self.foldValue(open: isOpen, loading: loading, unreachable: unreachable, failed: isFailed)
            identifier = "chat.row.earlier-work"
            wordsIdentifier = nil
            hint = isOpen ? String(localized: "Hides the earlier work") : String(localized: "Shows the earlier work")
        default:
            return
        }

        onToggle = opens ? toggle : nil
        buttonArea.onActivate = onToggle
        chevronView.isHidden = !opens
        self.isOpen = open
        reportedIdentifier = identifier
        reportedWordsIdentifier = wordsIdentifier
        reportedLabel = [words, state ?? ""].filter { !$0.isEmpty }.joined(separator: ", ")
        reportedValue = opens ? value : ""

        wordsLabel.font = theme.detailFont
        wordsLabel.textColor = failed ? theme.removedColor : theme.inkMutedColor
        if wordsLabel.text != words || cachedWordsWidth == 0 {
            wordsLabel.text = words
            cachedWordsWidth = ceil(wordsLabel.sizeThatFits(CGSize(width: CGFloat.greatestFiniteMagnitude, height: 44)).width)
        }
        chevronView.tintColor = theme.inkFaintColor
        chevronView.transform = open ? CGAffineTransform(rotationAngle: .pi / 2) : .identity
        stateLabel.font = theme.captionFont
        stateLabel.textColor = theme.inkFaintColor
        stateLabel.text = state
        stateLabel.isHidden = state == nil
        hairline.backgroundColor = theme.hairlineColor

        lastClosing = row.closing
        if let closing = row.closing {
            let tv = closingView ?? {
                let v = IOSSelectableTextView()
                bodyView.addSubview(v)
                closingView = v
                return v
            }()
            tv.isHidden = false
            tv.setAttributedText(NSAttributedString(string: closing.words, attributes: [
                .font: theme.detailFont,
                .foregroundColor: closing.failed ? theme.removedColor : theme.inkMutedColor,
            ]))
        } else {
            closingView?.isHidden = true
        }

        buttonArea.accessibilityIdentifier = identifier
        buttonArea.accessibilityLabel = reportedLabel
        buttonArea.accessibilityValue = opens ? value : nil
        buttonArea.accessibilityHint = opens ? hint : nil
        buttonArea.accessibilityTraits = opens ? .button : .staticText
        var ax: [Any] = [buttonArea]
        if let tv = closingView, !tv.isHidden { ax.append(tv) }
        bodyView.isAccessibilityElement = false
        bodyView.accessibilityIdentifier = nil
        bodyView.accessibilityElements = ax
        accessibilityElements = [bodyView]
        setNeedsLayout()
    }

    private static func foldValue(open: Bool, loading: Bool, unreachable: Bool, failed: Bool) -> String {
        unreachable ? "unreachable" : failed ? "failed" : loading ? "loading" : open ? "open" : "folded"
    }

    @objc private func tapped() { onToggle?() }

    private var rowHeight: CGFloat {
        max(44, ceil(currentTheme.detailFont.lineHeight) + 12)
    }

    override func preferredBodyHeight(forWidth width: CGFloat) -> CGFloat {
        var h = rowHeight + currentTheme.hairlineHeight + RowGrid.afterRun
        if let tv = closingView, !tv.isHidden {
            h += 6 + tv.measureHeight(forWidth: width) + 6
        }
        return h
    }

    override func layoutBody(width: CGFloat) {
        let rh = rowHeight
        buttonArea.frame = CGRect(x: 0, y: 0, width: width, height: rh)
        let lineH = ceil(currentTheme.detailFont.lineHeight)
        let textY = (rh - lineH) / 2
        let wordsW = min(max(0, width - 24), cachedWordsWidth)
        wordsLabel.frame = CGRect(x: 0, y: textY, width: wordsW, height: lineH)
        let chevX = wordsW + 6
        chevronView.transform = .identity
        chevronView.frame = CGRect(x: chevX, y: (rh - 12) / 2, width: 12, height: 12)
        chevronView.transform = isOpen ? CGAffineTransform(rotationAngle: .pi / 2) : .identity
        if !stateLabel.isHidden {
            let sx = chevX + 18
            let stateH = ceil(currentTheme.captionFont.lineHeight)
            stateLabel.frame = CGRect(x: sx, y: (rh - stateH) / 2, width: max(0, width - sx), height: stateH)
        }
        hairline.frame = CGRect(x: 0, y: rh, width: width, height: currentTheme.hairlineHeight)
        if let tv = closingView, !tv.isHidden {
            let y = rh + currentTheme.hairlineHeight + RowGrid.afterRun + 6
            tv.frame = CGRect(x: 0, y: y, width: width, height: tv.measureHeight(forWidth: width))
        }
    }

    override func collectReportedElements(prefix: String?, includeGeometry: Bool, into out: inout [IdentifiedElement]) {
        if let wordsId = reportedWordsIdentifier {
            makeReported(
                identifier: wordsId, view: buttonArea, in: self,
                prefix: prefix, includeGeometry: includeGeometry, into: &out)
        }
        makeReported(
            identifier: reportedIdentifier, label: reportedLabel, value: reportedValue,
            view: buttonArea, in: self, prefix: prefix, includeGeometry: includeGeometry, into: &out)
        if let closing = lastClosing, let tv = closingView, !tv.isHidden {
            makeReported(
                identifier: "chat.row.turn-detail", label: closing.words,
                view: tv, in: self, prefix: prefix, includeGeometry: includeGeometry, into: &out)
        }
    }
}

// MARK: - 3. IOSPromptCell (Prompt & Landing)

@MainActor
final class IOSPromptCell: IOSFeedCell, IOSMessageActionsProviding {
    override var cellKind: IOSFeedCellKind { .prompt }
    private(set) var messageActions: IOSMessageActions?
    private let bubble = UIView()
    private let message = IOSMessageView()
    private let captionLabel = UILabel()

    private var reportedIdentifier = "chat.row.prompt"
    private var reportedLabel = ""
    private var reportedValue: String?
    private var hasCaption = false
    private var lastClosing: TurnClosing?
    private var closingView: IOSSelectableTextView?

    override init(frame: CGRect) {
        super.init(frame: frame)
        bubble.layer.cornerCurve = .continuous
        bubble.addSubview(message)
        captionLabel.numberOfLines = 1
        captionLabel.textAlignment = .right
        // The bubble says it.
        captionLabel.accessibilityElementsHidden = true
        bodyView.addSubview(bubble)
        bodyView.addSubview(captionLabel)
    }

    override func prepareForReuse() {
        super.prepareForReuse()
        message.forget()
        closingView?.isHidden = true
        lastClosing = nil
        hasCaption = false
    }

    /// - Parameters:
    ///   - expanded: whether a long paste in it shows every line.
    ///   - toggle: opens a long paste or puts it away; a message on its way
    ///     keeps its paste cut.
    ///   - attachmentRevision: moves as an attachment's bytes land.
    func configure(
        segments: [ProsePart], steered: Bool, landing: FeedLanding? = nil, closing: TurnClosing? = nil,
        expanded: Bool = false, toggle: (() -> Void)? = nil, attachmentRevision: Int = 0,
        model: ChatModel, environment: CellEnvironment, theme: IOSFeedTheme
    ) {
        currentTheme = theme
        messageActions = .message(segments, model: model)

        bubble.backgroundColor = theme.sunkenColor
        bubble.layer.cornerRadius = theme.controlRadius + 3
        let links = IOSMessageLinks.of(model)
        message.configure(
            parts: segments, expanded: expanded, toggle: landing == nil ? toggle : nil,
            highlighting: environment.codeHighlighting, revision: attachmentRevision, links: links, theme: theme)

        captionLabel.font = theme.captionFont
        captionLabel.textColor = theme.inkFaintColor
        if let landing {
            captionLabel.text = landing.state
            hasCaption = landing.state != nil
            reportedIdentifier = landing.id
            reportedLabel = ChatWords.text(of: segments)
            reportedValue = landing.state
        } else if steered {
            captionLabel.text = String(localized: "steered")
            hasCaption = true
            reportedIdentifier = "chat.row.prompt"
            reportedLabel = ChatWords.text(of: segments)
            reportedValue = "steered"
        } else {
            captionLabel.text = nil
            hasCaption = false
            reportedIdentifier = "chat.row.prompt"
            reportedLabel = ChatWords.text(of: segments)
            reportedValue = nil
        }
        captionLabel.isHidden = !hasCaption

        lastClosing = closing
        if let closing {
            let tv = closingView ?? {
                let v = IOSSelectableTextView()
                bodyView.addSubview(v)
                closingView = v
                return v
            }()
            tv.isHidden = false
            tv.setAttributedText(NSAttributedString(string: closing.words, attributes: [
                .font: theme.detailFont,
                .foregroundColor: closing.failed ? theme.removedColor : theme.inkMutedColor,
            ]))
        } else {
            closingView?.isHidden = true
        }

        // The bubble is the element, with its caption: the turn's closing
        // words under it are read beside it.
        bubble.isAccessibilityElement = true
        bubble.accessibilityIdentifier = reportedIdentifier
        bubble.accessibilityLabel = [ChatWords.spoken(of: segments), captionLabel.text]
            .compactMap { $0 }.joined(separator: ", ")
        // The message is read as one: what in it opens, or opens out, is
        // offered as its actions.
        var actions: [UIAccessibilityCustomAction] = []
        var named = Set<String>()
        for attachment in message.attachments() where IOSMessageLinks.opens(attachment.view) {
            let name = ChatWords.chip(attachment.view)
            guard named.insert(name).inserted else { continue }
            let view = attachment.view
            actions.append(UIAccessibilityCustomAction(name: String(localized: "Open \(name)")) { _ in
                links.open(view)
                return true
            })
        }
        if landing == nil, let toggle, let paste = message.pastes.first(where: { $0.button != nil }) {
            actions.append(UIAccessibilityCustomAction(name: paste.title) { _ in
                toggle()
                return true
            })
        }
        bubble.accessibilityCustomActions = actions
        setNeedsLayout()
    }

    private func bubbleSize(forWidth width: CGFloat) -> CGSize {
        let widest = max(60, width - 44)
        let size = message.size(within: max(20, widest - 28))
        return CGSize(width: min(widest, size.width + 28), height: size.height + 20)
    }

    override func preferredBodyHeight(forWidth width: CGFloat) -> CGFloat {
        var h = bubbleSize(forWidth: width).height
        if hasCaption { h += 6 + ceil(currentTheme.captionFont.lineHeight) }
        h += RowGrid.prose
        if let tv = closingView, !tv.isHidden {
            h += 6 + tv.measureHeight(forWidth: width) + 6
        }
        return h
    }

    override func layoutBody(width: CGFloat) {
        let size = bubbleSize(forWidth: width)
        bubble.frame = CGRect(x: max(0, width - size.width), y: 0, width: size.width, height: size.height)
        message.frame = bubble.bounds.insetBy(dx: 14, dy: 10)
        message.layoutIfNeeded()
        var y = size.height
        if hasCaption {
            y += 6
            let ch = ceil(currentTheme.captionFont.lineHeight)
            captionLabel.frame = CGRect(x: 0, y: y, width: width, height: ch)
            y += ch
        }
        if let tv = closingView, !tv.isHidden {
            y += RowGrid.prose + 6
            tv.frame = CGRect(x: 0, y: y, width: width, height: tv.measureHeight(forWidth: width))
        }
    }

    override func collectReportedElements(prefix: String?, includeGeometry: Bool, into out: inout [IdentifiedElement]) {
        makeReported(
            identifier: reportedIdentifier, label: reportedLabel, value: reportedValue,
            view: bubble, in: self, prefix: prefix, includeGeometry: includeGeometry, into: &out)
        for attachment in message.attachments() {
            makeReported(
                identifier: "chat.attachment", label: ChatWords.chip(attachment.view), view: attachment.in, in: self,
                prefix: prefix, includeGeometry: includeGeometry, rect: attachment.frame, into: &out)
        }
        for paste in message.pastes {
            makeReported(
                identifier: "chat.paste", label: String(localized: "\(paste.lines) lines"),
                value: paste.expanded ? "expanded" : "cut", view: paste, in: self, prefix: prefix,
                includeGeometry: includeGeometry, into: &out)
            if let button = paste.button {
                makeReported(
                    identifier: "chat.paste.toggle", label: paste.title, view: button, in: self, prefix: prefix,
                    includeGeometry: includeGeometry, into: &out)
            }
        }
        if let closing = lastClosing, let tv = closingView, !tv.isHidden {
            makeReported(
                identifier: "chat.row.turn-detail", label: closing.words,
                view: tv, in: self, prefix: prefix, includeGeometry: includeGeometry, into: &out)
        }
    }
}

// MARK: - 4. IOSRuleCell (Compaction & Boundary)

@MainActor
final class IOSRuleCell: IOSFeedCell {
    override var cellKind: IOSFeedCellKind { .rule }
    private let leftLine = UIView()
    private let label = UILabel()
    private let rightLine = UIView()
    private var reportedIdentifier = ""
    private var reportedLabel = ""

    override init(frame: CGRect) {
        super.init(frame: frame)
        label.numberOfLines = 1
        label.lineBreakMode = .byTruncatingTail
        bodyView.addSubview(leftLine)
        bodyView.addSubview(label)
        bodyView.addSubview(rightLine)
    }

    func configure(kind: String, text: String, theme: IOSFeedTheme) {
        currentTheme = theme
        reportedIdentifier = "chat.row.\(kind)"
        reportedLabel = text
        leftLine.backgroundColor = theme.hairlineColor
        rightLine.backgroundColor = theme.hairlineColor
        label.font = theme.captionFont
        label.textColor = theme.inkFaintColor
        label.text = text
        bodyView.isAccessibilityElement = true
        bodyView.accessibilityIdentifier = reportedIdentifier
        bodyView.accessibilityLabel = text
        setNeedsLayout()
    }

    override func preferredBodyHeight(forWidth width: CGFloat) -> CGFloat {
        4 + ceil(currentTheme.captionFont.lineHeight) + RowGrid.afterRun
    }

    override func layoutBody(width: CGFloat) {
        let lh = ceil(currentTheme.captionFont.lineHeight)
        let lw = min(max(0, width - RowGrid.text - 16), ceil(label.sizeThatFits(CGSize(width: width, height: lh)).width))
        let midY = 4 + lh / 2
        let hh = currentTheme.hairlineHeight
        leftLine.frame = CGRect(x: 0, y: midY - hh / 2, width: RowGrid.cell, height: hh)
        label.frame = CGRect(x: RowGrid.text, y: 4, width: lw, height: lh)
        let rx = RowGrid.text + lw + RowGrid.spacing
        rightLine.frame = CGRect(x: rx, y: midY - hh / 2, width: max(0, width - rx), height: hh)
    }

    override func collectReportedElements(prefix: String?, includeGeometry: Bool, into out: inout [IdentifiedElement]) {
        makeReported(
            identifier: reportedIdentifier, label: reportedLabel,
            view: bodyView, in: self, prefix: prefix, includeGeometry: includeGeometry, into: &out)
    }
}

// MARK: - 5. IOSNoticeCell (FeedNotice & Hidden)

@MainActor
final class IOSNoticeCell: IOSFeedCell {
    override var cellKind: IOSFeedCellKind { .notice }
    private let label = UILabel()
    private var notice: FeedNotice?

    override init(frame: CGRect) {
        super.init(frame: frame)
        label.numberOfLines = 0
        label.textAlignment = .center
        bodyView.addSubview(label)
    }

    override func prepareForReuse() {
        super.prepareForReuse()
        notice = nil
        label.text = nil
    }

    func configure(notice: FeedNotice?, theme: IOSFeedTheme) {
        currentTheme = theme
        self.notice = notice
        label.font = theme.detailFont
        label.textColor = theme.inkMutedColor
        label.text = notice?.text
        bodyView.isAccessibilityElement = notice != nil
        bodyView.accessibilityIdentifier = notice?.id
        bodyView.accessibilityLabel = notice?.text
        bodyView.accessibilityValue = notice?.value
        setNeedsLayout()
    }

    override func preferredBodyHeight(forWidth width: CGFloat) -> CGFloat {
        guard notice != nil else { return 0 }
        let sz = label.sizeThatFits(CGSize(width: width, height: .greatestFiniteMagnitude))
        return ceil(sz.height) + 36
    }

    override func layoutBody(width: CGFloat) {
        guard notice != nil else {
            label.frame = .zero
            return
        }
        let sz = label.sizeThatFits(CGSize(width: width, height: .greatestFiniteMagnitude))
        label.frame = CGRect(x: 0, y: 18, width: width, height: ceil(sz.height))
    }

    override func collectReportedElements(prefix: String?, includeGeometry: Bool, into out: inout [IdentifiedElement]) {
        guard let notice else { return }
        makeReported(
            identifier: notice.id, label: notice.text, value: notice.value,
            view: bodyView, in: self, prefix: prefix, includeGeometry: includeGeometry, into: &out)
    }
}

// MARK: - Working dot and the activity row

extension UIFont {
    /// The same face with digits of one width, so a time counting up does
    /// not shift the words beside it.
    var monospacedDigits: UIFont {
        UIFont(
            descriptor: fontDescriptor.addingAttributes([
                .featureSettings: [[
                    UIFontDescriptor.FeatureKey.type: kNumberSpacingType,
                    UIFontDescriptor.FeatureKey.selector: kMonospacedNumbersSelector,
                ]],
            ]), size: 0)
    }
}

/// The dot that says something is running: an ink dot whose opacity eases
/// between full and a third, in Core Animation, so it costs the main thread
/// nothing between frames. Drawn still in front of a camera; it fades and does
/// not move, so it goes on for a reader who asked for less motion. The Mac's
/// feed draws the same dot.
@MainActor
final class IOSWorkingDotView: UIView {
    static let side: CGFloat = 6

    /// How far below the top of a line of `font` the middle of its
    /// lowercase stands: its baseline, less half its x-height.
    static func lowercaseMiddle(of font: UIFont) -> CGFloat {
        (font.ascender - font.xHeight / 2).rounded()
    }
    private let dot = CALayer()

    override init(frame: CGRect) {
        super.init(frame: frame)
        isUserInteractionEnabled = false
        isAccessibilityElement = false
        dot.cornerRadius = Self.side / 2
        layer.addSublayer(dot)
        // The system takes a backgrounded app's animations off its layers.
        NotificationCenter.default.addObserver(
            self, selector: #selector(resume), name: UIApplication.willEnterForegroundNotification, object: nil)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not drawn from a nib") }

    private var pulsing = false

    func show(ink: UIColor, still: Bool) {
        dot.backgroundColor = ink.resolvedColor(with: traitCollection).cgColor
        pulsing = !still
        resume()
    }

    func stop() {
        pulsing = false
        dot.removeAnimation(forKey: "pulse")
    }

    @objc private func resume() {
        guard pulsing else {
            dot.removeAnimation(forKey: "pulse")
            return
        }
        guard dot.animation(forKey: "pulse") == nil else { return }
        let pulse = CABasicAnimation(keyPath: "opacity")
        pulse.fromValue = 1.0
        pulse.toValue = 0.35
        pulse.duration = 0.85
        pulse.autoreverses = true
        pulse.repeatCount = .infinity
        pulse.timingFunction = CAMediaTimingFunction(name: .easeInEaseOut)
        dot.add(pulse, forKey: "pulse")
    }

    override func didMoveToWindow() {
        super.didMoveToWindow()
        if window != nil { resume() }
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        dot.frame = CGRect(
            x: (bounds.width - Self.side) / 2, y: (bounds.height - Self.side) / 2,
            width: Self.side, height: Self.side)
        CATransaction.commit()
    }
}

/// The feed's last word on the agent itself. While it works and is not
/// running a step of its own: "Thinking", "Working  12s", "2 background
/// jobs running", beside the working dot in the glyph column the rows above
/// keep (a running step pulses on its own row instead). Once it failed: why,
/// beside a failure mark, since the composer under a stopped agent is the
/// ordinary one and says nothing of it.
final class IOSActivityCell: IOSFeedCell {
    override var cellKind: IOSFeedCellKind { .activity }
    private let dotView = IOSWorkingDotView()
    private let markView = UIImageView()
    private let label = UILabel()
    private var shown: (activity: Activity, subagents: GroupState?)?
    /// A photographed screen's moment; nil counts on this device's clock.
    private var clock: Date?
    private var ended: String?
    private var ticking: Task<Void, Never>?

    override init(frame: CGRect) {
        super.init(frame: frame)
        label.numberOfLines = 0
        markView.contentMode = .center
        bodyView.addSubview(dotView)
        bodyView.addSubview(markView)
        bodyView.addSubview(label)
        bodyView.isAccessibilityElement = true
    }

    deinit { ticking?.cancel() }

    override func prepareForReuse() {
        super.prepareForReuse()
        ticking?.cancel()
        ticking = nil
        shown = nil
        ended = nil
        dotView.stop()
        label.attributedText = nil
    }

    func configure(
        activity: Activity?, ended: String?, subagents: GroupState?, still: Bool, at clock: Date? = nil,
        theme: IOSFeedTheme
    ) {
        currentTheme = theme
        self.clock = clock
        ticking?.cancel()
        ticking = nil
        markView.isHidden = true
        guard let activity else {
            shown = nil
            dotView.stop()
            dotView.isHidden = true
            self.ended = ended
            if let ended {
                markView.isHidden = false
                markView.image = glyphImage(.circleAlert, pointSize: 11)
                markView.tintColor = theme.removedColor
                label.attributedText = NSAttributedString(string: ended, attributes: [
                    .font: theme.detailFont, .foregroundColor: theme.inkMutedColor,
                ])
                bodyView.accessibilityIdentifier = "chat.exited"
                bodyView.accessibilityLabel = ended
            } else {
                label.attributedText = nil
            }
            setNeedsLayout()
            return
        }
        shown = (activity, subagents)
        self.ended = nil
        bodyView.accessibilityIdentifier = "chat.activity"
        dotView.isHidden = false
        dotView.show(ink: theme.inkMutedColor, still: still)
        refresh()
        // The time counts up while the row stands; a still frame keeps the
        // time it was drawn with.
        if !still {
            ticking = Task { @MainActor [weak self] in
                while !Task.isCancelled {
                    try? await Task.sleep(for: .seconds(1))
                    guard !Task.isCancelled, let self else { break }
                    self.refresh()
                }
            }
        }
    }

    private func refresh() {
        guard let shown else { return }
        let theme = currentTheme
        let parts = ChatWords.activityRow(shown.activity, at: clock ?? Date(), subagents: shown.subagents)
        let out = NSMutableAttributedString(string: parts.words, attributes: [
            .font: theme.detailFont, .foregroundColor: theme.inkMutedColor,
        ])
        if let subject = parts.subject {
            out.append(NSAttributedString(string: "  \(subject)", attributes: [
                .font: theme.monoSmallFont, .foregroundColor: theme.inkMutedColor,
            ]))
        }
        if let time = parts.time {
            out.append(NSAttributedString(string: "  \(time)", attributes: [
                .font: theme.captionFont.monospacedDigits, .foregroundColor: theme.inkFaintColor,
            ]))
        }
        label.attributedText = out
        bodyView.accessibilityLabel = [parts.words, parts.subject, parts.time].compactMap { $0 }.joined(separator: ", ")
        setNeedsLayout()
    }

    override func preferredBodyHeight(forWidth width: CGFloat) -> CGFloat {
        guard shown != nil || ended != nil else { return 0 }
        let text = label.sizeThatFits(CGSize(width: max(1, width - RowGrid.text), height: .greatestFiniteMagnitude))
        return max(RowGrid.cell, ceil(text.height) + 8)
    }

    override func layoutBody(width: CGFloat) {
        let textW = max(1, width - RowGrid.text)
        let h = ceil(label.sizeThatFits(CGSize(width: textW, height: .greatestFiniteMagnitude)).height)
        label.frame = CGRect(x: RowGrid.text, y: max(0, (RowGrid.cell - h) / 2), width: textW, height: h)
        // On the middle of the first line's lowercase, where the eye reads
        // the words' middle, at any text size.
        let middle = label.frame.minY + IOSWorkingDotView.lowercaseMiddle(of: currentTheme.detailFont)
        dotView.frame = CGRect(x: 0, y: middle - RowGrid.cell / 2, width: RowGrid.cell, height: RowGrid.cell)
        markView.frame = dotView.frame
    }

    override func collectReportedElements(prefix: String?, includeGeometry: Bool, into out: inout [IdentifiedElement]) {
        guard shown != nil || ended != nil else { return }
        makeReported(
            identifier: shown != nil ? "chat.activity" : "chat.exited",
            label: bodyView.accessibilityLabel ?? "", value: nil,
            view: bodyView, in: self, prefix: prefix, includeGeometry: includeGeometry, into: &out)
    }
}

// MARK: - 6. IOSGridCell & IOSGridLineView (All Steps, Tools, Commands, Edits, Subagents, Asks)

private struct IOSGridLineSpec {
    enum SubjectFace { case mono, path, text }
    enum DetailFace { case mono, text }

    var kind: String
    var glyph: AmuxIcon
    var accented = false
    var failed = false
    var unresolvedFailure = false
    var rail: RailJoin
    var verb = ""
    var quiet = false
    var subject = ""
    var subjectFace: SubjectFace = .mono
    /// The file the subject names, which a tap on it opens: on the whole
    /// line where the line does nothing else.
    var file: FileLink?
    var meta = RowMeta()
    var headTruncation = false
    var note: String?
    var spokenNote: String?
    var quote: String?
    var tail: StepTail?
    var detail: String?
    var detailFace: DetailFace = .mono
    var detailLines: Int?
    var opens = false
    var open = false
    var pushes = false
    var value: String?
    var toggle: (() -> Void)?
    /// The step running now: the glyph gives way to the working dot, the
    /// subject reads in full ink and the time counts up where the meta was.
    var live: Activity?
    /// The moment `live`'s time is read at when photographed; nil counts
    /// on this device's clock.
    var clock: Date?
    /// An agent this row started is at work, or the agent is at work on
    /// this row with no step to time: the glyph gives way to the working
    /// dot, and no time counts.
    var working = false
    /// Whether the working dot holds still: in front of a camera.
    var still = false
}

/// One native UIKit grid line: its headline (glyph, `RowLine` header, note and
/// quote) on the vertical rail, and under it what the row opens to: a
/// command's tail, a detail, or a view of the row's own. The headline is the
/// button and what names the row; the rest is read, and pressed, on its own.
@MainActor
private final class IOSGridLineView: UIView {
    let headline = IOSRowHeadline()
    private let railView = UIView()
    private let glyphView = UIImageView()
    private let verbLabel = UILabel()
    private let subjectLabel = UILabel()
    private let metaLabel = UILabel()
    private let chevronView = UIImageView()

    private var noteLabel: UILabel?
    private var quoteLabel: UILabel?
    private var tailTrimLabel: UILabel?
    private var tailEarlierLabel: UILabel?
    private var tailTextView: IOSSelectableTextView?
    private var detailLabel: UILabel?
    private var detailTextView: IOSSelectableTextView?
    private var belowView: UIView?
    private var belowHeight: ((CGFloat) -> CGFloat)?

    private var spec: IOSGridLineSpec?
    private var theme: IOSFeedTheme = IOSFeedTheme.of(design: .app, dynamicTypeSize: .large)
    private var workingDot: IOSWorkingDotView?
    private var ticking: Task<Void, Never>?
    private var idealVerbW: CGFloat = 0
    private var idealSubjectW: CGFloat = 0
    private var idealMetaW: CGFloat = 0

    override init(frame: CGRect) {
        super.init(frame: frame)
        backgroundColor = .clear
        glyphView.contentMode = .center
        chevronView.contentMode = .center
        verbLabel.numberOfLines = 1
        verbLabel.lineBreakMode = .byTruncatingTail
        subjectLabel.numberOfLines = 1
        metaLabel.numberOfLines = 1
        metaLabel.lineBreakMode = .byTruncatingTail
        addSubview(railView)
        addSubview(headline)
        for part in [glyphView, verbLabel, subjectLabel, metaLabel, chevronView] { headline.addSubview(part) }
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not drawn from a nib") }

    func prepareForReuse() {
        spec = nil
        ticking?.cancel()
        ticking = nil
        workingDot?.stop()
        workingDot?.isHidden = true
        glyphView.isHidden = false
        noteLabel?.isHidden = true
        quoteLabel?.isHidden = true
        tailTrimLabel?.isHidden = true
        tailEarlierLabel?.isHidden = true
        tailTextView?.isHidden = true
        detailLabel?.isHidden = true
        detailTextView?.isHidden = true
        if let below = belowView {
            if let prose = below as? IOSProseBlockListView { prose.prepareForReuse() }
            below.removeFromSuperview()
            belowView = nil
            belowHeight = nil
        }
    }

    func configure(
        _ spec: IOSGridLineSpec,
        theme: IOSFeedTheme,
        below: (view: UIView, height: (CGFloat) -> CGFloat)? = nil
    ) {
        prepareForReuse()
        var spec = spec
        if let live = spec.live { spec.meta = Self.elapsed(live, at: spec.clock) }
        self.spec = spec
        self.theme = theme

        railView.backgroundColor = theme.hairlineColor
        railView.isHidden = !spec.rail.continues

        let glyphTint: UIColor = if spec.unresolvedFailure || spec.failed {
            theme.removedColor
        } else if spec.accented {
            theme.accentColor
        } else {
            theme.inkFaintColor
        }
        glyphView.image = glyphImage(spec.unresolvedFailure ? .x : spec.glyph, pointSize: 11)
        glyphView.tintColor = glyphTint
        if spec.live != nil || spec.working {
            let dot = workingDot ?? {
                let made = IOSWorkingDotView()
                headline.addSubview(made)
                workingDot = made
                return made
            }()
            glyphView.isHidden = true
            dot.isHidden = false
            dot.show(ink: theme.inkMutedColor, still: spec.still)
        }

        let isAcc = theme.isAccessibilitySize

        verbLabel.font = theme.detailFont
        verbLabel.textColor = spec.unresolvedFailure ? theme.removedColor : (spec.quiet ? theme.inkMutedColor : theme.inkColor)
        verbLabel.numberOfLines = isAcc ? 0 : 1
        verbLabel.text = spec.verb
        verbLabel.isHidden = spec.verb.isEmpty
        idealVerbW = spec.verb.isEmpty ? 0 : ceil(verbLabel.sizeThatFits(CGSize(width: CGFloat.greatestFiniteMagnitude, height: 40)).width)

        subjectLabel.font = spec.subjectFace == .text ? theme.detailFont : theme.monoSmallFont
        subjectLabel.textColor = spec.subjectFace == .path || spec.live != nil ? theme.inkColor : theme.inkMutedColor
        subjectLabel.numberOfLines = isAcc ? 2 : 1
        subjectLabel.lineBreakMode = (spec.subjectFace == .text || !spec.headTruncation) ? .byTruncatingTail : .byTruncatingHead
        if spec.file != nil {
            subjectLabel.attributedText = NSAttributedString(string: spec.subject, attributes: [
                .underlineStyle: NSUnderlineStyle([.single, .patternDot]).rawValue,
                .underlineColor: theme.inkFaintColor,
            ])
        } else {
            subjectLabel.attributedText = nil
            subjectLabel.text = spec.subject
        }
        subjectLabel.isHidden = spec.subject.isEmpty
        idealSubjectW = spec.subject.isEmpty ? 0 : ceil(subjectLabel.sizeThatFits(CGSize(width: CGFloat.greatestFiniteMagnitude, height: 40)).width)

        metaLabel.font = theme.captionFont
        metaLabel.numberOfLines = isAcc ? 0 : 1
        if spec.meta.isEmpty {
            metaLabel.attributedText = nil
            metaLabel.isHidden = true
            idealMetaW = 0
        } else {
            metaLabel.attributedText = theme.metaAttributed(spec.meta)
            metaLabel.isHidden = false
            idealMetaW = ceil(metaLabel.sizeThatFits(CGSize(width: CGFloat.greatestFiniteMagnitude, height: 40)).width)
        }

        chevronView.isHidden = !spec.opens
        if spec.opens {
            let name: AmuxIcon = spec.pushes ? .chevronRight : (spec.open ? .chevronUp : .chevronDown)
            chevronView.image = glyphImage(name, pointSize: 10)
            chevronView.tintColor = theme.inkFaintColor
        }

        if let note = spec.note {
            let lbl = noteLabel ?? {
                let l = makeUILabel(font: theme.monoSmallFont, color: theme.inkFaintColor, lines: 1)
                headline.addSubview(l)
                noteLabel = l
                return l
            }()
            lbl.font = theme.monoSmallFont
            lbl.textColor = theme.inkFaintColor
            lbl.text = note
            lbl.isHidden = false
        }

        if let quote = spec.quote {
            let lbl = quoteLabel ?? {
                let l = makeUILabel(font: theme.detailFont, color: theme.inkMutedColor, lines: 2)
                headline.addSubview(l)
                quoteLabel = l
                return l
            }()
            lbl.font = theme.detailFont
            lbl.textColor = theme.inkMutedColor
            lbl.text = "“\(quote)”"
            lbl.isHidden = false
        }

        if let tail = spec.tail {
            if tail.trimmed {
                let l = tailTrimLabel ?? {
                    let v = makeUILabel(font: theme.monoSmallFont, color: theme.inkFaintColor, lines: 1)
                    addSubview(v)
                    tailTrimLabel = v
                    return v
                }()
                l.font = theme.monoSmallFont
                l.textColor = theme.inkFaintColor
                l.text = String(localized: "… earlier output trimmed")
                l.isHidden = false
            }
            if tail.earlier > 0 {
                let l = tailEarlierLabel ?? {
                    let v = makeUILabel(font: theme.monoSmallFont, color: theme.inkFaintColor, lines: 1)
                    addSubview(v)
                    tailEarlierLabel = v
                    return v
                }()
                l.font = theme.monoSmallFont
                l.textColor = theme.inkFaintColor
                l.text = ChatWords.earlierLines(tail.earlier)
                l.isHidden = false
            }
            let tv = tailTextView ?? {
                let v = IOSSelectableTextView()
                addSubview(v)
                tailTextView = v
                return v
            }()
            tv.isHidden = false
            tv.setAttributedText(NSAttributedString(string: tail.lines.joined(separator: "\n"), attributes: [
                .font: theme.monoSmallFont,
                .foregroundColor: spec.failed ? theme.removedColor : theme.inkMutedColor,
            ]))
        }

        if let detail = spec.detail {
            let font = spec.detailFace == .text ? theme.detailFont : theme.monoSmallFont
            let color = spec.detailFace == .text ? theme.inkColor : theme.inkMutedColor
            if let limit = spec.detailLines {
                let l = detailLabel ?? {
                    let v = makeUILabel(font: font, color: color, lines: limit)
                    addSubview(v)
                    detailLabel = v
                    return v
                }()
                l.font = font
                l.textColor = color
                l.numberOfLines = limit
                l.text = detail
                l.isHidden = false
            } else {
                let tv = detailTextView ?? {
                    let v = IOSSelectableTextView()
                    addSubview(v)
                    detailTextView = v
                    return v
                }()
                tv.isHidden = false
                tv.setAttributedText(NSAttributedString(string: detail, attributes: [
                    .font: font,
                    .foregroundColor: color,
                ]))
            }
        }

        if let below {
            belowView = below.view
            belowHeight = below.height
            addSubview(below.view)
        }

        if spec.live != nil && !spec.still {
            ticking = Task { @MainActor [weak self] in
                while !Task.isCancelled {
                    try? await Task.sleep(for: .seconds(1))
                    guard !Task.isCancelled, let self else { break }
                    self.tick()
                }
            }
        }

        headline.onActivate = spec.opens ? { [weak self] in self?.spec?.toggle?() }
            : spec.file != nil ? { [weak self] in self?.openFile() } : nil
        headline.onTouch = spec.opens && spec.file != nil ? { [weak self] at in self?.touched(at: at) } : nil
        headline.accessibilityIdentifier = "chat.row.\(spec.kind)"
        headline.accessibilityLabel = [spec.verb, spec.subject, spec.spokenNote ?? "", spec.meta.string, spec.quote ?? ""]
            .filter { !$0.isEmpty }.joined(separator: ", ")
        headline.accessibilityValue = spec.value ?? (spec.opens ? (spec.open ? "open" : "folded") : nil)
        headline.accessibilityTraits = spec.opens || spec.file != nil ? .button : .staticText
        headline.accessibilityCustomActions = spec.opens && spec.file != nil
            ? [UIAccessibilityCustomAction(name: String(localized: "Open File")) { [weak self] _ in
                self?.openFile() ?? false
            }]
            : nil
        // Read from the top down, whichever of them was made first.
        let contents: [UIView?] = [tailTrimLabel, tailEarlierLabel, tailTextView, detailLabel, detailTextView, belowView]
        accessibilityElements = [headline] + contents.compactMap { $0 }.filter { !$0.isHidden }
    }

    @discardableResult
    private func openFile() -> Bool {
        guard let file = spec?.file, let opening = fileOpening else { return false }
        opening.open(file: file)
        return true
    }

    /// How long the running step has run, where the row's meta stands.
    private static func elapsed(_ live: Activity, at clock: Date?) -> RowMeta {
        let ms = ChatWords.elapsedMs(live, at: clock ?? Date())
        return RowMeta(ChatWords.duration(ms / 1_000 * 1_000))
    }

    /// The running step's time, a second on: only the meta moves.
    private func tick() {
        guard var spec, let live = spec.live else { return }
        spec.meta = Self.elapsed(live, at: spec.clock)
        self.spec = spec
        metaLabel.attributedText = theme.metaAttributed(spec.meta)
        metaLabel.isHidden = false
        idealMetaW = ceil(metaLabel.sizeThatFits(CGSize(width: CGFloat.greatestFiniteMagnitude, height: 40)).width)
        setNeedsLayout()
    }

    /// A line that opens and names a file does what the touch was on: the
    /// file's name, or the rest of the line.
    private func touched(at point: CGPoint) {
        if subjectLabel.frame.insetBy(dx: -6, dy: -14).contains(point) {
            openFile()
        } else {
            spec?.toggle?()
        }
    }

    private func headerHeight(forTextWidth textW: CGFloat) -> CGFloat {
        guard let spec else { return RowGrid.cell }
        let lineW = spec.opens ? max(1, textW - 20) : textW
        if theme.isAccessibilitySize {
            var h: CGFloat = 0
            var count = 0
            if !verbLabel.isHidden {
                h += ceil(verbLabel.sizeThatFits(CGSize(width: lineW, height: .greatestFiniteMagnitude)).height)
                count += 1
            }
            if !subjectLabel.isHidden {
                h += ceil(subjectLabel.sizeThatFits(CGSize(width: lineW, height: .greatestFiniteMagnitude)).height)
                count += 1
            }
            if !metaLabel.isHidden {
                h += ceil(metaLabel.sizeThatFits(CGSize(width: lineW, height: .greatestFiniteMagnitude)).height)
                count += 1
            }
            if count > 1 { h += CGFloat(count - 1) * 2 }
            return max(RowGrid.cell, h)
        }
        let maxLine = max(
            verbLabel.isHidden ? 0 : ceil(theme.detailFont.lineHeight),
            subjectLabel.isHidden ? 0 : ceil(subjectLabel.font.lineHeight),
            metaLabel.isHidden ? 0 : ceil(theme.captionFont.lineHeight))
        return max(RowGrid.cell, maxLine)
    }

    func preferredHeight(forWidth width: CGFloat) -> CGFloat {
        guard let spec else { return 0 }
        let textW = max(1, width - RowGrid.text)
        var y = headerHeight(forTextWidth: textW)
        if let l = noteLabel, !l.isHidden {
            y += 3 + ceil(theme.monoSmallFont.lineHeight)
        }
        if let l = quoteLabel, !l.isHidden {
            y += 3 + ceil(l.sizeThatFits(CGSize(width: textW, height: .greatestFiniteMagnitude)).height)
        }
        if let tv = tailTextView, !tv.isHidden {
            y += 3
            if let l = tailTrimLabel, !l.isHidden { y += ceil(theme.monoSmallFont.lineHeight) + 1 }
            if let l = tailEarlierLabel, !l.isHidden { y += ceil(theme.monoSmallFont.lineHeight) + 1 }
            y += tv.measureHeight(forWidth: textW)
        }
        if let l = detailLabel, !l.isHidden {
            y += 3 + ceil(l.sizeThatFits(CGSize(width: textW, height: .greatestFiniteMagnitude)).height)
        } else if let tv = detailTextView, !tv.isHidden {
            y += 3 + tv.measureHeight(forWidth: textW)
        }
        if let bh = belowHeight {
            y += 3 + bh(textW)
        }
        if spec.opens {
            // Reclaiming thumb target leaves visual height equal to max(y, 44 - 2*reach = 20)
            y = max(y, 20)
        }
        return y + (spec.rail.continues ? RowGrid.inRun : RowGrid.afterRun)
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        guard let spec else { return }
        let w = bounds.width
        let h = bounds.height
        let textW = max(1, w - RowGrid.text)

        if !railView.isHidden {
            let x = RowGrid.cell / 2 - theme.hairlineHeight / 2
            railView.frame = CGRect(x: x, y: RowGrid.cell - 2, width: theme.hairlineHeight, height: max(0, h - (RowGrid.cell - 2)))
        }
        glyphView.frame = CGRect(x: 0, y: 0, width: RowGrid.cell, height: RowGrid.cell)

        let lineW = spec.opens ? max(1, textW - 20) : textW
        let hh = headerHeight(forTextWidth: textW)
        if theme.isAccessibilitySize {
            var cy: CGFloat = 0
            if !verbLabel.isHidden {
                let vh = ceil(verbLabel.sizeThatFits(CGSize(width: lineW, height: .greatestFiniteMagnitude)).height)
                verbLabel.frame = CGRect(x: RowGrid.text, y: cy, width: lineW, height: vh)
                cy += vh + 2
            }
            if !subjectLabel.isHidden {
                let sh = ceil(subjectLabel.sizeThatFits(CGSize(width: lineW, height: .greatestFiniteMagnitude)).height)
                subjectLabel.frame = CGRect(x: RowGrid.text, y: cy, width: lineW, height: sh)
                cy += sh + 2
            }
            if !metaLabel.isHidden {
                let mh = ceil(metaLabel.sizeThatFits(CGSize(width: lineW, height: .greatestFiniteMagnitude)).height)
                metaLabel.frame = CGRect(x: RowGrid.text, y: cy, width: lineW, height: mh)
            }
        } else {
            // Exact RowLine.split allocation on a single baseline.
            let spacing: CGFloat = 7
            let gap: CGFloat = 16
            let trailing: CGFloat = spec.opens ? 0 : RowLine.clearance
            let hasVerb = !verbLabel.isHidden
            let hasSub = !subjectLabel.isHidden
            let hasMeta = !metaLabel.isHidden

            var verbW = idealVerbW
            var subW = idealSubjectW
            var metaW = idealMetaW
            let lead = hasSub ? (hasVerb ? idealVerbW + spacing : 0) : 0
            if hasSub && hasMeta {
                let share = RowLine.split(content: max(0, lineW - lead - gap), subject: idealSubjectW, meta: idealMetaW)
                subW = share.subject
                metaW = share.meta
            } else if !hasSub && hasVerb && hasMeta {
                let share = RowLine.split(content: max(0, lineW - gap), subject: idealVerbW, meta: idealMetaW)
                verbW = share.subject
                metaW = share.meta
            } else if hasSub {
                subW = min(idealSubjectW, max(0, lineW - lead - trailing))
            } else if hasVerb {
                verbW = min(idealVerbW, max(0, lineW - trailing))
            } else if hasMeta {
                metaW = min(idealMetaW, max(0, lineW - gap))
            }
            if hasSub && hasVerb {
                verbW = min(idealVerbW, max(0, lineW - trailing))
            }

            var x = RowGrid.text
            if hasVerb {
                let vh = ceil(verbLabel.font.lineHeight)
                verbLabel.frame = CGRect(x: x, y: (hh - vh) / 2, width: verbW, height: vh)
                x += verbW + spacing
            }
            if hasSub {
                let sh = ceil(subjectLabel.font.lineHeight)
                subjectLabel.frame = CGRect(x: x, y: (hh - sh) / 2, width: subW, height: sh)
            }
            if hasMeta {
                let mh = ceil(metaLabel.font.lineHeight)
                metaLabel.frame = CGRect(x: RowGrid.text + lineW - metaW, y: (hh - mh) / 2, width: metaW, height: mh)
            }
        }

        if spec.opens {
            chevronView.frame = CGRect(x: w - 12, y: (hh - 12) / 2, width: 12, height: 12)
        }
        // The dot on the middle of the first line's lowercase, where the
        // eye reads the words' middle, at any text size.
        if let dot = workingDot {
            let first = !verbLabel.isHidden ? verbLabel : subjectLabel
            let middle = first.isHidden || first.font == nil
                ? RowGrid.cell / 2 : first.frame.minY + IOSWorkingDotView.lowercaseMiddle(of: first.font)
            dot.frame = CGRect(x: 0, y: middle - RowGrid.cell / 2, width: RowGrid.cell, height: RowGrid.cell)
        }

        var y = hh
        if let l = noteLabel, !l.isHidden {
            y += 3
            let nh = ceil(theme.monoSmallFont.lineHeight)
            l.frame = CGRect(x: RowGrid.text, y: y, width: textW, height: nh)
            y += nh
        }
        if let l = quoteLabel, !l.isHidden {
            y += 3
            let qh = ceil(l.sizeThatFits(CGSize(width: textW, height: .greatestFiniteMagnitude)).height)
            l.frame = CGRect(x: RowGrid.text, y: y, width: textW, height: qh)
            y += qh
        }
        headline.frame = CGRect(x: 0, y: 0, width: w, height: y)
        if let tv = tailTextView, !tv.isHidden {
            y += 3
            if let l = tailTrimLabel, !l.isHidden {
                let th = ceil(theme.monoSmallFont.lineHeight)
                l.frame = CGRect(x: RowGrid.text, y: y, width: textW, height: th)
                y += th + 1
            }
            if let l = tailEarlierLabel, !l.isHidden {
                let eh = ceil(theme.monoSmallFont.lineHeight)
                l.frame = CGRect(x: RowGrid.text, y: y, width: textW, height: eh)
                y += eh + 1
            }
            let th = tv.measureHeight(forWidth: textW)
            tv.frame = CGRect(x: RowGrid.text, y: y, width: textW, height: th)
            y += th
        }
        if let l = detailLabel, !l.isHidden {
            y += 3
            let dh = ceil(l.sizeThatFits(CGSize(width: textW, height: .greatestFiniteMagnitude)).height)
            l.frame = CGRect(x: RowGrid.text, y: y, width: textW, height: dh)
            y += dh
        } else if let tv = detailTextView, !tv.isHidden {
            y += 3
            let dh = tv.measureHeight(forWidth: textW)
            tv.frame = CGRect(x: RowGrid.text, y: y, width: textW, height: dh)
            y += dh
        }
        if let below = belowView, let bh = belowHeight {
            y += 3
            let hBelow = bh(textW)
            below.frame = CGRect(x: RowGrid.text, y: y, width: textW, height: hBelow)
        }
    }

    func collectReported(in cell: UICollectionViewCell, prefix: String?, includeGeometry: Bool, into out: inout [IdentifiedElement]) {
        guard let spec else { return }
        makeReported(
            identifier: "chat.row.\(spec.kind)",
            label: headline.accessibilityLabel,
            value: headline.accessibilityValue,
            view: headline,
            in: cell,
            prefix: prefix,
            includeGeometry: includeGeometry,
            rect: headline.target,
            into: &out)
        if !metaLabel.isHidden {
            makeReported(
                identifier: "chat.row.meta.volatile",
                view: metaLabel,
                in: cell,
                prefix: prefix,
                includeGeometry: includeGeometry,
                into: &out)
        }
        if let pictures = belowView as? IOSPicturesView {
            for picture in pictures.pictures {
                makeReported(
                    identifier: "chat.attachment", label: ChatWords.chip(.image(picture.blob)),
                    view: picture, in: cell, prefix: prefix, includeGeometry: includeGeometry, into: &out)
            }
        } else if let chip = belowView as? IOSSelectableTextView {
            for attachment in chip.attachmentFrames() {
                makeReported(
                    identifier: "chat.attachment", label: ChatWords.chip(attachment.view), view: chip, in: cell,
                    prefix: prefix, includeGeometry: includeGeometry, rect: attachment.frame, into: &out)
            }
        }
    }
}

/// Native card for resolved ask questions & answers under an ask grid line.
@MainActor
private final class IOSAnswerCardView: UIView {
    private var dividers: [UIView] = []
    private var blocks: [(question: UILabel, answer: UILabel, note: UILabel?)] = []
    private var replyLabel: UILabel?
    private var theme: IOSFeedTheme = IOSFeedTheme.of(design: .app, dynamicTypeSize: .large)

    override init(frame: CGRect) {
        super.init(frame: frame)
        layer.cornerCurve = .continuous
        layer.borderWidth = 1
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not drawn from a nib") }

    func configure(pairs: [(QuestionView, AnswerView)], reply: String?, theme: IOSFeedTheme) {
        self.theme = theme
        backgroundColor = theme.raisedColor
        layer.cornerRadius = theme.controlRadius + 2
        layer.borderColor = theme.hairlineColor.cgColor

        for (i, pair) in pairs.enumerated() {
            if i > 0 {
                let div = UIView()
                div.backgroundColor = theme.hairlineColor
                addSubview(div)
                dividers.append(div)
            }
            let qRuns = pairs.count == 1 || pair.0.header.isEmpty ? pair.0.questionRuns : pair.0.headerRuns
            let qLbl = UILabel()
            qLbl.numberOfLines = 0
            qLbl.attributedText = NativeText.inline(
                qRuns, font: theme.detailFont, ink: theme.inkMutedColor,
                theme: theme.mutedProseTheme, paragraphStyle: NSParagraphStyle(), files: false)
            addSubview(qLbl)

            let aLbl = UILabel()
            aLbl.numberOfLines = 0
            if pair.1.hidden || pair.1.picked.count + (pair.1.other == nil ? 0 : 1) < 2 {
                if pair.1.picked.isEmpty {
                    aLbl.font = pair.1.hidden ? theme.bodyBoldFont : theme.detailItalicFont
                    aLbl.textColor = theme.inkColor
                    aLbl.text = ChatWords.answer(pair.1)
                } else {
                    aLbl.attributedText = NativeText.inline(
                        pair.1.pickedRuns[0], font: theme.bodyBoldFont, ink: theme.inkColor,
                        theme: theme.proseTheme, paragraphStyle: NSParagraphStyle(), files: false)
                }
            } else {
                var parts = pair.1.picked
                if let other = pair.1.other { parts.append("“\(other)”") }
                aLbl.font = theme.detailFont
                aLbl.textColor = theme.inkColor
                aLbl.text = parts.joined(separator: "  ·  ")
            }
            addSubview(aLbl)

            var nLbl: UILabel?
            if let note = pair.1.note, !note.isEmpty {
                let l = makeUILabel(font: theme.detailFont, color: theme.inkMutedColor, lines: 0)
                l.text = String(localized: "Note: \(ChatWords.firstLine(note))")
                addSubview(l)
                nLbl = l
            }
            blocks.append((qLbl, aLbl, nLbl))
        }

        if let reply {
            let l = makeUILabel(font: theme.detailFont, color: theme.inkMutedColor, lines: 0)
            l.text = String(localized: "Replied: \(ChatWords.firstLine(reply))")
            addSubview(l)
            replyLabel = l
        }
    }

    func preferredHeight(forWidth width: CGFloat) -> CGFloat {
        let innerW = max(1, width - 24)
        var y: CGFloat = 10
        for (i, b) in blocks.enumerated() {
            if i > 0 { y += 8 + theme.hairlineHeight + 8 }
            y += ceil(b.question.sizeThatFits(CGSize(width: innerW, height: .greatestFiniteMagnitude)).height) + 3
            y += ceil(b.answer.sizeThatFits(CGSize(width: innerW, height: .greatestFiniteMagnitude)).height)
            if let n = b.note {
                y += 3 + ceil(n.sizeThatFits(CGSize(width: innerW, height: .greatestFiniteMagnitude)).height)
            }
        }
        if let r = replyLabel {
            if !blocks.isEmpty { y += 8 }
            y += ceil(r.sizeThatFits(CGSize(width: innerW, height: .greatestFiniteMagnitude)).height)
        }
        return y + 10
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        layer.borderColor = theme.hairlineColor.cgColor
        let innerW = max(1, bounds.width - 24)
        var y: CGFloat = 10
        for (i, b) in blocks.enumerated() {
            if i > 0 {
                y += 8
                dividers[i - 1].frame = CGRect(x: 12, y: y, width: innerW, height: theme.hairlineHeight)
                y += theme.hairlineHeight + 8
            }
            let qh = ceil(b.question.sizeThatFits(CGSize(width: innerW, height: .greatestFiniteMagnitude)).height)
            b.question.frame = CGRect(x: 12, y: y, width: innerW, height: qh)
            y += qh + 3
            let ah = ceil(b.answer.sizeThatFits(CGSize(width: innerW, height: .greatestFiniteMagnitude)).height)
            b.answer.frame = CGRect(x: 12, y: y, width: innerW, height: ah)
            y += ah
            if let n = b.note {
                y += 3
                let nh = ceil(n.sizeThatFits(CGSize(width: innerW, height: .greatestFiniteMagnitude)).height)
                n.frame = CGRect(x: 12, y: y, width: innerW, height: nh)
                y += nh
            }
        }
        if let r = replyLabel {
            if !blocks.isEmpty { y += 8 }
            let rh = ceil(r.sizeThatFits(CGSize(width: innerW, height: .greatestFiniteMagnitude)).height)
            r.frame = CGRect(x: 12, y: y, width: innerW, height: rh)
        }
    }
}

/// Native rounded container for inline plan body markdown.
@MainActor
private final class IOSPlanWellView: UIView {
    private let prose = IOSProseBlockListView()

    override init(frame: CGRect) {
        super.init(frame: frame)
        layer.cornerCurve = .continuous
        addSubview(prose)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not drawn from a nib") }

    func configure(title: String?, body: Markdown, writing: Bool, highlighting: CodeHighlighting, theme: IOSFeedTheme) {
        backgroundColor = theme.sunkenColor
        layer.cornerRadius = theme.controlRadius
        var allBlocks: [ProseBlock] = []
        if let title {
            allBlocks.append(.heading(level: 1, text: [InlineRun(title)]))
        }
        allBlocks.append(contentsOf: body.blocks)
        prose.configure(blocks: allBlocks, streaming: writing, muted: false, highlighting: highlighting, theme: theme)
    }

    func preferredHeight(forWidth width: CGFloat) -> CGFloat {
        prose.preferredHeight(forWidth: max(1, width - 24)) + 24
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        let innerW = max(1, bounds.width - 24)
        prose.frame = CGRect(x: 12, y: 12, width: innerW, height: prose.preferredHeight(forWidth: innerW))
    }
}

/// Native UIKit cell for all grid-based rows, placement headers, subagent groups,
/// multi-file edits, inline images/plans/questions, and closing words.
@MainActor
final class IOSGridCell: IOSFeedCell {
    override var cellKind: IOSFeedCellKind { .grid }
    private var lines: [IOSGridLineView] = []
    private var activeLineCount = 0
    private var closingView: IOSSelectableTextView?

    private var lastRow: Row?
    private var lastRail: RailJoin?
    private var lastExpanded = false
    private var lastOpened: OpenedAgent?
    private var lastGroupState: GroupState?
    private var lastAttachmentRevision = -1
    private var lastThemeKey: ObjectIdentifier?
    private var lastHighlighting = CodeHighlighting.plain
    private var lastHost = ""
    private var lastLive: Activity?
    private var lastPulsing = false
    private var lastStill = false

    private func still(_ environment: CellEnvironment) -> Bool {
        environment.photographed
    }

    override func prepareForReuse() {
        super.prepareForReuse()
        for i in 0..<activeLineCount {
            lines[i].prepareForReuse()
            lines[i].isHidden = true
        }
        activeLineCount = 0
        closingView?.isHidden = true
        lastRow = nil
    }

    func configure(
        row: Row, model: ChatModel, attachmentRevision: Int,
        environment: CellEnvironment, theme: IOSFeedTheme, live: Activity? = nil, pulsing: Bool = false,
        openAgent: @escaping @MainActor (AgentKey) -> Void
    ) {
        let rail = RailJoin.of(row, next: model.row(below: row.id))
        let expanded = model.isExpanded(row.id)
        let opened = model.opened(by: row)
        let groupState = row.group.flatMap(model.state(of:))
        let themeKey = ObjectIdentifier(theme)

        if lastRow == row && lastRail == rail && lastExpanded == expanded
            && lastOpened == opened && lastGroupState == groupState
            && lastAttachmentRevision == attachmentRevision && lastThemeKey == themeKey
            && lastHighlighting == environment.codeHighlighting && lastHost == environment.chatHost
            && lastLive == live && lastPulsing == pulsing && lastStill == still(environment)
        {
            return
        }
        lastLive = live
        lastPulsing = pulsing
        lastStill = still(environment)
        currentTheme = theme
        lastRow = row
        lastRail = rail
        lastExpanded = expanded
        lastOpened = opened
        lastGroupState = groupState
        lastAttachmentRevision = attachmentRevision
        lastThemeKey = themeKey
        lastHighlighting = environment.codeHighlighting
        lastHost = environment.chatHost

        var entries: [(spec: IOSGridLineSpec, below: (view: UIView, height: (CGFloat) -> CGFloat)?)] = []

        if let group = row.group, row.id == group.first {
            let standing = groupState.map(ChatWords.subagentGroupStanding)
            entries.append((IOSGridLineSpec(
                kind: "subagent-group",
                glyph: standing == .needsYou ? .needsYou : .gitBranch,
                accented: standing == .needsYou,
                failed: standing == .failed,
                rail: group.open ? RailJoin(continues: true) : rail,
                verb: ChatWords.subagentGroup(groupState?.agents ?? UInt32(group.agents.count)),
                meta: groupState.map(RowMeta.group) ?? RowMeta(),
                opens: true,
                open: group.open,
                toggle: { [weak model] in model?.toggleGroup(group) }), nil))
            if group.open {
                appendKind(
                    row: row, model: model, rail: rail, expanded: expanded, unresolvedFailure: false,
                    opened: opened, environment: environment, theme: theme, openAgent: openAgent, into: &entries)
            }
        } else {
            switch row.placement {
            case .own:
                appendKind(
                    row: row, model: model, rail: rail, expanded: expanded, unresolvedFailure: false,
                    opened: opened, environment: environment, theme: theme, openAgent: openAgent, into: &entries)
            case .kept:
                appendKind(
                    row: row, model: model, rail: rail, expanded: expanded, unresolvedFailure: true,
                    opened: opened, environment: environment, theme: theme, openAgent: openAgent, into: &entries)
            case .under(let counts, let clauses, let open):
                let words = Self.runWords(row: row, counts: counts, clauses: clauses)
                entries.append((IOSGridLineSpec(
                    kind: "run", glyph: .layers, rail: RailJoin(continues: true),
                    verb: words, quiet: true, opens: true, open: open,
                    toggle: { [weak model] in if let run = row.run { model?.toggleRun(run) } }), nil))
                appendKind(
                    row: row, model: model, rail: rail, expanded: expanded, unresolvedFailure: false,
                    opened: opened, environment: environment, theme: theme, openAgent: openAgent, into: &entries)
            case .folded(let counts, let clauses, let kept):
                let words = Self.runWords(row: row, counts: counts, clauses: clauses)
                entries.append((IOSGridLineSpec(
                    kind: "run", glyph: .layers, rail: kept ? RailJoin(continues: true) : rail,
                    verb: words, quiet: true, opens: true, open: false,
                    toggle: { [weak model] in if let run = row.run { model?.toggleRun(run) } }), nil))
                if kept {
                    appendKind(
                        row: row, model: model, rail: rail, expanded: expanded, unresolvedFailure: true,
                        opened: opened, environment: environment, theme: theme, openAgent: openAgent, into: &entries)
                }
            }
        }

        // The running step's own line, not a group's or a run's head over
        // it, pulses and counts up; folded out of sight, the head over it
        // does, or nothing on screen would say the agent is at work.
        let stillNow = still(environment)
        if let live, let own = entries.firstIndex(where: { !["subagent-group", "run"].contains($0.spec.kind) })
            ?? entries.indices.last
        {
            entries[own].spec.live = live
            entries[own].spec.clock = environment.photographedAt
        }
        // The agent at work on this row with no step to time: the dot goes
        // where the next step will come, on the cell's last line.
        if pulsing, live == nil, !entries.isEmpty { entries[entries.count - 1].spec.working = true }
        for i in entries.indices { entries[i].spec.still = stillNow }

        for (i, entry) in entries.enumerated() {
            let v: IOSGridLineView
            if i < lines.count {
                v = lines[i]
                v.isHidden = false
            } else {
                v = IOSGridLineView()
                bodyView.addSubview(v)
                lines.append(v)
            }
            v.configure(entry.spec, theme: theme, below: entry.below)
        }
        if entries.count < activeLineCount {
            for i in entries.count..<activeLineCount {
                lines[i].prepareForReuse()
                lines[i].isHidden = true
            }
        }
        activeLineCount = entries.count

        if let closing = row.closing {
            let tv = closingView ?? {
                let v = IOSSelectableTextView()
                bodyView.addSubview(v)
                closingView = v
                return v
            }()
            tv.isHidden = false
            tv.setAttributedText(NSAttributedString(string: closing.words, attributes: [
                .font: theme.detailFont,
                .foregroundColor: closing.failed ? theme.removedColor : theme.inkMutedColor,
            ]))
        } else {
            closingView?.isHidden = true
        }
        var ax: [Any] = Array(lines.prefix(activeLineCount))
        if let tv = closingView, !tv.isHidden { ax.append(tv) }
        bodyView.isAccessibilityElement = false
        bodyView.accessibilityIdentifier = nil
        bodyView.accessibilityElements = ax
        accessibilityElements = [bodyView]
        setNeedsLayout()
    }

    private func appendKind(
        row: Row, model: ChatModel, rail: RailJoin, expanded: Bool, unresolvedFailure: Bool,
        opened: OpenedAgent?, environment: CellEnvironment, theme: IOSFeedTheme,
        openAgent: @escaping @MainActor (AgentKey) -> Void,
        into out: inout [(spec: IOSGridLineSpec, below: (view: UIView, height: (CGFloat) -> CGFloat)?)]
    ) {
        let toggle: () -> Void = { [weak model] in model?.toggle(row.id) }
        let denial: String? = {
            guard let d = row.decision, d.outcome == .denied, let note = d.note, !note.isEmpty else { return nil }
            return ChatWords.firstLine(note)
        }()
        func glyph(_ phase: CallPhase, _ done: AmuxIcon) -> AmuxIcon {
            switch phase {
            case .denied, .asking: .needsYou
            case .cancelled: .ban
            case .pending, .running, .succeeded, .failed: done
            }
        }
        func accented(_ phase: CallPhase) -> Bool { row.attention && phase == .asking }

        switch row.kind {
        case .prompt, .prose, .turnLine, .earlierWork, .compaction, .boundary:
            // A run holds only steps; each of these ends one and has a cell
            // of its own.
            break

        case .thinking(let text, let open, let durationMs):
            out.append((IOSGridLineSpec(
                kind: "thinking", glyph: .ellipsis, unresolvedFailure: unresolvedFailure, rail: rail,
                verb: ChatWords.thinking(open: open, durationMs: durationMs), quiet: true,
                detail: expanded && !text.isEmpty ? text : nil, detailFace: .text,
                opens: !text.isEmpty, open: expanded, toggle: toggle), nil))

        case .toolCall(let server, let tool, let fact, let state, let result):
            out.append((IOSGridLineSpec(
                kind: "tool", glyph: glyph(state, .wrench), accented: accented(state),
                failed: state == .failed, unresolvedFailure: unresolvedFailure, rail: rail,
                verb: ChatWords.verb(state, row, wants: String(localized: "Wants to use"), doing: String(localized: "Using"), done: String(localized: "Used")),
                subject: server.isEmpty ? tool : "\(server) · \(tool)",
                meta: RowMeta(ChatWords.meta([fact, state == .failed ? String(localized: "failed") : ""], row, verbPhase: state, note: false)),
                quote: denial, detail: expanded && !result.isEmpty ? result : nil,
                opens: !result.isEmpty, open: expanded, toggle: toggle), nil))

        case .child(let action, let name, let host, let kind, let state, let result):
            let verb = switch (action, state) {
            case (.start, .failed), (.startTopLevel, .failed): String(localized: "Could not start")
            case (.stop, .failed): String(localized: "Could not stop")
            case (.start, _), (.startTopLevel, _): ChatWords.verb(state, row, wants: String(localized: "Wants to start"), doing: String(localized: "Starting"), done: String(localized: "Started"))
            case (.stop, _): ChatWords.verb(state, row, wants: String(localized: "Wants to stop"), doing: String(localized: "Stopping"), done: String(localized: "Stopped"))
            }
            let who = !name.isEmpty ? name
                : action == .startTopLevel ? String(localized: "an agent") : String(localized: "a subagent")
            let subject = host.isEmpty ? who : String(localized: "\(who) on \(host)")
            if let opened {
                let standing = opened.standing
                out.append((IOSGridLineSpec(
                    kind: "child", glyph: standing == .needsYou ? .needsYou : glyph(state, .userPlus),
                    accented: standing == .needsYou || accented(state), failed: state == .failed,
                    unresolvedFailure: unresolvedFailure, rail: rail, verb: verb, subject: subject,
                    meta: RowMeta(ChatWords.meta([kind], row, verbPhase: state, note: false)).then(standing.words),
                    quote: denial, opens: true, pushes: true, value: standing.words,
                    toggle: { openAgent(opened.agent) }, working: standing.live), nil))
            } else {
                out.append((IOSGridLineSpec(
                    kind: "child", glyph: glyph(state, action == .stop ? .userMinus : .userPlus),
                    accented: accented(state), failed: state == .failed, unresolvedFailure: unresolvedFailure,
                    rail: rail, verb: verb, subject: subject,
                    meta: RowMeta(ChatWords.meta([kind], row, verbPhase: state, note: false)),
                    quote: denial, detail: expanded && !result.isEmpty ? result : nil,
                    opens: !result.isEmpty, open: expanded, toggle: toggle), nil))
            }

        case .fileChange(let files, let state):
            let tail = [ChatWords.state(state, decided: row.decision != nil) ?? ""]
            if files.isEmpty {
                out.append((IOSGridLineSpec(
                    kind: "file-change", glyph: glyph(state, .diff), accented: accented(state),
                    failed: state == .failed, unresolvedFailure: unresolvedFailure, rail: rail,
                    verb: String(localized: "Editing"),
                    meta: RowMeta(ChatWords.meta(tail, row, note: false)), quote: denial), nil))
            } else {
                for (index, file) in files.enumerated() {
                    let last = index == files.count - 1
                    let extra = index == 0 ? ChatWords.meta(tail, row, note: false) : ""
                    let words = Self.fileWords(file)
                    out.append((IOSGridLineSpec(
                        kind: "file-change", glyph: glyph(state, words.glyph), accented: accented(state),
                        failed: state == .failed, unresolvedFailure: unresolvedFailure,
                        rail: last ? rail : RailJoin(continues: true),
                        verb: words.verb, subject: words.subject,
                        subjectFace: words.verb.isEmpty ? .path : .mono,
                        file: state == .succeeded ? fileRowLink(file: file) : nil,
                        meta: words.meta.then(extra), headTruncation: true,
                        quote: index == 0 ? denial : nil), nil))
                }
            }

        case .command(let command, let description, let state, let exitCode, let trimmed, let tail, let lineCount, let durationMs):
            var meta: [String] = []
            if let exitCode, exitCode != 0 { meta.append(String(localized: "exit \(exitCode)")) }
            else if exitCode == nil, state == .failed { meta.append(String(localized: "failed")) }
            if let durationMs { meta.append(ChatWords.duration(durationMs)) }
            let openedTail = expanded ? StepTail(lines: tail, total: Int(lineCount), trimmed: trimmed) : nil
            if let said = ChatWords.described(description) {
                out.append((IOSGridLineSpec(
                    kind: "command", glyph: glyph(state, .terminal),
                    accented: accented(state), failed: state == .failed, unresolvedFailure: unresolvedFailure,
                    rail: rail, verb: said,
                    meta: RowMeta(ChatWords.meta(meta + [ChatWords.describedState(state, decided: row.decision != nil) ?? ""], row, note: false)),
                    note: ChatWords.commandLine(command), spokenNote: ChatWords.firstLine(command),
                    quote: denial, tail: openedTail, opens: !tail.isEmpty, open: expanded, toggle: toggle), nil))
            } else {
                out.append((IOSGridLineSpec(
                    kind: "command", glyph: glyph(state, .terminal),
                    accented: accented(state), failed: state == .failed, unresolvedFailure: unresolvedFailure,
                    rail: rail,
                    verb: ChatWords.verb(state, row, wants: String(localized: "Wants to run"), doing: String(localized: "Running"), done: String(localized: "Ran")),
                    subject: ChatWords.firstLine(command),
                    meta: RowMeta(ChatWords.meta(meta, row, verbPhase: state, note: false)),
                    quote: denial, tail: openedTail, opens: !tail.isEmpty, open: expanded, toggle: toggle), nil))
            }

        case .explore(let verb, let subject, let state, let result):
            out.append((IOSGridLineSpec(
                kind: "explore", glyph: glyph(state, .search), accented: accented(state),
                failed: state == .failed, unresolvedFailure: unresolvedFailure, rail: rail,
                verb: ChatWords.explore(verb), subject: subject, file: row.reads,
                meta: RowMeta(ChatWords.meta([ChatWords.state(state, decided: row.decision != nil) ?? ""], row, note: false)),
                headTruncation: true, quote: denial, detail: expanded && !result.isEmpty ? result : nil,
                opens: !result.isEmpty, open: expanded, toggle: toggle), nil))

        case .subagent(let description, let continued, _, let state, let answer, let durationMs):
            let standing = AgentStanding.of(opened, call: state)
            let verb = continued ? String(localized: "Continued") : String(localized: "Subagent")
            if row.opens != nil {
                let subject = description.isEmpty ? opened?.name ?? "" : ChatWords.firstLine(description)
                out.append((IOSGridLineSpec(
                    kind: "subagent", glyph: standing == .needsYou ? .needsYou : .gitBranch,
                    accented: standing == .needsYou, failed: standing == .failed,
                    unresolvedFailure: unresolvedFailure, rail: rail, verb: verb, subject: subject,
                    subjectFace: .text, meta: .standing(standing),
                    detail: standing.live || answer.isEmpty ? nil : answer, detailFace: .text, detailLines: 2,
                    opens: opened != nil, pushes: true, value: standing.words,
                    toggle: { if let opened { openAgent(opened.agent) } }, working: standing.live), nil))
            } else {
                out.append((IOSGridLineSpec(
                    kind: "subagent", glyph: .gitBranch, unresolvedFailure: unresolvedFailure,
                    rail: rail, verb: verb, subject: ChatWords.firstLine(description), subjectFace: .text,
                    meta: RowMeta.standing(standing).then(standing.live ? "" : durationMs.map(ChatWords.duration) ?? ""),
                    detail: standing.live || answer.isEmpty ? nil : answer, detailFace: .text,
                    detailLines: expanded ? nil : 2, opens: true, open: expanded, toggle: toggle,
                    working: standing.live), nil))
            }

        case .task(let description, let state, let result, let exitCode):
            out.append((IOSGridLineSpec(
                kind: "task", glyph: glyph(state, .cog), failed: state == .failed,
                unresolvedFailure: unresolvedFailure, rail: rail,
                verb: ChatWords.backgroundTask(state, description),
                meta: RowMeta(state == .failed ? exitCode.map { String(localized: "exit \($0)") } ?? "" : ""),
                detail: expanded && !result.isEmpty ? result : nil,
                opens: !result.isEmpty, open: expanded, toggle: toggle), nil))

        case .background(let command, let description, let running, _):
            let said = ChatWords.described(description)
            out.append((IOSGridLineSpec(
                kind: "background", glyph: .play, unresolvedFailure: unresolvedFailure, rail: rail,
                verb: said ?? String(localized: "In background"),
                subject: said == nil ? ChatWords.firstLine(command) : "",
                meta: RowMeta(said == nil
                    ? (running ? String(localized: "running") : String(localized: "finished"))
                    : (running ? String(localized: "in background · running") : String(localized: "in background · finished"))),
                note: said == nil ? nil : ChatWords.commandLine(command),
                spokenNote: said == nil ? nil : ChatWords.firstLine(command)), nil))

        case .image(let image, let path, let generated):
            let links = IOSMessageLinks.of(model)
            let below: (view: UIView, height: (CGFloat) -> CGFloat)? = image.map { blob in
                if Thumbnail.shape(blob, bytes: links.bytes) != .unreadable {
                    let pictures = IOSPicturesView([blob], links: links, theme: theme)
                    return (pictures, { w in pictures.size(within: w).height + 4 })
                } else {
                    let chip = IOSSelectableTextView()
                    chip.setAttributedText(
                        IOSAttachmentChip(.image(blob), style: theme.chipStyle, bytes: links.bytes)
                            .text([.font: theme.bodyFont]))
                    chip.openChip = links.open
                    return (chip, { w in chip.measureHeight(forWidth: w) + 4 })
                }
            }
            out.append((IOSGridLineSpec(
                kind: "image", glyph: .image, unresolvedFailure: unresolvedFailure, rail: rail,
                verb: generated ? String(localized: "Generated image") : String(localized: "Image"),
                subject: path.isEmpty ? image?.name ?? "" : path,
                meta: RowMeta(image.map { ChatWords.bytes($0.size) } ?? "")), below))

        case .slashOutput(let command, let args, let output):
            out.append((IOSGridLineSpec(
                kind: "slash", glyph: .slash, unresolvedFailure: unresolvedFailure, rail: rail,
                verb: command, subject: args,
                detail: output.isEmpty ? nil : output, detailLines: expanded ? nil : 6,
                opens: !output.isEmpty, open: expanded, toggle: toggle), nil))

        case .ask(let ask):
            appendAsk(ask, rail: rail, expanded: expanded, unresolvedFailure: unresolvedFailure,
                      highlighting: environment.codeHighlighting, theme: theme, toggle: toggle, into: &out)

        case .error(let errorKind, let message, let attempts, let gaveUp):
            let detailed = !errorKind.isEmpty && !message.isEmpty
            out.append((IOSGridLineSpec(
                kind: "error", glyph: .triangleAlert, failed: true,
                unresolvedFailure: unresolvedFailure, rail: rail,
                verb: errorKind.isEmpty ? ChatWords.firstLine(message) : errorKind,
                meta: RowMeta(attempts <= 1 ? "" : gaveUp ? String(localized: "gave up after \(attempts) tries") : String(localized: "\(attempts) tries")),
                detail: detailed ? message : nil, detailLines: expanded ? nil : 3,
                opens: detailed, open: expanded, toggle: toggle), nil))

        case .modelSwitch(let to, let reason):
            out.append((IOSGridLineSpec(
                kind: "model-switch", glyph: .arrowLeftRight, unresolvedFailure: unresolvedFailure,
                rail: rail, verb: String(localized: "Switched to"), subject: to,
                note: reason.isEmpty ? nil : reason), nil))

        case .agentMessage(let from, let kind, let text, let to, let sent, let rejection):
            let meta: String = switch (kind, sent) {
            case (.finished, _): String(localized: "finished")
            case (.failed, _): String(localized: "failed")
            case (_, .sending): String(localized: "sending")
            case (_, .rejected): String(localized: "not delivered · \(rejection)")
            default: ""
            }
            out.append((IOSGridLineSpec(
                kind: "agent-message", glyph: to.isEmpty ? .cornerDownLeft : .cornerUpRight,
                failed: sent == .rejected, unresolvedFailure: unresolvedFailure, rail: rail,
                verb: to.isEmpty ? String(localized: "From") : String(localized: "To"),
                subject: to.isEmpty ? from : to, meta: RowMeta(meta),
                detail: ChatWords.text(of: text).trimmingCharacters(in: .whitespacesAndNewlines),
                detailFace: .text, detailLines: expanded ? nil : 1, opens: true, open: expanded, toggle: toggle), nil))

        case .autoReview(let status, let statusWord, let risk, let rationale, _):
            out.append((IOSGridLineSpec(
                kind: "auto-review", glyph: .shieldCheck, unresolvedFailure: unresolvedFailure,
                rail: rail, verb: ChatWords.autoReview(status, statusWord),
                meta: RowMeta(risk.isEmpty ? "" : String(localized: "\(risk) risk")),
                detail: expanded && !rationale.isEmpty ? rationale : nil, detailFace: .text,
                opens: !rationale.isEmpty, open: expanded, toggle: toggle), nil))

        case .notice(let reason, let severity, let title, let text):
            let said = ChatWords.notice(reason, title: title, text: text)
            let g: AmuxIcon = switch severity {
            case .error: .triangleAlert
            case .warning: .circleAlert
            case .info: .info
            }
            out.append((IOSGridLineSpec(
                kind: "notice", glyph: g, failed: severity == .error, unresolvedFailure: unresolvedFailure,
                rail: rail, verb: said.subject,
                detail: said.rest.isEmpty ? nil : said.rest, detailFace: .text,
                detailLines: expanded ? nil : 3, opens: !said.rest.isEmpty, open: expanded, toggle: toggle), nil))

        case .unrecognized(let what, let summary):
            out.append((IOSGridLineSpec(
                kind: "unrecognized", glyph: .fileQuestion, unresolvedFailure: unresolvedFailure,
                rail: rail, verb: String(localized: "Unreadable"), subject: what,
                note: summary.isEmpty ? nil : ChatWords.firstLine(summary)), nil))

        case .hidden:
            break
        }
    }

    private func appendAsk(
        _ ask: AskRow, rail: RailJoin, expanded: Bool, unresolvedFailure: Bool,
        highlighting: CodeHighlighting, theme: IOSFeedTheme, toggle: @escaping () -> Void,
        into out: inout [(spec: IOSGridLineSpec, below: (view: UIView, height: (CGFloat) -> CGFloat)?)]
    ) {
        switch ask {
        case .questions(let questions, let answers, let skipped, let reply, let resolution):
            let single = questions.count == 1
            let given = answers.count - Int(skipped)
            let some = resolution == .answered && skipped > 0
            var pairs = Array(zip(questions, answers))
            if resolution == .replied { pairs = pairs.filter { !$0.1.skipped } }
            let below: (view: UIView, height: (CGFloat) -> CGFloat)? = (pairs.isEmpty && reply == nil) ? nil : {
                let card = IOSAnswerCardView()
                card.configure(pairs: pairs, reply: reply, theme: theme)
                return (card, { w in card.preferredHeight(forWidth: w) + 4 })
            }()
            out.append((IOSGridLineSpec(
                kind: "question", glyph: .circleHelp, accented: resolution == .open,
                unresolvedFailure: unresolvedFailure, rail: rail,
                verb: some && given == 0 ? String(localized: "Skipped") : ChatWords.resolution(resolution, answered: String(localized: "Answered")),
                subject: some && given > 0 ? String(localized: "\(given) of \(questions.count) questions")
                    : single ? "" : String(localized: "\(questions.count) questions"),
                subjectFace: .text), below))

        case .plan(let title, let body, let verdict, let mode, let modeName, let note, let writing):
            let open = verdict == .open
            let sentBack = verdict == .sentBack && !(note ?? "").isEmpty
            let verb: String = switch verdict {
            case .open: String(localized: "Plan proposed")
            case .approved, .approvedSwitching: String(localized: "Plan approved")
            case .sentBack: String(localized: "Plan sent back")
            case .dismissed: String(localized: "Plan dismissed")
            }
            let below: (view: UIView, height: (CGFloat) -> CGFloat)? = (open || expanded) ? {
                let well = IOSPlanWellView()
                well.configure(title: title, body: body, writing: writing, highlighting: highlighting, theme: theme)
                return (well, { w in well.preferredHeight(forWidth: w) + 4 })
            }() : nil
            out.append((IOSGridLineSpec(
                kind: "plan", glyph: .listChecks, accented: open, unresolvedFailure: unresolvedFailure,
                rail: rail, verb: verb, subject: sentBack ? "" : title ?? "", subjectFace: .text,
                meta: RowMeta(verdict == .approvedSwitching ? String(localized: "switched to \(modeName.isEmpty ? mode : modeName)") : ""),
                quote: sentBack ? ChatWords.firstLine(note ?? "") : nil,
                opens: !open, open: expanded, toggle: toggle), below))

        case .form(let server, let message, let fields, let resolution):
            let verb: String = switch resolution {
            case .answered: fields.count == 1 ? String(localized: "Sent 1 field to") : String(localized: "Sent \(fields.count) fields to")
            case .open: String(localized: "\(server) needs details")
            default: String(localized: "\(ChatWords.resolution(resolution, answered: "")) \(server)’s form")
            }
            out.append((IOSGridLineSpec(
                kind: "form", glyph: .clipboardList, accented: resolution == .open,
                unresolvedFailure: unresolvedFailure, rail: rail, verb: verb,
                subject: resolution == .answered ? server : "",
                detail: expanded && !message.isEmpty ? message : nil, detailFace: .text,
                opens: !message.isEmpty, open: expanded, toggle: toggle), nil))

        case .link(let server, let message, let url, let resolution):
            let verb: String = resolution == .answered ? String(localized: "Opened link from")
                : resolution == .open ? String(localized: "Link from")
                : ChatWords.resolution(resolution, answered: "")
            out.append((IOSGridLineSpec(
                kind: "link", glyph: .link, accented: resolution == .open, unresolvedFailure: unresolvedFailure,
                rail: rail, verb: verb, subject: server,
                detail: expanded ? "\(message)\n\(url)" : nil, opens: true, open: expanded, toggle: toggle), nil))

        case .grant(let reason, let read, let write, let network, let hosts, let granted, let resolution):
            let asked = Self.access(read: read, write: write, network: network, hosts: hosts)
            let verb: String = resolution == .answered && granted != nil ? String(localized: "Granted")
                : resolution == .open ? String(localized: "Wants access")
                : ChatWords.resolution(resolution, answered: String(localized: "Denied"))
            let subject = granted.map { Self.access(read: $0.read, write: $0.write, network: $0.network, hosts: hosts) } ?? asked
            let meta = granted.map { $0.forSession ? String(localized: "this session") : String(localized: "this turn") } ?? ""
            out.append((IOSGridLineSpec(
                kind: "grant", glyph: .lock, accented: resolution == .open, unresolvedFailure: unresolvedFailure,
                rail: rail, verb: verb, subject: subject, meta: RowMeta(meta),
                detail: expanded && !reason.isEmpty ? reason : nil, detailFace: .text,
                opens: !reason.isEmpty, open: expanded, toggle: toggle), nil))
        }
    }

    private static func access(read: [String], write: [String], network: Bool, hosts: [String]) -> String {
        var parts: [String] = []
        if !write.isEmpty { parts.append(String(localized: "write \(write.joined(separator: ", "))")) }
        if !read.isEmpty { parts.append(String(localized: "read \(read.joined(separator: ", "))")) }
        if network {
            parts.append(hosts.isEmpty ? String(localized: "network") : String(localized: "network \(hosts.joined(separator: ", "))"))
        }
        return parts.joined(separator: " · ")
    }

    private static func runWords(row: Row, counts: RunCounts, clauses: [RunClause]) -> String {
        if !clauses.isEmpty { return ChatWords.run(clauses: clauses) }
        return row.run.map { ChatWords.run($0, counts: counts) } ?? ""
    }

    private static func fileWords(_ file: FileRow) -> (glyph: AmuxIcon, verb: String, subject: String, meta: RowMeta) {
        switch file.change {
        case .edited: (.diff, "", file.path, .change(added: file.added, removed: file.removed))
        case .created(let lines): (.filePlus, String(localized: "Created"), file.path, RowMeta(ChatWords.lines(lines)))
        case .deleted: (.trash, String(localized: "Deleted"), file.path, RowMeta())
        case .moved(let to): (.fileSymlink, String(localized: "Moved"), "\(file.path) → \(to)", RowMeta())
        case .writing(let lines): (.filePlus, String(localized: "Writing"), file.path, RowMeta(ChatWords.lines(lines)))
        }
    }

    override func preferredBodyHeight(forWidth width: CGFloat) -> CGFloat {
        var y: CGFloat = 0
        for i in 0..<activeLineCount { y += lines[i].preferredHeight(forWidth: width) }
        if let tv = closingView, !tv.isHidden { y += 6 + tv.measureHeight(forWidth: width) + 6 }
        return y
    }

    override func layoutBody(width: CGFloat) {
        var y: CGFloat = 0
        for i in 0..<activeLineCount {
            let line = lines[i]
            let h = line.preferredHeight(forWidth: width)
            line.frame = CGRect(x: 0, y: y, width: width, height: h)
            // Now, not on the next pass: the cell reports where its lines'
            // headlines are as soon as it is laid out.
            line.setNeedsLayout()
            line.layoutIfNeeded()
            y += h
        }
        if let tv = closingView, !tv.isHidden {
            y += 6
            tv.frame = CGRect(x: 0, y: y, width: width, height: tv.measureHeight(forWidth: width))
        }
    }

    override var headlines: [IOSRowHeadline] { lines.prefix(activeLineCount).map(\.headline) }

    override func accessibilityActivate() -> Bool {
        headlines.contains { $0.accessibilityActivate() }
    }

    override func collectReportedElements(prefix: String?, includeGeometry: Bool, into out: inout [IdentifiedElement]) {
        for i in 0..<activeLineCount {
            lines[i].collectReported(in: self, prefix: prefix, includeGeometry: includeGeometry, into: &out)
        }
        if let closing = lastRow?.closing, let tv = closingView, !tv.isHidden {
            makeReported(
                identifier: "chat.row.turn-detail", label: closing.words,
                view: tv, in: self, prefix: prefix, includeGeometry: includeGeometry, into: &out)
        }
        // The step running now, for a reader to tell the agent is at work.
        if lastLive != nil, activeLineCount > 0 {
            makeReported(
                identifier: "chat.live", label: lines[0].headline.accessibilityLabel ?? "",
                view: lines[0].headline, in: self, prefix: prefix, includeGeometry: includeGeometry, into: &out)
        }
    }
}

// MARK: - Native Row Preview (for ComponentCatalog & Tests)

private final class PreviewChatSource: ChatSource, @unchecked Sendable {
    let rows: [Row]
    let agents: ChatAgents
    let blobBytes: @MainActor (BlobRef) -> Data?

    init(rows: [Row], opened: OpenedAgent?, group: GroupState?, blobBytes: @escaping @MainActor (BlobRef) -> Data?) {
        self.rows = rows
        let groups: [GroupView] = {
            guard let group, let first = rows.first?.group?.first else { return [] }
            return [GroupView(first: first, state: group)]
        }()
        self.agents = ChatAgents(agents: opened.map { [$0] } ?? [], groups: groups, live: .empty)
        self.blobBytes = blobBytes
    }

    func opening() -> ChatDelta {
        ChatDelta(
            chat: 0,
            keys: .reload(rows.map(\.id)),
            rows: rows,
            frame: nil,
            ask: nil,
            overview: nil,
            settings: nil,
            agents: agents,
            review: nil,
            keptDraft: nil)
    }

    func follow(_ following: Bool) {}
    func rows(for keys: [String]) -> [Row] { rows.filter { keys.contains($0.id) } }
    func send(_ draft: Draft) async -> Result<SendOutcome, RuntimeFailure> { .failure(RuntimeFailure("preview")) }
    func answer(_ ask: String, choice: Int, note: String?) async -> ActOutcome? { nil }
    func answer(_ ask: String, responses: [QuestionResponse]) async -> ActOutcome? { nil }
    func replyInstead(_ ask: String, text: String, soFar: [QuestionResponse]) async -> ActOutcome? { nil }
    func toggleRun(_ member: String) {}
    func toggleGroup(_ member: String) {}
    func toggleTurn(_ turn: UInt64) {}
    func answerForm(_ ask: String, values: [FormValue]) async -> ActOutcome? { nil }
    func withdraw(_ input: [UInt8]) async -> ActOutcome? { nil }
    func draft(of input: [UInt8]) -> Draft? { nil }
    func sendNow(_ input: [UInt8]) async -> ActOutcome? { nil }
    func resend(_ input: [UInt8]) async -> SendOutcome? { nil }
    func discard(_ input: [UInt8]) {}
    func interrupt() async -> ActOutcome? { nil }
    func stopJob(_ key: String) async -> ActOutcome? { nil }
    func change(_ setting: SettingChange) async -> ActOutcome? { nil }
    func resume(with draft: Draft) async -> ActOutcome? { nil }
    func pageOlder() async -> PageOutcome? { nil }
    func attachmentRefusal(name: String, mime: String, size: Int) -> String? { nil }
    func putBlob(_ data: Data, name: String, mime: String) async -> Result<BlobRef, RuntimeFailure> {
        .failure(RuntimeFailure("preview"))
    }
    func blob(_ hash: [UInt8]) -> Data? {
        MainActor.assumeIsolated {
            blobBytes(BlobRef(hash: hash, name: "", mime: "", size: 0))
        }
    }
}

/// Renders one `Row` through the exact native UIKit feed cell used in
/// `TranscriptList`, for `ComponentCatalog` previews and unit tests.
public struct NativeRowPreview: UIViewRepresentable {
    @Environment(\.design) private var design
    @Environment(\.dynamicTypeSize) private var typeSize
    @Environment(\.codeHighlighting) private var codeHighlighting
    @Environment(\.chatHost) private var chatHost
    @Environment(\.attachmentAccess) private var attachmentAccess

    let row: Row
    let nextRow: Row?
    let expanded: Bool
    let opened: OpenedAgent?
    let groupState: GroupState?

    public init(
        row: Row, nextRow: Row? = nil, expanded: Bool = false,
        opened: OpenedAgent? = nil, groupState: GroupState? = nil
    ) {
        self.row = row
        self.nextRow = nextRow
        self.expanded = expanded
        self.opened = opened
        self.groupState = groupState
    }

    public final class Container: UIView {
        var cell: IOSFeedCell?
        var cellKind: IOSFeedCellKind?

        func show(_ kind: IOSFeedCellKind) -> IOSFeedCell {
            if let cell, cellKind == kind { return cell }
            cell?.removeFromSuperview()
            let made: IOSFeedCell = switch kind {
            case .prose: IOSProseCell(frame: bounds)
            case .foldLine: IOSFoldLineCell(frame: bounds)
            case .grid: IOSGridCell(frame: bounds)
            case .prompt: IOSPromptCell(frame: bounds)
            case .rule: IOSRuleCell(frame: bounds)
            case .notice: IOSNoticeCell(frame: bounds)
            case .activity: IOSActivityCell(frame: bounds)
            }
            addSubview(made)
            cell = made
            cellKind = kind
            return made
        }

        public override func layoutSubviews() {
            super.layoutSubviews()
            cell?.frame = bounds
            cell?.layoutIfNeeded()
        }
    }

    public func makeUIView(context: Context) -> Container {
        let view = Container(frame: .zero)
        view.backgroundColor = .clear
        return view
    }

    public func updateUIView(_ uiView: Container, context: Context) {
        let rows = nextRow.map { [row, $0] } ?? [row]
        let source = PreviewChatSource(
            rows: rows, opened: opened, group: groupState, blobBytes: attachmentAccess.bytes)
        let model = ChatModel(source: source)
        if expanded { model.toggle(row.id) }
        let theme = IOSFeedTheme.of(design: design, dynamicTypeSize: typeSize)
        let env = CellEnvironment(
            design: design, photographed: false, reducesMotion: false, reducesTransparency: false,
            reportsElements: false, reportedPrefix: nil,
            reportsGeometry: false, dynamicTypeSize: typeSize,
            codeHighlighting: codeHighlighting, chatHost: chatHost)
        let kind = IOSFeedCellKind.of(.row(row.id), model: model)
        let cell = uiView.show(kind)
        switch cell {
        case let prose as IOSProseCell:
            prose.configure(row: row, model: model, attachmentRevision: 0, environment: env, theme: theme)
        case let fold as IOSFoldLineCell:
            fold.configure(row: row, host: chatHost, theme: theme, toggle: {})
        case let prompt as IOSPromptCell:
            if case .prompt(let text, let steered) = row.kind {
                prompt.configure(
                    segments: text, steered: steered, closing: row.closing,
                    model: model, environment: env, theme: theme)
            }
        case let rule as IOSRuleCell:
            switch row.kind {
            case .compaction(let before, let after, let automatic, let idle):
                rule.configure(
                    kind: "compaction",
                    text: ChatWords.compaction(before: before, after: after, automatic: automatic, idle: idle),
                    theme: theme)
            case .boundary(let bkind, let cause):
                rule.configure(kind: "boundary", text: ChatWords.boundary(bkind, cause: cause), theme: theme)
            default:
                break
            }
        case let grid as IOSGridCell:
            grid.configure(
                row: row, model: model, attachmentRevision: 0,
                environment: env, theme: theme, openAgent: { _ in })
        default:
            break
        }
        uiView.setNeedsLayout()
    }

    public func sizeThatFits(_ proposal: ProposedViewSize, uiView: Container, context: Context) -> CGSize? {
        let width = proposal.width ?? 390
        let h = uiView.cell?.preferredHeight(forWidth: width) ?? 0
        return CGSize(width: width, height: h)
    }
}
