import AmuxAppCore
import AmuxMirror
import AmuxValues
import AmuxWords
import AppKit
import Observation

/// The sizes the main window is laid out with, in one place so the frame,
/// the windows on it and their bars line up.
enum Metrics {
    static let rail: CGFloat = 52
    static let railButton: CGFloat = 36
    static let gap: CGFloat = 6
    static let titleRow: CGFloat = 48
    static let windowButtonsInset: CGFloat = 17
    static let windowButtons: CGFloat = 80
    static let bar: CGFloat = 44
    static let sidebar: CGFloat = 256
    static let sidebarRange: ClosedRange<CGFloat> = 220...420
    static let inspector: CGFloat = 520
    static let inspectorRange: ClosedRange<CGFloat> = 340...900
    static let reading: CGFloat = 736
    static let gutter: CGFloat = 32
    static let control: CGFloat = 28
    static let send: CGFloat = 28
}

/// Shared observable window environment for pure-AppKit Mac screens, replacing
/// SwiftUI's `EnvironmentValues.codeSize` and `EnvironmentValues.keys`.
@MainActor
@Observable
public final class MacEnvironment {
    public static let current = MacEnvironment()

    public var codeSize: Double = CodeSize.usual
    public var keys: FocusFollower<KeysTarget>? = nil

    public init() {}
}

/// Pure-AppKit colour palette for the Mac app.
enum Palette {
    static let nsFrame = MacPalette.frame
    static let nsContent = MacPalette.content
    static let nsSidebar = MacPalette.sidebar
    static let nsEdge = MacPalette.edge
    static let nsRaised = MacPalette.raised
    static let nsCard = MacPalette.card
    static let nsWell = MacPalette.well
    static let nsInset = MacPalette.inset
    static let nsLine = MacPalette.line
    static let nsRule = MacPalette.rule
    static let nsHover = MacPalette.hover
    static let nsPressed = MacPalette.pressed
    static let nsChip = MacPalette.chip
    static let nsSelection = MacPalette.selection
    static let nsSelectionRing = MacPalette.selectionRing
    static let nsMark = MacPalette.mark
    static let nsMarkRead = MacPalette.markRead

    static let nsText = MacPalette.text
    static let nsTextSecondary = MacPalette.textSecondary
    static let nsTextTertiary = MacPalette.textTertiary
    static let nsTextQuaternary = MacPalette.textQuaternary
    static let nsProse = MacPalette.prose

    static let nsAccent = MacPalette.accent
    static let nsPrimary = MacPalette.primary
    static let nsOnPrimary = MacPalette.onPrimary
    static let nsWorking = MacPalette.working
    static let nsYou = MacPalette.you
    static let nsQuestion = MacPalette.question
    static let nsDone = MacPalette.done
    static let nsFailure = MacPalette.failure
    static let nsNearlyOut = MacPalette.nearlyOut
    static let nsNearlyOutFill = MacPalette.nearlyOutFill
    static let nsCaution = MacPalette.caution
    static let nsAdded = MacPalette.added
    static let nsRemoved = MacPalette.removed

    static func nsSyntax(_ kind: TokenKind) -> NSColor? {
        switch kind {
        case .plain, .variable: nil
        case .keyword: nsSyntaxKeyword
        case .string: nsSyntaxString
        case .number, .constant, .parameter, .attribute: nsSyntaxNumber
        case .type, .module, .receiver: nsSyntaxType
        case .function: nsSyntaxFunction
        case .comment: nsSyntaxComment
        case .property, .tag: nsSyntaxProperty
        case .operator, .escape: nsSyntaxOperator
        case .punctuation: nsSyntaxPunctuation
        case .inserted: nsAdded
        case .deleted: nsRemoved
        }
    }

    private static let nsSyntaxKeyword = MacPalette.dynamic(light: 0xA626A4, dark: 0xC678DD)
    private static let nsSyntaxString = MacPalette.dynamic(light: 0x1F7220, dark: 0x98C379)
    private static let nsSyntaxNumber = MacPalette.dynamic(light: 0xAE3F00, dark: 0xD8905A)
    private static let nsSyntaxType = MacPalette.dynamic(light: 0x885A01, dark: 0xE5C07B)
    private static let nsSyntaxFunction = MacPalette.dynamic(light: 0x2859D7, dark: 0x61AFEF)
    private static let nsSyntaxComment = MacPalette.dynamic(light: 0x62626A, dark: 0x898E98)
    private static let nsSyntaxProperty = MacPalette.dynamic(light: 0xBB233E, dark: 0xE06C75)
    private static let nsSyntaxOperator = MacPalette.dynamic(light: 0x006A87, dark: 0x56B6C2)
    private static let nsSyntaxPunctuation = MacPalette.dynamic(light: 0x5E5E66, dark: 0xABB2BF)

