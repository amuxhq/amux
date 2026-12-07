import AmuxCore
import AmuxDesign
import AmuxFeed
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
    }

    private static var cache: [Key: IOSFeedTheme] = [:]

    static func of(design: Design, dynamicTypeSize: DynamicTypeSize) -> IOSFeedTheme {
        let key = Key(
            designName: design.name,
            bodySize: design.type.bodySize,
            dynamicTypeSize: dynamicTypeSize)
        if let existing = cache[key] { return existing }
        let theme = IOSFeedTheme(design: design, dynamicTypeSize: dynamicTypeSize)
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

    private init(design: Design, dynamicTypeSize: DynamicTypeSize) {
        BundledFonts.register()
        self.design = design
        self.dynamicTypeSize = dynamicTypeSize
        self.isAccessibilitySize = dynamicTypeSize.isAccessibilitySize
        self.gutter = design.metrics.gutter
        self.hairlineHeight = design.metrics.hairline
        self.controlRadius = design.metrics.controlRadius

        let traits = UITraitCollection(preferredContentSizeCategory: Self.uiCategory(dynamicTypeSize))

        func scaled(_ role: Design.Role, weightOverride: UIFont.Weight? = nil, italic: Bool = false) -> UIFont {
            let spec = design.spec(role)
            let base = Self.makeFont(
                family: spec.family,
                size: spec.size,
                weight: weightOverride ?? Self.uiWeight(spec.weight),
                italic: italic)
            return UIFontMetrics(forTextStyle: Self.uiTextStyle(spec.relativeTo))
                .scaledFont(for: base, compatibleWith: traits)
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
        // Inline code in the words' own size, unlike a block of it.
        let body = design.spec(.body)
        let inlineCodeFont = UIFontMetrics(forTextStyle: Self.uiTextStyle(body.relativeTo)).scaledFont(
            for: Self.makeFont(family: design.faces.mono, size: body.size, weight: .regular, italic: false),
            compatibleWith: traits)

        func scaledHeading(size: CGFloat, style: UIFont.TextStyle) -> UIFont {
            let base = Self.makeFont(family: design.faces.display, size: size, weight: .semibold, italic: false)
            return UIFontMetrics(forTextStyle: style).scaledFont(for: base, compatibleWith: traits)
        }
        self.heading1Font = scaledHeading(size: 21, style: .title3)
        self.heading2Font = scaledHeading(size: 18, style: .headline)
        self.heading3Font = scaledHeading(size: 15.5, style: .headline)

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
            ink: inkColor,
            headingInk: inkColor,
            secondaryInk: inkMutedColor,
            tertiaryInk: inkFaintColor,
            codeInk: inkMutedColor,
            linkColor: accentColor,
            lineSpacing: 4,
            blockSpacing: 12,
            listItemSpacing: 6,
            headingTopSpacing: 4,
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
            ink: inkMutedColor,
            headingInk: inkMutedColor,
            secondaryInk: inkMutedColor,
            tertiaryInk: inkFaintColor,
            codeInk: inkColor,
            linkColor: accentColor,
            lineSpacing: 4,
            blockSpacing: 12,
            listItemSpacing: 6,
            headingTopSpacing: 4,
            underlineLinks: false)
    }

    func tokenColor(_ kind: TokenKind) -> UIColor {
        design.ink(kind).uiColor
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

    private static func makeFont(family: String, size: CGFloat, weight: UIFont.Weight, italic: Bool) -> UIFont {
        var traits: [UIFontDescriptor.TraitKey: Any] = [.weight: weight]
        var symbolic: UIFontDescriptor.SymbolicTraits = []
        if italic { symbolic.insert(.traitItalic) }
        if !symbolic.isEmpty { traits[.symbolic] = symbolic.rawValue }
        let desc = UIFontDescriptor(fontAttributes: [
            .family: family,
            .traits: traits,
        ])
        let candidate = UIFont(descriptor: desc, size: size)
        if candidate.familyName.caseInsensitiveCompare(family) == .orderedSame {
            return candidate
        }
        let sys = UIFont.systemFont(ofSize: size, weight: weight)
        if italic, let italicDesc = sys.fontDescriptor.withSymbolicTraits(.traitItalic) {
            return UIFont(descriptor: italicDesc, size: size)
        }
        return sys
    }

    private static func uiWeight(_ weight: Font.Weight) -> UIFont.Weight {
        switch weight {
        case .ultraLight: .ultraLight
        case .thin: .thin
        case .light: .light
        case .medium: .medium
        case .semibold: .semibold
        case .bold: .bold
        case .heavy: .heavy
        case .black: .black
        default: .regular
        }
    }

    private static func uiTextStyle(_ style: Font.TextStyle) -> UIFont.TextStyle {
        switch style {
        case .largeTitle: .largeTitle
        case .title: .title1
        case .title2: .title2
        case .title3: .title3
        case .headline: .headline
        case .subheadline: .subheadline
        case .body: .body
        case .callout: .callout
        case .footnote: .footnote
        case .caption: .caption1
        case .caption2: .caption2
        default: .body
        }
    }

    private static func uiCategory(_ size: DynamicTypeSize) -> UIContentSizeCategory {
        switch size {
        case .xSmall: .extraSmall
        case .small: .small
        case .medium: .medium
        case .large: .large
        case .xLarge: .extraLarge
        case .xxLarge: .extraExtraLarge
        case .xxxLarge: .extraExtraExtraLarge
        case .accessibility1: .accessibilityMedium
        case .accessibility2: .accessibilityLarge
        case .accessibility3: .accessibilityExtraLarge
        case .accessibility4: .accessibilityExtraExtraLarge
        case .accessibility5: .accessibilityExtraExtraExtraLarge
        @unknown default: .large
        }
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
    into out: inout [IdentifiedElement]
) {
    if let prefix, !identifier.hasPrefix(prefix) { return }
    let frame: CGRect
    if includeGeometry, let view, view.window != nil {
        frame = view.convert(view.bounds, to: nil)
    } else if includeGeometry, let view {
        frame = view.convert(view.bounds, to: cell.contentView)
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

    /// A tap on a file opens it here; any other link is the system's.
    func textView(
        _ textView: UITextView, primaryActionFor textItem: UITextItem, defaultAction: UIAction
    ) -> UIAction? {
        guard let file = Self.file(textItem) else { return defaultAction }
        return UIAction { [weak self] _ in self?.fileOpening?.open(file: file) }
    }

    /// Holding a file offers its path: the URL its text carries is this
    /// app's own and means nothing elsewhere.
    func textView(
        _ textView: UITextView, menuConfigurationFor textItem: UITextItem, defaultMenu: UIMenu
    ) -> UITextItem.MenuConfiguration? {
        guard let file = Self.file(textItem) else { return .init(menu: defaultMenu) }
        return .init(menu: UIMenu(children: [
            UIAction(title: String(localized: "Open File"), image: UIImage(systemName: "doc.text")) { [weak self] _ in
                self?.fileOpening?.open(file: file)
            },
            UIAction(title: String(localized: "Copy Path"), image: UIImage(systemName: "doc.on.doc")) { _ in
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
        let words = (tkStorage.string as NSString).substring(with: range)
        var own: [UIMenuElement] = []
        if let reply = actions.reply() {
            own.append(UIAction(
                title: String(localized: "Reply"), image: UIImage(systemName: "arrowshape.turn.up.left")
            ) { _ in reply(words) })
        }
        own.append(UIAction(
            title: String(localized: "Copy Message"), image: UIImage(systemName: "doc.on.doc")
        ) { _ in actions.copyMessage() })
        return UIMenu(children: [UIMenu(options: .displayInline, children: own)] + suggestedActions)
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
private func sfSymbol(_ name: String, pointSize: CGFloat, weight: UIImage.SymbolWeight) -> UIImage? {
    let cfg = UIImage.SymbolConfiguration(pointSize: pointSize, weight: weight)
    return UIImage(systemName: name, withConfiguration: cfg)
}

// MARK: - Native Prose Subviews (RichText, CodeBlock, Quote, Table, Rule, Attachments)

@MainActor
private final class IOSRichTextSegmentView: UIView {
    private let textView = IOSSelectableTextView()
    private var blocks: [ProseBlock] = []
    private var blockLengths: [Int] = []
    private var muted = false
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

    func configure(blocks newBlocks: [ProseBlock], muted: Bool, theme: IOSFeedTheme) {
        let newThemeKey = ObjectIdentifier(theme)
        let proseTheme = muted ? theme.mutedProseTheme : theme.proseTheme
        if themeKey != newThemeKey || muted != self.muted || blocks.isEmpty {
            self.themeKey = newThemeKey
            self.muted = muted
            self.blocks = newBlocks
            let built = NativeText.richText(newBlocks, theme: proseTheme)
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
                theme: proseTheme)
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

@MainActor
private final class IOSCodeBlockView: UIView {
    private let langLabel = UILabel()
    private let scrollView = UIScrollView()
    private let textView = IOSSelectableTextView()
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
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not drawn from a nib") }

    deinit {
        highlightTask?.cancel()
    }

    func prepareForReuse() {
        highlightTask?.cancel()
        highlightTask = nil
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
            language: language, text: text, streaming: streaming, highlighting: highlighting)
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

    private var headerHeight: CGFloat {
        guard !langLabel.isHidden else { return 0 }
        return ceil(theme.sectionTitleFont.lineHeight) + 8
    }

    func preferredHeight(forWidth width: CGFloat) -> CGFloat {
        headerHeight + 20 + max(16, contentSize.height)
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        layer.borderColor = theme.hairlineColor.cgColor
        let w = bounds.width
        let hh = headerHeight
        if !langLabel.isHidden {
            langLabel.frame = CGRect(x: 12, y: 8, width: max(0, w - 24), height: ceil(theme.sectionTitleFont.lineHeight))
        }
        let codeH = max(16, contentSize.height)
        let scrollH = codeH + 20
        scrollView.frame = CGRect(x: 0, y: hh, width: w, height: scrollH)
        let docW = max(w, contentSize.width + 24)
        scrollView.contentSize = CGSize(width: docW, height: scrollH)
        textView.frame = CGRect(x: 12, y: 10, width: max(1, docW - 24), height: codeH)
    }
}

@MainActor
private final class IOSQuoteBlockView: UIView {
    private let bar = UIView()
    private let inner = IOSProseBlockListView(blockSpacing: 4)

    override init(frame: CGRect) {
        super.init(frame: frame)
        backgroundColor = .clear
        bar.layer.cornerRadius = 1.25
        addSubview(bar)
        addSubview(inner)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not drawn from a nib") }

    func prepareForReuse() {
        inner.prepareForReuse()
    }

    func configure(blocks: [ProseBlock], streaming: Bool, highlighting: CodeHighlighting, theme: IOSFeedTheme) {
        bar.backgroundColor = theme.inkFaintColor.withAlphaComponent(0.45)
        inner.configure(blocks: blocks, streaming: streaming, muted: true, highlighting: highlighting, theme: theme)
    }

    func preferredHeight(forWidth width: CGFloat) -> CGFloat {
        inner.preferredHeight(forWidth: max(1, width - 12.5))
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        let innerW = max(1, bounds.width - 12.5)
        let h = inner.preferredHeight(forWidth: innerW)
        bar.frame = CGRect(x: 0, y: 0, width: 2.5, height: h)
        inner.frame = CGRect(x: 12.5, y: 0, width: innerW, height: h)
    }
}

@MainActor
private final class IOSTableBlockView: UIView {
    private let scrollView = UIScrollView()
    private let container = UIView()
    private var cellLabels: [[UILabel]] = []
    /// The first file each cell names, which a tap on the cell opens.
    private var files: [(label: UILabel, file: FileLink)] = []
    private var dividers: [UIView] = []
    private var alignments: [TableAlign] = []
    private var theme: IOSFeedTheme = IOSFeedTheme.of(design: .app, dynamicTypeSize: .large)

    override init(frame: CGRect) {
        super.init(frame: frame)
        backgroundColor = .clear
        scrollView.showsHorizontalScrollIndicator = false
        scrollView.showsVerticalScrollIndicator = false
        scrollView.backgroundColor = .clear
        container.layer.cornerCurve = .continuous
        container.layer.borderWidth = 1
        scrollView.addSubview(container)
        addSubview(scrollView)
        container.addGestureRecognizer(UITapGestureRecognizer(target: self, action: #selector(tapped(_:))))
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not drawn from a nib") }

    @objc private func tapped(_ tap: UITapGestureRecognizer) {
        let point = tap.location(in: container)
        let hit = files.first { $0.label.frame.insetBy(dx: -10, dy: -8).contains(point) }
        if let hit { fileOpening?.open(file: hit.file) }
    }

    func configure(alignments: [TableAlign], header: [[InlineRun]], rows: [[[InlineRun]]], theme: IOSFeedTheme) {
        self.alignments = alignments
        self.theme = theme
        container.backgroundColor = theme.sunkenColor.withAlphaComponent(0.6)
        container.layer.cornerRadius = theme.controlRadius
        container.layer.borderColor = theme.hairlineColor.cgColor

        for row in cellLabels { for l in row { l.removeFromSuperview() } }
        for d in dividers { d.removeFromSuperview() }
        cellLabels.removeAll(keepingCapacity: true)
        files.removeAll(keepingCapacity: true)
        dividers.removeAll(keepingCapacity: true)

        let allRows = [header] + rows
        for (rIdx, row) in allRows.enumerated() {
            if rIdx > 0 {
                let div = UIView()
                div.backgroundColor = theme.hairlineColor
                container.addSubview(div)
                dividers.append(div)
            }
            var rowLabels: [UILabel] = []
            let isHeader = (rIdx == 0)
            for (cIdx, cell) in row.enumerated() {
                let label = UILabel()
                label.numberOfLines = 0
                label.attributedText = NativeText.inline(
                    cell,
                    font: isHeader ? theme.captionFont : theme.monoSmallFont,
                    ink: isHeader ? theme.inkMutedColor : theme.inkColor,
                    theme: isHeader ? theme.mutedProseTheme : theme.proseTheme,
                    paragraphStyle: NSParagraphStyle())
                switch (cIdx < alignments.count ? alignments[cIdx] : .none) {
                case .center: label.textAlignment = .center
                case .right: label.textAlignment = .right
                case .left, .none: label.textAlignment = .left
                }
                container.addSubview(label)
                rowLabels.append(label)
                if let file = cell.lazy.compactMap(\.file).first { files.append((label, file)) }
            }
            cellLabels.append(rowLabels)
        }
        setNeedsLayout()
    }

    private func colWidth(_ idx: Int) -> CGFloat { idx == 0 ? 146 : 128 }

    private func computeDimensions() -> (totalW: CGFloat, rowHeights: [CGFloat], totalH: CGFloat) {
        let cols = cellLabels.map(\.count).max() ?? 0
        var totalW: CGFloat = 0
        for c in 0..<cols { totalW += colWidth(c) + 20 }
        var heights: [CGFloat] = []
        var totalH: CGFloat = 0
        for (rIdx, row) in cellLabels.enumerated() {
            if rIdx > 0 { totalH += theme.hairlineHeight }
            var maxH: CGFloat = 16
            for (cIdx, label) in row.enumerated() {
                let sz = label.sizeThatFits(CGSize(width: colWidth(cIdx), height: .greatestFiniteMagnitude))
                maxH = max(maxH, ceil(sz.height))
            }
            let rh = maxH + 16
            heights.append(rh)
            totalH += rh
        }
        return (totalW, heights, totalH)
    }

    func preferredHeight(forWidth width: CGFloat) -> CGFloat {
        computeDimensions().totalH
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        container.layer.borderColor = theme.hairlineColor.cgColor
        let dims = computeDimensions()
        scrollView.frame = CGRect(x: 0, y: 0, width: bounds.width, height: dims.totalH)
        let cw = max(bounds.width, dims.totalW)
        scrollView.contentSize = CGSize(width: cw, height: dims.totalH)
        container.frame = CGRect(x: 0, y: 0, width: dims.totalW, height: dims.totalH)
        var y: CGFloat = 0
        for (rIdx, row) in cellLabels.enumerated() {
            if rIdx > 0 {
                dividers[rIdx - 1].frame = CGRect(x: 0, y: y, width: dims.totalW, height: theme.hairlineHeight)
                y += theme.hairlineHeight
            }
            let rh = dims.rowHeights[rIdx]
            var x: CGFloat = 0
            for (cIdx, label) in row.enumerated() {
                let cwCol = colWidth(cIdx)
                label.frame = CGRect(x: x + 10, y: y + 8, width: cwCol, height: rh - 16)
                x += cwCol + 20
            }
            y += rh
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
    private let blockSpacing: CGFloat
    private var hairlineHeight: CGFloat = 1

    init(blockSpacing: CGFloat = 12) {
        self.blockSpacing = blockSpacing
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
        let segments = NativeProseSegment.partition(blocks, streaming: streaming)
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
                v.configure(blocks: sub, muted: muted, theme: theme)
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

    func preferredHeight(forWidth width: CGFloat) -> CGFloat {
        guard !entries.isEmpty else { return 0 }
        var y: CGFloat = 0
        for (i, entry) in entries.enumerated() {
            y += entry.preferredHeight(forWidth: width, hairline: hairlineHeight)
            if i < entries.count - 1 { y += blockSpacing }
        }
        return y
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
        let w = bounds.width
        var y: CGFloat = 0
        for (i, entry) in entries.enumerated() {
            let h = entry.preferredHeight(forWidth: w, hairline: hairlineHeight)
            let target = CGRect(x: 0, y: y, width: w, height: h)
            if entry.view.frame != target {
                entry.view.frame = target
            } else {
                entry.view.layoutSubviews()
            }
            y += h
            if i < entries.count - 1 { y += blockSpacing }
        }
    }
}

// MARK: - Native Attachment Chip & Image Card

@MainActor
private final class IOSAttachmentChipView: UIView {
    private let iconView = UIImageView()
    private let thumbView = UIImageView()
    private let label = UILabel()
    private var onTap: (() -> Void)?
    private var theme: IOSFeedTheme = IOSFeedTheme.of(design: .app, dynamicTypeSize: .large)
    private var hasThumb = false
    private(set) var chipLabel = ""

    override init(frame: CGRect) {
        super.init(frame: frame)
        layer.borderWidth = 1
        iconView.contentMode = .scaleAspectFit
        thumbView.contentMode = .scaleAspectFill
        thumbView.clipsToBounds = true
        thumbView.layer.cornerRadius = 6
        thumbView.layer.cornerCurve = .continuous
        thumbView.isHidden = true
        label.numberOfLines = 1
        label.lineBreakMode = .byTruncatingMiddle
        addSubview(iconView)
        addSubview(thumbView)
        addSubview(label)
        let tap = UITapGestureRecognizer(target: self, action: #selector(tapped))
        addGestureRecognizer(tap)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not drawn from a nib") }

    func configure(
        view: AttachmentView, model: ChatModel, theme: IOSFeedTheme
    ) {
        self.theme = theme
        backgroundColor = theme.raisedColor
        layer.borderColor = theme.hairlineColor.cgColor

        chipLabel = ChatWords.chip(view)
        let (name, detail) = ChatWords.chipParts(view)
        let text = detail.isEmpty ? name : "\(name) · \(detail)"
        label.font = theme.captionFont
        label.textColor = theme.inkMutedColor
        label.text = text

        if case .image(let blob) = view,
           let cg = Thumbnail.made(blob.hash) ?? model.bytes(of: blob).flatMap({ Thumbnail.make($0, hash: blob.hash)?.value })
        {
            hasThumb = true
            thumbView.isHidden = false
            iconView.isHidden = true
            thumbView.image = UIImage(cgImage: cg)
        } else {
            hasThumb = false
            thumbView.isHidden = true
            iconView.isHidden = false
            iconView.image = sfSymbol(ChatWords.chipGlyph(view), pointSize: 12, weight: .medium)
            iconView.tintColor = theme.inkMutedColor
        }

        switch view {
        case .image(let blob), .file(let blob):
            onTap = { [weak model] in model?.open(attachment: blob) }
        case .sentReview(_, let review, let text):
            onTap = { [weak model] in model?.open(round: SentRound(sent: review, text: text)) }
        default:
            onTap = nil
        }

        isAccessibilityElement = true
        accessibilityIdentifier = "chat.attachment"
        accessibilityLabel = chipLabel
        accessibilityTraits = onTap != nil ? .button : .staticText
        setNeedsLayout()
    }

    @objc private func tapped() { onTap?() }

    override func accessibilityActivate() -> Bool {
        guard let onTap else { return false }
        onTap()
        return true
    }

    func preferredSize(maxWidth: CGFloat) -> CGSize {
        let iconW: CGFloat = hasThumb ? 28 : 16
        let h = hasThumb ? 38 : max(28, ceil(theme.captionFont.lineHeight) + 10)
        let maxTextW = max(1, maxWidth - 18 - iconW - 7)
        let textW = min(maxTextW, ceil(label.sizeThatFits(CGSize(width: maxTextW, height: h)).width))
        return CGSize(width: min(maxWidth, 18 + iconW + 7 + textW), height: h)
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        layer.cornerRadius = bounds.height / 2
        layer.borderColor = theme.hairlineColor.cgColor
        if hasThumb {
            thumbView.frame = CGRect(x: 9, y: (bounds.height - 28) / 2, width: 28, height: 28)
            label.frame = CGRect(x: 44, y: 0, width: max(0, bounds.width - 53), height: bounds.height)
        } else {
            iconView.frame = CGRect(x: 9, y: (bounds.height - 16) / 2, width: 16, height: 16)
            label.frame = CGRect(x: 32, y: 0, width: max(0, bounds.width - 41), height: bounds.height)
        }
    }
}

@MainActor
private final class IOSImageCardView: UIView {
    static let boxSize = CGSize(width: 240, height: 170)

    private let frameView = UIView()
    private let imageView = UIImageView()
    private let placeholderIcon = UIImageView()
    private let statusLabel = UILabel()
    private let captionLabel = UILabel()
    private var decodeTask: Task<Void, Never>?
    private var onTap: (() -> Void)?
    private var named = true
    private var theme: IOSFeedTheme = IOSFeedTheme.of(design: .app, dynamicTypeSize: .large)
    private(set) var chipLabel = ""

    override init(frame: CGRect) {
        super.init(frame: frame)
        frameView.clipsToBounds = true
        frameView.layer.cornerCurve = .continuous
        imageView.contentMode = .scaleAspectFit
        placeholderIcon.contentMode = .scaleAspectFit
        statusLabel.textAlignment = .center
        statusLabel.numberOfLines = 2
        captionLabel.numberOfLines = 1
        captionLabel.lineBreakMode = .byTruncatingMiddle
        frameView.addSubview(imageView)
        frameView.addSubview(placeholderIcon)
        frameView.addSubview(statusLabel)
        addSubview(frameView)
        addSubview(captionLabel)
        let tap = UITapGestureRecognizer(target: self, action: #selector(tapped))
        addGestureRecognizer(tap)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not drawn from a nib") }

    deinit {
        decodeTask?.cancel()
    }

    func prepareForReuse() {
        decodeTask?.cancel()
        decodeTask = nil
        imageView.image = nil
    }

    func configure(blob: BlobRef, named: Bool, model: ChatModel, theme: IOSFeedTheme) {
        decodeTask?.cancel()
        decodeTask = nil
        self.named = named
        self.theme = theme
        frameView.backgroundColor = theme.sunkenColor
        frameView.layer.cornerRadius = theme.controlRadius
        chipLabel = ChatWords.chip(.image(blob))
        onTap = { [weak model] in model?.open(attachment: blob) }

        let (name, detail) = ChatWords.chipParts(.image(blob))
        captionLabel.font = theme.captionFont
        captionLabel.textColor = theme.inkMutedColor
        captionLabel.text = detail.isEmpty ? name : "\(name) · \(detail)"
        captionLabel.isHidden = !named

        statusLabel.font = theme.captionFont
        statusLabel.textColor = theme.inkFaintColor
        placeholderIcon.tintColor = theme.inkFaintColor

        if let picture = Thumbnail.made(blob.hash) {
            showPicture(picture)
        } else if let data = model.bytes(of: blob) {
            showWaiting(failed: false, unreadable: false)
            let hash = blob.hash
            decodeTask = Task { @MainActor [weak self] in
                let made = await Task.detached { Thumbnail.make(data, hash: hash)?.value }.value
                guard !Task.isCancelled, let self else { return }
                if let made {
                    self.showPicture(made)
                } else {
                    self.showWaiting(failed: false, unreadable: true)
                }
            }
        } else {
            showWaiting(failed: model.fetchFailed(of: blob), unreadable: false)
        }

        isAccessibilityElement = true
        accessibilityIdentifier = "chat.attachment"
        accessibilityLabel = chipLabel
        accessibilityTraits = .button
    }

    private func showPicture(_ cg: CGImage) {
        imageView.image = UIImage(cgImage: cg)
        imageView.isHidden = false
        placeholderIcon.isHidden = true
        statusLabel.isHidden = true
    }

    private func showWaiting(failed: Bool, unreadable: Bool) {
        imageView.image = nil
        imageView.isHidden = true
        placeholderIcon.isHidden = false
        placeholderIcon.image = sfSymbol(failed ? "arrow.clockwise" : "photo", pointSize: 22, weight: .regular)
        if failed {
            statusLabel.text = String(localized: "Can’t load. Tap to try again.")
            statusLabel.isHidden = false
        } else if unreadable {
            statusLabel.text = String(localized: "No preview")
            statusLabel.isHidden = false
        } else {
            statusLabel.isHidden = true
        }
    }

    @objc private func tapped() { onTap?() }

    override func accessibilityActivate() -> Bool {
        guard let onTap else { return false }
        onTap()
        return true
    }

    func preferredSize() -> CGSize {
        let capH: CGFloat = named ? (5 + ceil(theme.captionFont.lineHeight)) : 0
        return CGSize(width: Self.boxSize.width, height: Self.boxSize.height + capH)
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        frameView.frame = CGRect(origin: .zero, size: Self.boxSize)
        imageView.frame = frameView.bounds
        let iconY: CGFloat = statusLabel.isHidden ? (Self.boxSize.height - 28) / 2 : (Self.boxSize.height - 50) / 2
        placeholderIcon.frame = CGRect(x: (Self.boxSize.width - 28) / 2, y: iconY, width: 28, height: 28)
        statusLabel.frame = CGRect(x: 12, y: iconY + 34, width: Self.boxSize.width - 24, height: 32)
        if named {
            captionLabel.frame = CGRect(
                x: 0, y: Self.boxSize.height + 5, width: Self.boxSize.width,
                height: ceil(theme.captionFont.lineHeight))
        }
    }
}

// MARK: - 1. IOSProseCell

@MainActor
final class IOSProseCell: IOSFeedCell, IOSMessageActionsProviding {
    private(set) var messageActions: IOSMessageActions?

    private enum PartView {
        case text(IOSProseBlockListView)
        case chip(IOSAttachmentChipView)
        case image(IOSImageCardView)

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
                if case .image(let v) = p { v.prepareForReuse() }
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
                    if i < partViews.count {
                        if case .image(let oldImg) = partViews[i] { oldImg.prepareForReuse() }
                        partViews[i].view.removeFromSuperview()
                    }
                    view = IOSProseBlockListView(blockSpacing: 12)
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
                    if case .image(let oldImg) = partViews[i] { oldImg.prepareForReuse() }
                    partViews[i].view.removeFromSuperview()
                }
                if case .image(let blob) = attachment, blob.size <= Thumbnail.sizeLimit {
                    let card = IOSImageCardView()
                    card.configure(blob: blob, named: true, model: model, theme: theme)
                    bodyView.addSubview(card)
                    next.append(.image(card))
                } else {
                    let chip = IOSAttachmentChipView()
                    chip.configure(view: attachment, model: model, theme: theme)
                    bodyView.addSubview(chip)
                    next.append(.chip(chip))
                }
            }
        }
        if partViews.count > parts.count {
            for i in parts.count..<partViews.count {
                if case .text(let v) = partViews[i] { v.prepareForReuse() }
                if case .image(let v) = partViews[i] { v.prepareForReuse() }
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
            case .chip(let v): y += v.preferredSize(maxWidth: width).height
            case .image(let v): y += v.preferredSize().height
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
                let sz = v.preferredSize(maxWidth: width)
                v.frame = CGRect(x: 0, y: y, width: sz.width, height: sz.height)
                y += sz.height
            case .image(let v):
                let sz = v.preferredSize()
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
                makeReported(
                    identifier: "chat.attachment", label: v.chipLabel,
                    view: v, in: self, prefix: prefix, includeGeometry: includeGeometry, into: &out)
            case .image(let v):
                makeReported(
                    identifier: "chat.attachment", label: v.chipLabel,
                    view: v, in: self, prefix: prefix, includeGeometry: includeGeometry, into: &out)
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

@MainActor
private final class IOSAccessibleTapView: UIControl {
    var onActivate: (() -> Void)?

    override init(frame: CGRect) {
        super.init(frame: frame)
        addTarget(self, action: #selector(handleTap), for: .touchUpInside)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not drawn from a nib") }

    @objc private func handleTap() {
        onActivate?()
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
    private let buttonArea = IOSAccessibleTapView()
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
        chevronView.image = sfSymbol("chevron.right", pointSize: 10, weight: .semibold)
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

        buttonArea.isAccessibilityElement = true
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
    private var partViews: [UIView] = []
    private var proseBlocks: [IOSProseBlockListView] = []
    private var chipViews: [IOSAttachmentChipView] = []
    private var imageViews: [IOSImageCardView] = []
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
        captionLabel.numberOfLines = 1
        captionLabel.textAlignment = .right
        bodyView.addSubview(bubble)
        bodyView.addSubview(captionLabel)
    }

    override func prepareForReuse() {
        super.prepareForReuse()
        clearParts()
        closingView?.isHidden = true
        lastClosing = nil
        hasCaption = false
    }

    private func clearParts() {
        for p in proseBlocks { p.prepareForReuse() }
        for img in imageViews { img.prepareForReuse() }
        for v in partViews { v.removeFromSuperview() }
        partViews.removeAll(keepingCapacity: true)
        proseBlocks.removeAll(keepingCapacity: true)
        chipViews.removeAll(keepingCapacity: true)
        imageViews.removeAll(keepingCapacity: true)
    }

    func configure(
        segments: [ProsePart], steered: Bool, landing: FeedLanding? = nil, closing: TurnClosing? = nil,
        model: ChatModel, environment: CellEnvironment, theme: IOSFeedTheme
    ) {
        currentTheme = theme
        messageActions = .message(segments, model: model)
        clearParts()

        bubble.backgroundColor = theme.sunkenColor
        bubble.layer.cornerRadius = theme.controlRadius + 3

        for part in segments {
            switch part {
            case .text(let markdown):
                if !markdown.source.allSatisfy(\.isWhitespace) {
                    let v = IOSProseBlockListView(blockSpacing: 12)
                    v.configure(
                        blocks: markdown.blocks, streaming: false, muted: false,
                        highlighting: environment.codeHighlighting, theme: theme)
                    bubble.addSubview(v)
                    partViews.append(v)
                    proseBlocks.append(v)
                }
            case .attachment(let attachment):
                if case .image(let blob) = attachment, blob.size <= Thumbnail.sizeLimit {
                    let card = IOSImageCardView()
                    card.configure(blob: blob, named: true, model: model, theme: theme)
                    bubble.addSubview(card)
                    partViews.append(card)
                    imageViews.append(card)
                } else {
                    let chip = IOSAttachmentChipView()
                    chip.configure(view: attachment, model: model, theme: theme)
                    bubble.addSubview(chip)
                    partViews.append(chip)
                    chipViews.append(chip)
                }
            }
        }

        captionLabel.font = theme.captionFont
        captionLabel.textColor = theme.inkFaintColor
        if let landing {
            captionLabel.text = landing.state
            hasCaption = true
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

        bodyView.isAccessibilityElement = true
        bodyView.accessibilityIdentifier = reportedIdentifier
        bodyView.accessibilityLabel = steered
            ? "\(ChatWords.spoken(of: segments)), \(String(localized: "steered"))"
            : ChatWords.spoken(of: segments)
        setNeedsLayout()
    }

    private func bubbleMetrics(forWidth width: CGFloat) -> (size: CGSize, partFrames: [CGRect]) {
        let maxBubbleW = max(60, width - 44)
        let maxInnerW = max(20, maxBubbleW - 28)
        var y: CGFloat = 10
        var maxPartW: CGFloat = 0
        var frames: [CGRect] = []
        for (i, v) in partViews.enumerated() {
            let sz: CGSize
            if let prose = v as? IOSProseBlockListView {
                sz = prose.preferredBubbleSize(maxWidth: maxInnerW)
            } else if let chip = v as? IOSAttachmentChipView {
                sz = chip.preferredSize(maxWidth: maxInnerW)
            } else if let card = v as? IOSImageCardView {
                sz = card.preferredSize()
            } else {
                sz = .zero
            }
            frames.append(CGRect(x: 14, y: y, width: sz.width, height: sz.height))
            maxPartW = max(maxPartW, sz.width)
            y += sz.height
            if i < partViews.count - 1 { y += 6 }
        }
        let bubbleW = min(maxBubbleW, maxPartW + 28)
        let bubbleH = y + 10
        return (CGSize(width: bubbleW, height: bubbleH), frames)
    }

    override func preferredBodyHeight(forWidth width: CGFloat) -> CGFloat {
        var h = bubbleMetrics(forWidth: width).size.height
        if hasCaption { h += 6 + ceil(currentTheme.captionFont.lineHeight) }
        h += RowGrid.prose
        if let tv = closingView, !tv.isHidden {
            h += 6 + tv.measureHeight(forWidth: width) + 6
        }
        return h
    }

    override func layoutBody(width: CGFloat) {
        let m = bubbleMetrics(forWidth: width)
        bubble.frame = CGRect(x: max(0, width - m.size.width), y: 0, width: m.size.width, height: m.size.height)
        for (v, f) in zip(partViews, m.partFrames) {
            v.frame = f
        }
        var y = m.size.height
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
        for chip in chipViews {
            makeReported(
                identifier: "chat.attachment", label: chip.chipLabel,
                view: chip, in: self, prefix: prefix, includeGeometry: includeGeometry, into: &out)
        }
        for card in imageViews {
            makeReported(
                identifier: "chat.attachment", label: card.chipLabel,
                view: card, in: self, prefix: prefix, includeGeometry: includeGeometry, into: &out)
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
/// nothing between frames. Drawn still in front of a camera and for a reader
/// who asked for less motion. The Mac's feed draws the same dot.
@MainActor
final class IOSWorkingDotView: UIView {
    static let side: CGFloat = 6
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
                markView.image = UIImage(
                    systemName: "exclamationmark.circle",
                    withConfiguration: UIImage.SymbolConfiguration(pointSize: 11, weight: .semibold))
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
        dotView.frame = CGRect(x: 0, y: 0, width: RowGrid.cell, height: RowGrid.cell)
        markView.frame = dotView.frame
        let textW = max(1, width - RowGrid.text)
        let h = ceil(label.sizeThatFits(CGSize(width: textW, height: .greatestFiniteMagnitude)).height)
        label.frame = CGRect(x: RowGrid.text, y: max(0, (RowGrid.cell - h) / 2), width: textW, height: h)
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
    var glyph: String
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
    /// An agent this row started is at work: the glyph gives way to the
    /// working dot.
    var working = false
    /// Whether the working dot holds still: in front of a camera, or for a
    /// reader who asked for less motion.
    var still = false
}

/// One native UIKit grid line: SF Symbol glyph + vertical rail + `RowLine` header +
/// optional note/quote/tail/detail/below view, with 44pt+ tap target when expandable.
@MainActor
private final class IOSGridLineView: UIControl {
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
    private var headerTapBottom: CGFloat = 0
    /// The touch under way began on the file's name.
    private var onFile = false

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
        addSubview(glyphView)
        addSubview(verbLabel)
        addSubview(subjectLabel)
        addSubview(metaLabel)
        addSubview(chevronView)
        addTarget(self, action: #selector(tapped), for: .touchUpInside)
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
            if let img = below as? IOSImageCardView { img.prepareForReuse() }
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
        glyphView.image = sfSymbol(spec.unresolvedFailure ? "xmark" : spec.glyph, pointSize: 11, weight: .semibold)
        glyphView.tintColor = glyphTint
        if spec.live != nil || spec.working {
            let dot = workingDot ?? {
                let made = IOSWorkingDotView()
                addSubview(made)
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
            let name = spec.pushes ? "chevron.right" : (spec.open ? "chevron.up" : "chevron.down")
            chevronView.image = sfSymbol(name, pointSize: 10, weight: .medium)
            chevronView.tintColor = theme.inkFaintColor
        }

        if let note = spec.note {
            let lbl = noteLabel ?? {
                let l = makeUILabel(font: theme.monoSmallFont, color: theme.inkFaintColor, lines: 1)
                addSubview(l)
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
                addSubview(l)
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

        isAccessibilityElement = true
        accessibilityIdentifier = "chat.row.\(spec.kind)"
        accessibilityLabel = [spec.verb, spec.subject, spec.spokenNote ?? "", spec.meta.string, spec.quote ?? ""]
            .filter { !$0.isEmpty }.joined(separator: ", ")
        accessibilityValue = spec.value ?? (spec.opens ? (spec.open ? "open" : "folded") : nil)
        accessibilityTraits = spec.opens || spec.file != nil ? .button : .staticText
        accessibilityCustomActions = spec.opens && spec.file != nil
            ? [UIAccessibilityCustomAction(name: String(localized: "Open File")) { [weak self] _ in
                self?.openFile() ?? false
            }]
            : nil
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

    override func beginTracking(_ touch: UITouch, with event: UIEvent?) -> Bool {
        guard let spec, spec.opens || spec.file != nil else { return false }
        let pt = touch.location(in: self)
        onFile = spec.file != nil && (!spec.opens || subjectLabel.frame.insetBy(dx: -6, dy: -14).contains(pt))
        return pt.y <= max(RowGrid.cell, headerTapBottom)
    }

    @objc private func tapped() {
        guard let spec else { return }
        if onFile {
            openFile()
        } else if spec.opens {
            spec.toggle?()
        }
    }

    override func accessibilityActivate() -> Bool {
        guard let spec else { return false }
        guard spec.opens else { return openFile() }
        spec.toggle?()
        return true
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
        workingDot?.frame = glyphView.frame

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
        headerTapBottom = y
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
            label: accessibilityLabel,
            value: accessibilityValue,
            view: self,
            in: cell,
            prefix: prefix,
            includeGeometry: includeGeometry,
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
        if let card = belowView as? IOSImageCardView {
            makeReported(
                identifier: "chat.attachment", label: card.chipLabel,
                view: card, in: cell, prefix: prefix, includeGeometry: includeGeometry, into: &out)
        } else if let chip = belowView as? IOSAttachmentChipView {
            makeReported(
                identifier: "chat.attachment", label: chip.chipLabel,
                view: chip, in: cell, prefix: prefix, includeGeometry: includeGeometry, into: &out)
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
    private let prose = IOSProseBlockListView(blockSpacing: 12)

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
    private var inlineProse: IOSProseBlockListView?
    private var inlinePrompt: IOSPromptCell?
    private var inlineFold: IOSFoldLineCell?
    private var inlineRule: IOSRuleCell?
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
    private var lastStill = false

    private func still(_ environment: CellEnvironment) -> Bool {
        environment.photographed || environment.reducesMotion
    }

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
    }

    private func clearInlines() {
        if let p = inlineProse {
            p.prepareForReuse()
            p.removeFromSuperview()
            inlineProse = nil
        }
        if let p = inlinePrompt {
            p.removeFromSuperview()
            inlinePrompt = nil
        }
        if let f = inlineFold {
            f.removeFromSuperview()
            inlineFold = nil
        }
        if let r = inlineRule {
            r.removeFromSuperview()
            inlineRule = nil
        }
    }

    func configure(
        row: Row, model: ChatModel, attachmentRevision: Int,
        environment: CellEnvironment, theme: IOSFeedTheme, live: Activity? = nil,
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
            && lastLive == live && lastStill == still(environment)
        {
            return
        }
        lastLive = live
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

        clearInlines()

        var entries: [(spec: IOSGridLineSpec, below: (view: UIView, height: (CGFloat) -> CGFloat)?)] = []

        if let group = row.group, row.id == group.first {
            let standing = groupState.map(ChatWords.subagentGroupStanding)
            entries.append((IOSGridLineSpec(
                kind: "subagent-group",
                glyph: standing == .needsYou ? "hand.raised" : "arrow.triangle.branch",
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
                    kind: "run", glyph: "square.stack.3d.up", rail: RailJoin(continues: true),
                    verb: words, quiet: true, opens: true, open: open,
                    toggle: { [weak model] in if let run = row.run { model?.toggleRun(run) } }), nil))
                appendKind(
                    row: row, model: model, rail: rail, expanded: expanded, unresolvedFailure: false,
                    opened: opened, environment: environment, theme: theme, openAgent: openAgent, into: &entries)
            case .folded(let counts, let clauses, let kept):
                let words = Self.runWords(row: row, counts: counts, clauses: clauses)
                entries.append((IOSGridLineSpec(
                    kind: "run", glyph: "square.stack.3d.up", rail: kept ? RailJoin(continues: true) : rail,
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
        func glyph(_ phase: CallPhase, _ done: String) -> String {
            switch phase {
            case .denied, .asking: "hand.raised"
            case .cancelled: "nosign"
            case .pending, .running, .succeeded, .failed: done
            }
        }
        func accented(_ phase: CallPhase) -> Bool { row.attention && phase == .asking }

        switch row.kind {
        case .prompt(let text, let steered):
            let p = IOSPromptCell(frame: .zero)
            p.configure(segments: text, steered: steered, model: model, environment: environment, theme: theme)
            bodyView.addSubview(p.bodyView)
            inlinePrompt = p

        case .prose(let parts, let streaming, let workingNote):
            let allBlocks = parts.flatMap { part -> [ProseBlock] in
                if case .text(let md) = part { return md.blocks }
                return []
            }
            let p = IOSProseBlockListView(blockSpacing: 12)
            p.configure(
                blocks: allBlocks, streaming: streaming, muted: workingNote,
                highlighting: environment.codeHighlighting, theme: theme)
            bodyView.addSubview(p)
            inlineProse = p

        case .turnLine, .earlierWork:
            let f = IOSFoldLineCell(frame: .zero)
            f.configure(row: row, host: environment.chatHost, theme: theme) { [weak model] in
                if let turn = row.foldedTurn { model?.toggleTurn(turn, at: row.id) }
            }
            bodyView.addSubview(f.bodyView)
            inlineFold = f

        case .compaction(let before, let after, let automatic, let idle):
            let r = IOSRuleCell(frame: .zero)
            r.configure(
                kind: "compaction",
                text: ChatWords.compaction(before: before, after: after, automatic: automatic, idle: idle),
                theme: theme)
            bodyView.addSubview(r.bodyView)
            inlineRule = r

        case .boundary(let kind, let cause):
            let r = IOSRuleCell(frame: .zero)
            r.configure(kind: "boundary", text: ChatWords.boundary(kind, cause: cause), theme: theme)
            bodyView.addSubview(r.bodyView)
            inlineRule = r

        case .thinking(let text, let open, let durationMs):
            out.append((IOSGridLineSpec(
                kind: "thinking", glyph: "ellipsis", unresolvedFailure: unresolvedFailure, rail: rail,
                verb: ChatWords.thinking(open: open, durationMs: durationMs), quiet: true,
                detail: expanded && !text.isEmpty ? text : nil, detailFace: .text,
                opens: !text.isEmpty, open: expanded, toggle: toggle), nil))

        case .toolCall(let server, let tool, let fact, let state, let result):
            out.append((IOSGridLineSpec(
                kind: "tool", glyph: glyph(state, "wrench.adjustable"), accented: accented(state),
                failed: state == .failed, unresolvedFailure: unresolvedFailure, rail: rail,
                verb: ChatWords.verb(state, row, wants: String(localized: "Wants to use"), doing: String(localized: "Using"), done: String(localized: "Used")),
                subject: server.isEmpty ? tool : "\(server) · \(tool)",
                meta: RowMeta(ChatWords.meta([fact, state == .failed ? String(localized: "failed") : ""], row, verbPhase: state, note: false)),
                quote: denial, detail: expanded && !result.isEmpty ? result : nil,
                opens: !result.isEmpty, open: expanded, toggle: toggle), nil))

        case .child(let action, let name, let host, let kind, let state, let result):
            let verb = switch (action, state) {
            case (.start, .failed): String(localized: "Could not start")
            case (.stop, .failed): String(localized: "Could not stop")
            case (.start, _): ChatWords.verb(state, row, wants: String(localized: "Wants to start"), doing: String(localized: "Starting"), done: String(localized: "Started"))
            case (.stop, _): ChatWords.verb(state, row, wants: String(localized: "Wants to stop"), doing: String(localized: "Stopping"), done: String(localized: "Stopped"))
            }
            let who = name.isEmpty ? String(localized: "a subagent") : name
            let subject = host.isEmpty ? who : String(localized: "\(who) on \(host)")
            if let opened {
                let standing = opened.standing
                out.append((IOSGridLineSpec(
                    kind: "child", glyph: standing == .needsYou ? "hand.raised" : glyph(state, "person.badge.plus"),
                    accented: standing == .needsYou || accented(state), failed: state == .failed,
                    unresolvedFailure: unresolvedFailure, rail: rail, verb: verb, subject: subject,
                    meta: RowMeta(ChatWords.meta([kind], row, verbPhase: state, note: false)).then(standing.words),
                    quote: denial, opens: true, pushes: true, value: standing.words,
                    toggle: { openAgent(opened.agent) }, working: standing.live), nil))
            } else {
                out.append((IOSGridLineSpec(
                    kind: "child", glyph: glyph(state, action == .start ? "person.badge.plus" : "person.badge.minus"),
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
                    kind: "file-change", glyph: glyph(state, "plusminus"), accented: accented(state),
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
                    kind: "command", glyph: glyph(state, "chevron.left.forwardslash.chevron.right"),
                    accented: accented(state), failed: state == .failed, unresolvedFailure: unresolvedFailure,
                    rail: rail, verb: said,
                    meta: RowMeta(ChatWords.meta(meta + [ChatWords.describedState(state, decided: row.decision != nil) ?? ""], row, note: false)),
                    note: ChatWords.commandLine(command), spokenNote: ChatWords.firstLine(command),
                    quote: denial, tail: openedTail, opens: !tail.isEmpty, open: expanded, toggle: toggle), nil))
            } else {
                out.append((IOSGridLineSpec(
                    kind: "command", glyph: glyph(state, "chevron.left.forwardslash.chevron.right"),
                    accented: accented(state), failed: state == .failed, unresolvedFailure: unresolvedFailure,
                    rail: rail,
                    verb: ChatWords.verb(state, row, wants: String(localized: "Wants to run"), doing: String(localized: "Running"), done: String(localized: "Ran")),
                    subject: ChatWords.firstLine(command),
                    meta: RowMeta(ChatWords.meta(meta, row, verbPhase: state, note: false)),
                    quote: denial, tail: openedTail, opens: !tail.isEmpty, open: expanded, toggle: toggle), nil))
            }

        case .explore(let verb, let subject, let state, let result):
            out.append((IOSGridLineSpec(
                kind: "explore", glyph: glyph(state, "magnifyingglass"), accented: accented(state),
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
                    kind: "subagent", glyph: standing == .needsYou ? "hand.raised" : "arrow.triangle.branch",
                    accented: standing == .needsYou, failed: standing == .failed,
                    unresolvedFailure: unresolvedFailure, rail: rail, verb: verb, subject: subject,
                    subjectFace: .text, meta: .standing(standing),
                    detail: standing.live || answer.isEmpty ? nil : answer, detailFace: .text, detailLines: 2,
                    opens: opened != nil, pushes: true, value: standing.words,
                    toggle: { if let opened { openAgent(opened.agent) } }, working: standing.live), nil))
            } else {
                out.append((IOSGridLineSpec(
                    kind: "subagent", glyph: "arrow.triangle.branch", unresolvedFailure: unresolvedFailure,
                    rail: rail, verb: verb, subject: ChatWords.firstLine(description), subjectFace: .text,
                    meta: RowMeta.standing(standing).then(standing.live ? "" : durationMs.map(ChatWords.duration) ?? ""),
                    detail: standing.live || answer.isEmpty ? nil : answer, detailFace: .text,
                    detailLines: expanded ? nil : 2, opens: true, open: expanded, toggle: toggle,
                    working: standing.live), nil))
            }

        case .task(let description, let state, let result, let exitCode):
            out.append((IOSGridLineSpec(
                kind: "task", glyph: glyph(state, "gearshape.2.fill"), failed: state == .failed,
                unresolvedFailure: unresolvedFailure, rail: rail,
                verb: ChatWords.backgroundTask(state, description),
                meta: RowMeta(state == .failed ? exitCode.map { String(localized: "exit \($0)") } ?? "" : ""),
                detail: expanded && !result.isEmpty ? result : nil,
                opens: !result.isEmpty, open: expanded, toggle: toggle), nil))

        case .background(let command, let description, let running, _):
            let said = ChatWords.described(description)
            out.append((IOSGridLineSpec(
                kind: "background", glyph: "play", unresolvedFailure: unresolvedFailure, rail: rail,
                verb: said ?? String(localized: "In background"),
                subject: said == nil ? ChatWords.firstLine(command) : "",
                meta: RowMeta(said == nil
                    ? (running ? String(localized: "running") : String(localized: "finished"))
                    : (running ? String(localized: "in background · running") : String(localized: "in background · finished"))),
                note: said == nil ? nil : ChatWords.commandLine(command),
                spokenNote: said == nil ? nil : ChatWords.firstLine(command)), nil))

        case .image(let image, let path, let generated):
            let below: (view: UIView, height: (CGFloat) -> CGFloat)? = image.map { blob in
                if blob.size <= Thumbnail.sizeLimit {
                    let card = IOSImageCardView()
                    card.configure(blob: blob, named: false, model: model, theme: theme)
                    return (card, { _ in card.preferredSize().height + 4 })
                } else {
                    let chip = IOSAttachmentChipView()
                    chip.configure(view: .image(blob), model: model, theme: theme)
                    return (chip, { w in chip.preferredSize(maxWidth: w).height + 4 })
                }
            }
            out.append((IOSGridLineSpec(
                kind: "image", glyph: "photo", unresolvedFailure: unresolvedFailure, rail: rail,
                verb: generated ? String(localized: "Generated image") : String(localized: "Image"),
                subject: path.isEmpty ? image?.name ?? "" : path,
                meta: RowMeta(image.map { ChatWords.bytes($0.size) } ?? "")), below))

        case .slashOutput(let command, let args, let output):
            out.append((IOSGridLineSpec(
                kind: "slash", glyph: "slash.circle", unresolvedFailure: unresolvedFailure, rail: rail,
                verb: command, subject: args,
                detail: output.isEmpty ? nil : output, detailLines: expanded ? nil : 6,
                opens: !output.isEmpty, open: expanded, toggle: toggle), nil))

        case .ask(let ask):
            appendAsk(ask, rail: rail, expanded: expanded, unresolvedFailure: unresolvedFailure,
                      highlighting: environment.codeHighlighting, theme: theme, toggle: toggle, into: &out)

        case .error(let errorKind, let message, let attempts, let gaveUp):
            let detailed = !errorKind.isEmpty && !message.isEmpty
            out.append((IOSGridLineSpec(
                kind: "error", glyph: "exclamationmark.triangle", failed: true,
                unresolvedFailure: unresolvedFailure, rail: rail,
                verb: errorKind.isEmpty ? ChatWords.firstLine(message) : errorKind,
                meta: RowMeta(attempts <= 1 ? "" : gaveUp ? String(localized: "gave up after \(attempts) tries") : String(localized: "\(attempts) tries")),
                detail: detailed ? message : nil, detailLines: expanded ? nil : 3,
                opens: detailed, open: expanded, toggle: toggle), nil))

        case .modelSwitch(let to, let reason):
            out.append((IOSGridLineSpec(
                kind: "model-switch", glyph: "arrow.left.arrow.right", unresolvedFailure: unresolvedFailure,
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
                kind: "agent-message", glyph: to.isEmpty ? "arrow.turn.down.left" : "arrow.turn.up.right",
                failed: sent == .rejected, unresolvedFailure: unresolvedFailure, rail: rail,
                verb: to.isEmpty ? String(localized: "From") : String(localized: "To"),
                subject: to.isEmpty ? from : to, meta: RowMeta(meta),
                detail: ChatWords.text(of: text).trimmingCharacters(in: .whitespacesAndNewlines),
                detailFace: .text, detailLines: expanded ? nil : 1, opens: true, open: expanded, toggle: toggle), nil))

        case .autoReview(let status, let statusWord, let risk, let rationale, _):
            out.append((IOSGridLineSpec(
                kind: "auto-review", glyph: "checkmark.shield", unresolvedFailure: unresolvedFailure,
                rail: rail, verb: ChatWords.autoReview(status, statusWord),
                meta: RowMeta(risk.isEmpty ? "" : String(localized: "\(risk) risk")),
                detail: expanded && !rationale.isEmpty ? rationale : nil, detailFace: .text,
                opens: !rationale.isEmpty, open: expanded, toggle: toggle), nil))

        case .notice(let reason, let severity, let title, let text):
            let said = ChatWords.notice(reason, title: title, text: text)
            let g: String = switch severity {
            case .error: "exclamationmark.triangle"
            case .warning: "exclamationmark.circle"
            case .info: "info.circle"
            }
            out.append((IOSGridLineSpec(
                kind: "notice", glyph: g, failed: severity == .error, unresolvedFailure: unresolvedFailure,
                rail: rail, verb: said.subject,
                detail: said.rest.isEmpty ? nil : said.rest, detailFace: .text,
                detailLines: expanded ? nil : 3, opens: !said.rest.isEmpty, open: expanded, toggle: toggle), nil))

        case .unrecognized(let what, let summary):
            out.append((IOSGridLineSpec(
                kind: "unrecognized", glyph: "questionmark.square.dashed", unresolvedFailure: unresolvedFailure,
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
                kind: "question", glyph: "questionmark.circle", accented: resolution == .open,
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
                kind: "plan", glyph: "list.bullet.rectangle", accented: open, unresolvedFailure: unresolvedFailure,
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
                kind: "form", glyph: "list.bullet.clipboard", accented: resolution == .open,
                unresolvedFailure: unresolvedFailure, rail: rail, verb: verb,
                subject: resolution == .answered ? server : "",
                detail: expanded && !message.isEmpty ? message : nil, detailFace: .text,
                opens: !message.isEmpty, open: expanded, toggle: toggle), nil))

        case .link(let server, let message, let url, let resolution):
            let verb: String = resolution == .answered ? String(localized: "Opened link from")
                : resolution == .open ? String(localized: "Link from")
                : ChatWords.resolution(resolution, answered: "")
            out.append((IOSGridLineSpec(
                kind: "link", glyph: "link", accented: resolution == .open, unresolvedFailure: unresolvedFailure,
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
                kind: "grant", glyph: "lock", accented: resolution == .open, unresolvedFailure: unresolvedFailure,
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

    private static func fileWords(_ file: FileRow) -> (glyph: String, verb: String, subject: String, meta: RowMeta) {
        switch file.change {
        case .edited: ("plusminus", "", file.path, .change(added: file.added, removed: file.removed))
        case .created(let lines): ("square.and.pencil", String(localized: "Created"), file.path, RowMeta(ChatWords.lines(lines)))
        case .deleted: ("trash", String(localized: "Deleted"), file.path, RowMeta())
        case .moved(let to): ("arrow.right", String(localized: "Moved"), "\(file.path) → \(to)", RowMeta())
        case .writing(let lines): ("square.and.pencil", String(localized: "Writing"), file.path, RowMeta(ChatWords.lines(lines)))
        }
    }

    override func preferredBodyHeight(forWidth width: CGFloat) -> CGFloat {
        var y: CGFloat = 0
        for i in 0..<activeLineCount { y += lines[i].preferredHeight(forWidth: width) }
        if let prose = inlineProse { y += prose.preferredHeight(forWidth: width) + RowGrid.prose }
        if let p = inlinePrompt { y += p.preferredBodyHeight(forWidth: width) }
        if let f = inlineFold { y += f.preferredBodyHeight(forWidth: width) }
        if let r = inlineRule { y += r.preferredBodyHeight(forWidth: width) }
        if let tv = closingView, !tv.isHidden { y += 6 + tv.measureHeight(forWidth: width) + 6 }
        return y
    }

    override func layoutBody(width: CGFloat) {
        var y: CGFloat = 0
        for i in 0..<activeLineCount {
            let line = lines[i]
            let h = line.preferredHeight(forWidth: width)
            let frame = CGRect(x: 0, y: y, width: width, height: h)
            if line.frame != frame { line.frame = frame } else { line.layoutSubviews() }
            y += h
        }
        if let prose = inlineProse {
            let ph = prose.preferredHeight(forWidth: width)
            prose.frame = CGRect(x: 0, y: y, width: width, height: ph)
            y += ph + RowGrid.prose
        }
        if let p = inlinePrompt {
            let h = p.preferredBodyHeight(forWidth: width)
            p.bodyView.frame = CGRect(x: 0, y: y, width: width, height: h)
            p.layoutBody(width: width)
            y += h
        }
        if let f = inlineFold {
            let h = f.preferredBodyHeight(forWidth: width)
            f.bodyView.frame = CGRect(x: 0, y: y, width: width, height: h)
            f.layoutBody(width: width)
            y += h
        }
        if let r = inlineRule {
            let h = r.preferredBodyHeight(forWidth: width)
            r.bodyView.frame = CGRect(x: 0, y: y, width: width, height: h)
            r.layoutBody(width: width)
            y += h
        }
        if let tv = closingView, !tv.isHidden {
            y += 6
            tv.frame = CGRect(x: 0, y: y, width: width, height: tv.measureHeight(forWidth: width))
        }
    }

    override func accessibilityActivate() -> Bool {
        for i in 0..<activeLineCount {
            if lines[i].accessibilityActivate() { return true }
        }
        return false
    }

    override func collectReportedElements(prefix: String?, includeGeometry: Bool, into out: inout [IdentifiedElement]) {
        for i in 0..<activeLineCount {
            lines[i].collectReported(in: self, prefix: prefix, includeGeometry: includeGeometry, into: &out)
        }
        if let p = inlinePrompt { p.collectReportedElements(prefix: prefix, includeGeometry: includeGeometry, into: &out) }
        if let f = inlineFold { f.collectReportedElements(prefix: prefix, includeGeometry: includeGeometry, into: &out) }
        if let r = inlineRule { r.collectReportedElements(prefix: prefix, includeGeometry: includeGeometry, into: &out) }
        if let closing = lastRow?.closing, let tv = closingView, !tv.isHidden {
            makeReported(
                identifier: "chat.row.turn-detail", label: closing.words,
                view: tv, in: self, prefix: prefix, includeGeometry: includeGeometry, into: &out)
        }
        // The step running now, for a reader to tell the agent is at work.
        if lastLive != nil, activeLineCount > 0 {
            makeReported(
                identifier: "chat.live", label: lines[0].accessibilityLabel ?? "",
                view: lines[0], in: self, prefix: prefix, includeGeometry: includeGeometry, into: &out)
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
    func readFile(_ link: FileLink) async -> Result<FilePage, RuntimeFailure> { .failure(RuntimeFailure("no")) }
    func openOverview(_ comparison: Comparison) async -> Result<Overview, RuntimeFailure> {
        .failure(RuntimeFailure("preview"))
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