    static func nsTint(_ repository: Repository) -> NSColor {
        MacPalette.tint(repository)
    }

    static func nsBrand(_ provider: String) -> NSColor? {
        MacPalette.brand(provider)
    }
}

/// What an icon shows: one of the app's own icons (`AmuxIcon`), or the mark of
/// an agent program.
enum Glyph: Hashable {
    case icon(AmuxIcon)
    case provider(String)
}

@MainActor
enum ProviderMark {
    static func glyph(_ provider: String) -> Glyph? {
        ProviderMarks.has(provider) ? .provider(provider) : nil
    }
}

/// The icons and marks as cached `NSImage`s, drawn from vector paths at any
/// size and scale.
@MainActor
enum Icons {
    private static var images: [String: NSImage] = [:]

    static func image(_ icon: AmuxIcon, solid: Bool = false) -> NSImage {
        kept("\(icon.rawValue)|\(solid)") {
            NSImage(size: NSSize(width: AmuxIcon.side, height: AmuxIcon.side), flipped: true) { rect in
                guard let context = NSGraphicsContext.current?.cgContext else { return false }
                icon.draw(in: context, side: rect.width, ink: NSColor.black.cgColor, solid: solid)
                return true
            }
        }
    }

    static func nsImage(_ icon: AmuxIcon, size: CGFloat) -> NSImage {
        kept("\(icon.rawValue)@\(Int((size * 10).rounded()))") {
            NSImage(size: NSSize(width: size, height: size), flipped: true) { rect in
                guard let context = NSGraphicsContext.current?.cgContext else { return false }
                icon.draw(in: context, side: rect.width, ink: NSColor.black.cgColor)
                return true
            }
        }
    }

    static func mark(_ provider: String, coloured: Bool = false) -> NSImage {
        let image = kept("provider-\(provider)|\(coloured)") {
            ProviderMarks.has(provider)
                ? NSImage(size: NSSize(width: ProviderMarks.side, height: ProviderMarks.side), flipped: true) { _ in
                    guard let context = NSGraphicsContext.current?.cgContext else { return false }
                    return ProviderMarks.draw(
                        provider, in: context, side: ProviderMarks.side, ink: NSColor.black.cgColor)
                } : NSImage()
        }
        image.isTemplate = !coloured
        return image
    }

    private static func kept(_ key: String, _ make: () -> NSImage) -> NSImage {
        if let image = images[key] { return image }
        let image = make()
        image.isTemplate = true
        images[key] = image
        return image
    }

    /// Draws an icon in a flipped view in `tint`, centred in its box.
    static func draw(_ image: NSImage, in box: NSRect, tint: NSColor) {
        let size = image.size
        guard let context = NSGraphicsContext.current?.cgContext, size.width > 0, size.height > 0 else { return }
        let scale = min(1, box.width / size.width, box.height / size.height)
        let drawn = NSSize(width: size.width * scale, height: size.height * scale)
        var rect = NSRect(
            x: box.midX - drawn.width / 2, y: box.midY - drawn.height / 2, width: drawn.width, height: drawn.height)
        guard rect.width > 0, rect.height > 0,
            let mask = image.cgImage(forProposedRect: &rect, context: NSGraphicsContext.current, hints: nil)
        else { return }
        context.saveGState()
        defer { context.restoreGState() }
        context.translateBy(x: 0, y: rect.minY + rect.maxY)
        context.scaleBy(x: 1, y: -1)
        context.clip(to: rect, mask: mask)
        tint.setFill()
        context.fill(rect)
    }
}

// MARK: - Shared Pure-AppKit Chrome Views

/// Renders a `Glyph` (`AmuxIcon` or provider mark) with crisp vector tinting
/// and automatic Dark/Light Aqua refresh.
final class MacIconView: MacView {
    var glyph: Glyph {
        didSet { if glyph != oldValue { needsDisplay = true } }
    }
    var iconSize: CGFloat {
        didSet {
            if iconSize != oldValue {
                invalidateIntrinsicContentSize()
                needsDisplay = true
            }
        }
    }
    var tint: NSColor {
        didSet { needsDisplay = true }
    }
    var brand: Bool {
        didSet { if brand != oldValue { needsDisplay = true } }
    }
    var solid: Bool {
        didSet { if solid != oldValue { needsDisplay = true } }
    }
    var optical: Bool {
        didSet { if optical != oldValue { needsDisplay = true } }
    }

    init(
        _ icon: AmuxIcon,
        size: CGFloat = 14,
        tint: NSColor = Palette.nsText,
        optical: Bool = true,
        solid: Bool = false
    ) {
        self.glyph = .icon(icon)
        self.iconSize = size
        self.tint = tint
        self.brand = false
        self.solid = solid
        self.optical = optical
        super.init(frame: NSRect(x: 0, y: 0, width: size, height: size))
        translatesAutoresizingMaskIntoConstraints = false
        setAccessibilityElement(false)
    }

    init(
        _ glyph: Glyph,
        size: CGFloat = 14,
        tint: NSColor = Palette.nsText,
        brand: Bool = false,
        optical: Bool = true,
        solid: Bool = false
    ) {
        self.glyph = glyph
        self.iconSize = size
        self.tint = tint
        self.brand = brand
        self.solid = solid
        self.optical = optical
        super.init(frame: NSRect(x: 0, y: 0, width: size, height: size))
        translatesAutoresizingMaskIntoConstraints = false
        setAccessibilityElement(false)
    }

    override var intrinsicContentSize: NSSize {
        NSSize(width: iconSize, height: iconSize)
    }

    override func applyAppearance() {
        super.applyAppearance()
        needsDisplay = true
    }

    private var drop: CGFloat {
        guard optical else { return 0 }
        if iconSize <= 14 { return max(0, (iconSize - 10) * 0.25) }
        return iconSize <= 16 ? 1 : 0
    }

    override func draw(_ dirtyRect: NSRect) {
        let box = NSRect(
            x: (bounds.width - iconSize) / 2,
            y: (bounds.height - iconSize) / 2 + drop,
            width: iconSize,
            height: iconSize
        )
        switch glyph {
        case .icon(let icon):
            let img = Icons.image(icon, solid: solid)
            Icons.draw(img, in: box, tint: tint)
        case .provider(let provider) where brand && ProviderMarks.spotted(provider):
            let img = Icons.mark(provider, coloured: true)
            img.draw(in: box)
        case .provider(let provider):
            let img = Icons.mark(provider, coloured: false)
            let colour = (brand ? Palette.nsBrand(provider) : nil) ?? tint
            Icons.draw(img, in: box, tint: colour)
        }
    }
}

/// Borderless 28×26 icon button for bars (`BarButton` replacement).
final class MacBarButton: MacView {
    private let button: MacButton
    private let iconView: MacIconView

    var symbol: AmuxIcon {
        didSet { iconView.glyph = .icon(symbol) }
    }
    var active: Bool = false {
        didSet { updateStyle() }
    }
    var isEnabled: Bool = true {
        didSet {
            button.isEnabled = isEnabled
            updateStyle()
        }
    }
    var helpText: String? {
        didSet {
            button.toolTip = helpText
            if let helpText { button.setAccessibilityLabel(helpText) }
        }
    }
    var onClick: (@MainActor () -> Void)? {
        get { button.onClick }
        set { button.onClick = newValue }
    }

    init(
        symbol: AmuxIcon,
        help: String,
        active: Bool = false,
        size: CGFloat = 16,
        disabled: Bool = false,
        action: @escaping @MainActor () -> Void = {}
    ) {
        self.symbol = symbol
        self.active = active
        self.isEnabled = !disabled
        self.iconView = MacIconView(
            symbol, size: size,
            tint: active ? Palette.nsText : Palette.nsTextSecondary,
            optical: false
        )
        let holder = NSView()
        holder.translatesAutoresizingMaskIntoConstraints = false
        holder.addSubview(iconView)
        iconView.center(in: holder)
        self.button = MacButton(label: help, help: help, cornerRadius: Radius.row, content: holder)
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        button.isEnabled = !disabled
        button.onClick = action
        addPinnedSubview(button)
        constrainSize(width: 28, height: 26)
        updateStyle()
    }

    private func updateStyle() {
        iconView.tint = active ? Palette.nsText : Palette.nsTextSecondary
        iconView.alphaValue = isEnabled ? 1 : 0.4
    }
}

/// The Mac window's pill button (`PillButtonStyle` & `AccentButtonStyle`
/// replacement): prominent (ink-filled), accent (blue-filled), destructive,
/// or quiet neutral fill.
final class MacPillButton: MacView {
    enum Style: Equatable {
        case quiet
        case prominent
        case accent
        case destructive
        case prominentDestructive
    }

    private let button: MacButton
    private let label: MacLabel
    var style: Style {
        didSet { applyStyle() }
    }
    var small: Bool
    var joined: Bool
    var title: String {
        didSet {
            label.stringValue = title
            button.setAccessibilityLabel(title)
        }
    }
    var isEnabled: Bool {
        get { button.isEnabled }
        set {
            button.isEnabled = newValue
            applyStyle()
        }
    }
    var onClick: (@MainActor () -> Void)? {
        get { button.onClick }
        set { button.onClick = newValue }
    }

    init(
        _ title: String,
        style: Style = .quiet,
        small: Bool = false,
        joined: Bool = false,
        help: String? = nil,
        action: @escaping @MainActor () -> Void = {}
    ) {
        self.title = title
        self.style = style
        self.small = small
        self.joined = joined
        let weight: NSFont.Weight = (style == .prominent || style == .accent || style == .prominentDestructive) ? .medium : .regular
        self.label = MacLabel(title, size: small ? .meta : .body, weight: weight, lines: 1)
        let holder = NSView()
        holder.translatesAutoresizingMaskIntoConstraints = false
        holder.addSubview(label)
        let hPad: CGFloat = small ? 10 : 12
        NSLayoutConstraint.activate([
            label.leadingAnchor.constraint(equalTo: holder.leadingAnchor, constant: hPad),
            label.trailingAnchor.constraint(equalTo: holder.trailingAnchor, constant: -hPad),
            label.centerYAnchor.constraint(equalTo: holder.centerYAnchor),
        ])
        let radius = small ? Radius.row : Radius.control
        self.button = MacButton(label: title, help: help, cornerRadius: radius, content: holder)
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        button.onClick = action
        addPinnedSubview(button)
        constrainSize(height: small ? 24 : 28)
        if joined {
            button.layer?.maskedCorners = [.layerMinXMinYCorner, .layerMinXMaxYCorner]
        }
        applyStyle()
    }

    override func applyAppearance() {
        super.applyAppearance()
        applyStyle()
    }

    private func applyStyle() {
        switch style {
        case .quiet:
            label.textColor = Palette.nsText
            button.normalFill = Palette.nsText.withAlphaComponent(0.065)
            button.hoverFill = Palette.nsText.withAlphaComponent(0.10)
            button.pressedFill = Palette.nsText.withAlphaComponent(0.14)
        case .prominent:
            label.textColor = Palette.nsOnPrimary
            button.normalFill = Palette.nsPrimary
            button.hoverFill = Palette.nsPrimary.withAlphaComponent(0.85)
            button.pressedFill = Palette.nsPrimary.withAlphaComponent(0.75)
        case .accent:
            label.textColor = .white
            button.normalFill = Palette.nsAccent
            button.hoverFill = Palette.nsAccent.withAlphaComponent(0.85)
            button.pressedFill = Palette.nsAccent.withAlphaComponent(0.75)
        case .destructive:
            label.textColor = Palette.nsFailure
            button.normalFill = Palette.nsText.withAlphaComponent(0.065)
            button.hoverFill = Palette.nsText.withAlphaComponent(0.10)
            button.pressedFill = Palette.nsText.withAlphaComponent(0.14)
        case .prominentDestructive:
            label.textColor = .white
            button.normalFill = Palette.nsFailure
            button.hoverFill = Palette.nsFailure.withAlphaComponent(0.85)
            button.pressedFill = Palette.nsFailure.withAlphaComponent(0.75)
        }
    }
}

/// Top bar across a column inside the panel (`WindowBar` replacement).
final class MacWindowBar: MacView {
    let contentStack: MacHStackView
    private let hairline = MacHairlineView(axis: .horizontal)

    init(leading: CGFloat = 12, rule: Bool = true, arrangedSubviews: [NSView] = []) {
        self.contentStack = MacHStackView(
            spacing: 6,
            alignment: .centerY,
            insets: NSEdgeInsets(top: 0, left: leading, bottom: 0, right: 8),
            arrangedSubviews: arrangedSubviews
        )
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        constrainSize(height: Metrics.bar)
        addPinnedSubview(contentStack)
        if rule {
            addSubview(hairline)
            NSLayoutConstraint.activate([
                hairline.leadingAnchor.constraint(equalTo: leadingAnchor),
                hairline.trailingAnchor.constraint(equalTo: trailingAnchor),
                hairline.bottomAnchor.constraint(equalTo: bottomAnchor),
            ])
        }
    }
}

/// Draggable column divider (`ColumnEdge` replacement): 1 pt hairline or
/// `Metrics.gap`, with an 8 pt hit strip and column-resize cursor.
final class MacColumnEdge: MacView {
    var getWidth: () -> CGFloat
    var setWidth: (CGFloat) -> Void
    let range: ClosedRange<CGFloat>
    let trailing: Bool
    private let line = MacHairlineView(axis: .vertical)
    private var dragStartX: CGFloat?
    private var dragStartWidth: CGFloat = 0

    init(
        range: ClosedRange<CGFloat>,
        trailing: Bool = false,
        gap: Bool = false,
        getWidth: @escaping () -> CGFloat,
        setWidth: @escaping (CGFloat) -> Void
    ) {
        self.range = range
        self.trailing = trailing
        self.getWidth = getWidth
        self.setWidth = setWidth
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        constrainSize(width: gap ? Metrics.gap : 1)
        if !gap {
            addPinnedSubview(line)
        }
    }

    override func hitTest(_ point: NSPoint) -> NSView? {
        let local = convert(point, from: superview)
        return bounds.insetBy(dx: -4, dy: 0).contains(local) ? self : nil
    }

    override func resetCursorRects() {
        addCursorRect(bounds.insetBy(dx: -4, dy: 0), cursor: .resizeLeftRight)
    }

    override func mouseDown(with event: NSEvent) {
        dragStartX = NSEvent.mouseLocation.x
        dragStartWidth = getWidth()
    }

    override func mouseDragged(with event: NSEvent) {
        guard let startX = dragStartX else { return }
        let delta = NSEvent.mouseLocation.x - startX
        let moved = trailing ? -delta : delta
        let next = min(max(dragStartWidth + moved, range.lowerBound), range.upperBound)
        setWidth(next)
    }

    override func mouseUp(with event: NSEvent) {
        dragStartX = nil
    }
}

/// Plain hover row in a sidebar (`SidebarAction` replacement).
final class MacSidebarAction: MacView {
    private let button: MacButton
    private let iconView: MacIconView
    private let titleLabel: MacLabel
    private let countLabel: MacLabel
    private let shortcutLabel: MacLabel
    private var hasShortcut = false

    var onClick: (@MainActor () -> Void)? {
        get { button.onClick }
        set { button.onClick = newValue }
    }

    init(
        symbol: AmuxIcon,
        title: String,
        shortcut: String? = nil,
        count: Int? = nil,
        action: @escaping @MainActor () -> Void = {}
    ) {
        self.iconView = MacIconView(symbol, size: 16, tint: Palette.nsTextSecondary)
        self.titleLabel = MacLabel(title, size: .body, color: Palette.nsText, lines: 1)
        self.countLabel = MacLabel(
            count.map(String.init) ?? "", size: .caption, digits: true, color: Palette.nsTextTertiary, lines: 1)
        self.shortcutLabel = MacLabel(shortcut ?? "", size: .caption, color: Palette.nsTextTertiary, lines: 1)
        self.hasShortcut = shortcut != nil

        let spacer = NSView()
        spacer.translatesAutoresizingMaskIntoConstraints = false
        spacer.setContentHuggingPriority(.defaultLow, for: .horizontal)

        let iconBox = NSView()
        iconBox.translatesAutoresizingMaskIntoConstraints = false
        iconBox.constrainSize(width: 14, height: 16)
        iconBox.addSubview(iconView)
        iconView.center(in: iconBox)

        let row = MacHStackView(
            spacing: 6,
            alignment: .centerY,
            insets: NSEdgeInsets(top: 0, left: 6, bottom: 0, right: 8),
            arrangedSubviews: [iconBox, titleLabel, spacer, countLabel, shortcutLabel]
        )
        self.button = MacButton(label: title, cornerRadius: Radius.row, content: row)
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        countLabel.isHidden = count == nil
        shortcutLabel.isHidden = true
        button.onClick = action
        button.onHoverChanged = { [weak self] hovering in
            guard let self else { return }
            self.shortcutLabel.isHidden = !(self.hasShortcut && hovering)
        }
        addPinnedSubview(button)
        constrainSize(height: 30)
    }

    func update(title: String, count: Int?) {
        titleLabel.stringValue = title
        button.setAccessibilityLabel(title)
        if let count {
            countLabel.stringValue = "\(count)"
            countLabel.isHidden = false
        } else {
            countLabel.isHidden = true
        }
    }
}

/// Section heading in a sidebar (`SectionTitle` replacement).
final class MacSectionTitle: MacView {
    private let label: MacLabel

    init(_ text: String, first: Bool = false) {
        self.label = MacLabel(text, size: .caption, weight: .semibold, color: Palette.nsTextTertiary, lines: 1)
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        addSubview(label)
        NSLayoutConstraint.activate([
            label.leadingAnchor.constraint(equalTo: leadingAnchor, constant: 6),
            label.trailingAnchor.constraint(lessThanOrEqualTo: trailingAnchor),
            label.topAnchor.constraint(equalTo: topAnchor, constant: first ? 8 : 16),
            label.bottomAnchor.constraint(equalTo: bottomAnchor, constant: -4),
        ])
    }

    var text: String {
        get { label.stringValue }
        set { label.stringValue = newValue }
    }
}

/// Accent attention dot (`NeedsYouMark` replacement).
final class MacNeedsYouDot: MacView {
    private let dotSize: CGFloat

    init(size: CGFloat = 7) {
        self.dotSize = size
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        constrainSize(width: size, height: size)
        layer?.cornerRadius = size / 2
        setAccessibilityElement(false)
        applyAppearance()
    }

    override func applyAppearance() {
        super.applyAppearance()
        layer?.backgroundColor = resolvedCGColor(Palette.nsYou)
    }
}

/// Button that presents an `NSMenu` anchored at its bottom-leading edge.
final class MacMenuButton: MacView {
    let button: MacButton
    var buildMenu: (@MainActor () -> NSMenu?)?

    var isEnabled: Bool {
        get { button.isEnabled }
        set { button.isEnabled = newValue }
    }

    init(
        label: String,
        help: String? = nil,
        cornerRadius: CGFloat = Radius.row,
        content: NSView,
        buildMenu: (@MainActor () -> NSMenu?)? = nil
    ) {
        self.button = MacButton(label: label, help: help, cornerRadius: cornerRadius, content: content)
        self.buildMenu = buildMenu
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        button.onClick(owner: self) { view in
            guard let menu = view.buildMenu?() else { return }
            let origin = NSPoint(x: 0, y: view.bounds.height + 2)
            menu.popUp(positioning: nil, at: origin, in: view)
        }
        addPinnedSubview(button)
    }
}

/// Closure-backed target for `NSMenuItem`s built imperatively from `Offer` /
/// `DeskOffer`.
@MainActor
final class MenuActionBox: NSObject {
    private let run: @MainActor () -> Void

    init(_ run: @escaping @MainActor () -> Void) {
        self.run = run
        super.init()
    }

    @objc func invoke(_ sender: Any?) {
        run()
    }
}

private nonisolated(unsafe) var menuActionBoxKey: UInt8 = 0

extension NSMenuItem {
    /// Creates an `NSMenuItem` backed by a `@MainActor` closure.
    @MainActor
    convenience init(
        title: String,
        keyEquivalent: String = "",
        modifiers: NSEvent.ModifierFlags = [],
        image: NSImage? = nil,
        enabled: Bool = true,
        state: NSControl.StateValue = .off,
        toolTip: String? = nil,
        action: @escaping @MainActor () -> Void
    ) {
        let box = MenuActionBox(action)
        self.init(title: title, action: #selector(MenuActionBox.invoke(_:)), keyEquivalent: keyEquivalent)
        self.target = box
        self.keyEquivalentModifierMask = modifiers
        self.image = image
        self.isEnabled = enabled
        self.state = state
        self.toolTip = toolTip
        objc_setAssociatedObject(self, &menuActionBoxKey, box, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
    }
}
