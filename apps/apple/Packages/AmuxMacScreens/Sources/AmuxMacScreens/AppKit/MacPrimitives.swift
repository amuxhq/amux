import AmuxValues
import AmuxWords
import AppKit
import QuartzCore

/// The window's colours as `NSColor`s that follow light and dark.
enum MacPalette {
    static let frame = dynamic(light: 0xF0F0F1, dark: 0x0E0E0E)
    static let content = dynamic(light: 0xFCFCFC, dark: 0x000000)
    static let sidebar = dynamic(light: 0xF8F8F9, dark: 0x060606)
    static let edge = dynamic(light: 0x000000, dark: 0xFFFFFF, alpha: (0.08, 0.07))
    static let raised = dynamic(light: 0xFFFFFF, dark: 0x0E0E0E)
    static let card = dynamic(light: 0xFFFFFF, dark: 0x131313)
    static let well = dynamic(light: 0xEBEBED, dark: 0x1E1E1E)
    static let inset = dynamic(light: 0xF5F5F6, dark: 0x0A0A0A)
    static let line = dynamic(light: 0x000000, dark: 0xFFFFFF, alpha: (0.08, 0.08))
    static let rule = dynamic(light: 0x000000, dark: 0xFFFFFF, alpha: (0.16, 0.2))
    static let hover = dynamic(light: 0x000000, dark: 0xFFFFFF, alpha: (0.045, 0.06))
    static let pressed = dynamic(light: 0x000000, dark: 0xFFFFFF, alpha: (0.08, 0.1))
    static let chip = dynamic(light: 0x000000, dark: 0xFFFFFF, alpha: (0.07, 0.11))
    static let selection = dynamic(light: 0xFFFFFF, dark: 0xFFFFFF, alpha: (1, 0.12))
    static let selectionRing = dynamic(light: 0x000000, dark: 0xFFFFFF, alpha: (0.08, 0.08))

    static let text = dynamic(light: 0x18181B, dark: 0xF5F5F5)
    static let textSecondary = dynamic(light: 0x71717B, dark: 0xA1A1A1)
    static let textTertiary = dynamic(light: 0xA1A1AA, dark: 0x737373)
    static let textQuaternary = dynamic(light: 0xC4C4CA, dark: 0x4A4A4A)
    static let prose = dynamic(light: 0x18181B, dark: 0xF5F5F5, alpha: (0.9, 0.9))

    static let accent = dynamic(light: 0x2563EB, dark: 0x3E7BEE)
    static let primary = text
    static let onPrimary = content
    static let working = textSecondary
    static let you = dynamic(light: 0x2563EB, dark: 0x6EA8FE)
    static let question = you
    static let done = dynamic(light: 0x15803D, dark: 0x4ADE80)
    static let failure = dynamic(light: 0xDC2626, dark: 0xF26B6B)
    static let nearlyOut = dynamic(light: 0x9A6700, dark: 0xF5B83D)
    static let nearlyOutFill = dynamic(light: 0xE0A20B, dark: 0xF5B83D)
    static let caution = dynamic(light: 0xC2410C, dark: 0xF08A4B)
    static let added = dynamic(light: 0x087F51, dark: 0x3DBE7E)
    static let removed = dynamic(light: 0xCB3544, dark: 0xE05561)

    static let mark = dynamic(light: 0x18181B, dark: 0xFFFFFF, alpha: (0.17, 0.17))
    static let markRead = dynamic(light: 0x18181B, dark: 0xFFFFFF, alpha: (0.6, 0.62))

    static func tint(_ repository: Repository) -> NSColor {
        let hex = repository.colour
        return NSColor(
            srgbRed: CGFloat((hex >> 16) & 0xFF) / 255,
            green: CGFloat((hex >> 8) & 0xFF) / 255,
            blue: CGFloat(hex & 0xFF) / 255,
            alpha: 1
        )
    }

    static func brand(_ provider: String) -> NSColor? {
        guard let rgb = ProviderMarks.brand(provider) else { return nil }
        return NSColor(
            srgbRed: CGFloat((rgb >> 16) & 0xFF) / 255,
            green: CGFloat((rgb >> 8) & 0xFF) / 255,
            blue: CGFloat(rgb & 0xFF) / 255,
            alpha: 1
        )
    }

    static func dynamic(light: Int, dark: Int, alpha: (CGFloat, CGFloat) = (1, 1)) -> NSColor {
        NSColor(name: nil) { appearance in
            let isDark = appearance.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua
            let hex = isDark ? dark : light
            return NSColor(
                srgbRed: CGFloat((hex >> 16) & 0xFF) / 255,
                green: CGFloat((hex >> 8) & 0xFF) / 255,
                blue: CGFloat(hex & 0xFF) / 255,
                alpha: isDark ? alpha.1 : alpha.0
            )
        }
    }
}

/// Non-editable AppKit label bound to the Mac app's bundled `Faces` and
/// `MacPalette`.
class MacLabel: NSTextField {
    override class var cellClass: AnyClass? {
        get { MiddleTextCell.self }
        set {}
    }

    init(
        _ text: String = "",
        size: TextSize = .body,
        weight: NSFont.Weight = .regular,
        mono: Bool = false,
        italic: Bool = false,
        digits: Bool = false,
        color: NSColor = MacPalette.text,
        lines: Int = 1,
        lineBreakMode: NSLineBreakMode = .byTruncatingTail,
        alignment: NSTextAlignment = .natural,
        selectable: Bool = false
    ) {
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        stringValue = text
        isEditable = false
        isSelectable = selectable
        isBordered = false
        drawsBackground = false
        font = mono
            ? Faces.mono(size, weight: weight, italic: italic)
            : Faces.ui(size, weight: weight, italic: italic, digits: digits)
        textColor = color
        maximumNumberOfLines = lines
        cell?.lineBreakMode = lineBreakMode
        cell?.truncatesLastVisibleLine = lines != 0
        self.alignment = alignment
        if lines == 0 {
            cell?.wraps = true
            setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        }
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("init(coder:) is not supported")
    }

    /// Text that wraps is as tall as its width makes it, which the views
    /// around it that measured it need to know.
    override func setFrameSize(_ newSize: NSSize) {
        let changed = newSize.width != frame.width
        super.setFrameSize(newSize)
        guard changed, maximumNumberOfLines != 1 else { return }
        invalidateIntrinsicContentSize()
        var above = superview
        while let view = above {
            (view as? any WrappedTextHost)?.wrappedTextChanged()
            above = view.superview
        }
    }

    /// Attributed text with no paragraph style of its own is laid out by
    /// AppKit's default one, which ignores the label's alignment and how it
    /// breaks its lines; it is given the label's here.
    override var attributedStringValue: NSAttributedString {
        get { super.attributedStringValue }
        set {
            let paragraph = NSMutableParagraphStyle()
            paragraph.alignment = alignment
            if maximumNumberOfLines == 1, let cell { paragraph.lineBreakMode = cell.lineBreakMode }
            let styled = NSMutableAttributedString(attributedString: newValue)
            newValue.enumerateAttribute(
                .paragraphStyle, in: NSRange(location: 0, length: newValue.length)
            ) { style, range, _ in
                if style == nil { styled.addAttribute(.paragraphStyle, value: paragraph, range: range) }
            }
            super.attributedStringValue = styled
        }
    }
}

/// Draws one line of text in the middle of a frame taller than it; AppKit's
/// own keeps to the top.
private final class MiddleTextCell: NSTextFieldCell {
    override func drawInterior(withFrame cellFrame: NSRect, in controlView: NSView) {
        super.drawInterior(withFrame: middle(of: cellFrame), in: controlView)
    }

    override func select(
        withFrame rect: NSRect, in controlView: NSView, editor textObj: NSText, delegate: Any?, start selStart: Int,
        length selLength: Int
    ) {
        super.select(
            withFrame: middle(of: rect), in: controlView, editor: textObj, delegate: delegate, start: selStart,
            length: selLength)
    }

    private func middle(of frame: NSRect) -> NSRect {
        guard (controlView as? NSTextField)?.maximumNumberOfLines == 1 else { return frame }
        let spare = frame.height - cellSize(forBounds: frame).height
        guard spare > 0 else { return frame }
        let top = (spare / 2).rounded()
        return NSRect(x: frame.minX, y: frame.minY + top, width: frame.width, height: frame.height - spare)
    }
}

/// Rounded, layer-backed surface with optional border and elevation shadow,
/// auto-refreshing `CGColor`s on appearance changes.
class MacSurfaceView: MacView {
    var fillColor: NSColor? {
        didSet { applyAppearance() }
    }
    var borderColor: NSColor? {
        didSet { applyAppearance() }
    }
    var borderWidth: CGFloat = 0 {
        didSet { layer?.borderWidth = borderWidth }
    }
    var cornerRadius: CGFloat = 0 {
        didSet {
            layer?.cornerRadius = cornerRadius
            layer?.cornerCurve = .continuous
        }
    }

    init(
        fill: NSColor? = nil,
        border: NSColor? = nil,
        borderWidth: CGFloat = 0,
        cornerRadius: CGFloat = 0,
        clipsToBounds: Bool = false
    ) {
        self.fillColor = fill
        self.borderColor = border
        self.borderWidth = borderWidth
        self.cornerRadius = cornerRadius
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        layer?.cornerRadius = cornerRadius
        layer?.cornerCurve = .continuous
        layer?.borderWidth = borderWidth
        layer?.masksToBounds = clipsToBounds
        applyAppearance()
    }

    override func applyAppearance() {
        super.applyAppearance()
        layer?.backgroundColor = fillColor.map { resolvedCGColor($0) }
        layer?.borderColor = borderColor.map { resolvedCGColor($0) }
    }
}

/// 1 pt horizontal or vertical hairline in `MacPalette.line`.
final class MacHairlineView: MacView {
    enum Axis { case horizontal, vertical }

    private let color: NSColor

    init(axis: Axis = .horizontal, color: NSColor = MacPalette.line, thickness: CGFloat = 1) {
        self.color = color
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        switch axis {
        case .horizontal:
            heightAnchor.constraint(equalToConstant: thickness).isActive = true
        case .vertical:
            widthAnchor.constraint(equalToConstant: thickness).isActive = true
        }
        applyAppearance()
    }

    override func applyAppearance() {
        super.applyAppearance()
        layer?.backgroundColor = resolvedCGColor(color)
    }
}

/// Hover-aware, keyboard/pointer-friendly AppKit button primitive with weak-self
/// click binding, continuous rounded fill, tooltip, and accessibility support.
final class MacButton: MacView {
    var onClick: (@MainActor () -> Void)?
    var isEnabled: Bool = true {
        didSet {
            setAccessibilityEnabled(isEnabled)
            updateFill()
        }
    }
    /// How strongly the whole button is drawn while it cannot be pressed.
    /// Rows and chips keep their ink, since their words still say something.
    var disabledAlpha: CGFloat = 1 {
        didSet { updateFill() }
    }
    /// How strongly the whole button is drawn when nothing dims it: 0 for one
    /// that shows only under the pointer.
    var restingAlpha: CGFloat = 1 {
        didSet { updateFill() }
    }
    /// How strongly the whole button is drawn while it is held down.
    var pressedAlpha: CGFloat = 1 {
        didSet { updateFill() }
    }
    var isActive: Bool = false {
        didSet { updateFill() }
    }
    var cornerRadius: CGFloat = Radius.row {
        didSet {
            layer?.cornerRadius = cornerRadius
            layer?.cornerCurve = .continuous
        }
    }
    var normalFill: NSColor? {
        didSet { updateFill() }
    }
    var hoverFill: NSColor? = MacPalette.hover {
        didSet { updateFill() }
    }
    var pressedFill: NSColor? = MacPalette.pressed {
        didSet { updateFill() }
    }
    var activeFill: NSColor? = MacPalette.hover {
        didSet { updateFill() }
    }
    var borderColor: NSColor? {
        didSet { applyAppearance() }
    }
    var borderWidth: CGFloat = 0 {
        didSet { layer?.borderWidth = borderWidth }
    }
    var onHoverChanged: ((Bool) -> Void)?

    private(set) var isHovered = false
    private(set) var isPressed = false
    private var trackingArea: NSTrackingArea?

    init(
        label: String,
        help: String? = nil,
        cornerRadius: CGFloat = Radius.row,
        content: NSView? = nil
    ) {
        self.cornerRadius = cornerRadius
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        layer?.cornerRadius = cornerRadius
        layer?.cornerCurve = .continuous
        setAccessibilityElement(true)
        setAccessibilityRole(.button)
        setAccessibilityLabel(label)
        if let help, !help.isEmpty {
            toolTip = help
        }
        if let content {
            addPinnedSubview(content)
        }
        updateFill()
    }

    /// A press anywhere on the button is the button's, its icon and label
    /// included: they are drawing, and a plain view among them would refuse
    /// the press that brings a background window forward. A control inside
    /// the button keeps its own presses.
    override func hitTest(_ point: NSPoint) -> NSView? {
        guard let hit = super.hitTest(point) else { return nil }
        return hit is MacButton || hit is NSControl || hit is NSText ? hit : self
    }

    func onClick<Owner: AnyObject>(
        owner: Owner, _ action: @escaping @MainActor (Owner) -> Void
    ) {
        onClick = { [weak owner] in
            guard let owner else { return }
            action(owner)
        }
    }

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        if let trackingArea {
            removeTrackingArea(trackingArea)
        }
        let area = NSTrackingArea(
            rect: bounds,
            options: [.mouseEnteredAndExited, .activeInActiveApp, .inVisibleRect],
            owner: self,
            userInfo: nil
        )
        addTrackingArea(area)
        trackingArea = area
    }

    override func mouseEntered(with event: NSEvent) {
        super.mouseEntered(with: event)
        guard isEnabled else { return }
        isHovered = true
        onHoverChanged?(true)
        updateFill()
    }

    override func mouseExited(with event: NSEvent) {
        super.mouseExited(with: event)
        isHovered = false
        isPressed = false
        onHoverChanged?(false)
        updateFill()
    }

    override func mouseDown(with event: NSEvent) {
        guard isEnabled else { return }
        isPressed = true
        updateFill()
    }

    override func mouseUp(with event: NSEvent) {
        guard isEnabled else { return }
        let wasPressed = isPressed
        isPressed = false
        updateFill()
        let point = convert(event.locationInWindow, from: nil)
        if wasPressed && bounds.contains(point) && event.eventNumber != ignoredPress {
            onClick?()
        }
    }

    private var ignoredPress: Int?

    /// Keeps the press now under way from being a click. A press outside a
    /// popover closes it, and one on the button that opened it would open it
    /// again.
    func ignorePressUnderWay() {
        guard let event = NSApp.currentEvent, event.type == .leftMouseDown else { return }
        ignoredPress = event.eventNumber
    }

    override func accessibilityPerformPress() -> Bool {
        guard isEnabled else { return false }
        onClick?()
        return true
    }

    override func applyAppearance() {
        super.applyAppearance()
        updateFill()
        layer?.borderColor = borderColor.map { resolvedCGColor($0) }
    }

    private func updateFill() {
        let color: NSColor? =
            if !isEnabled {
                normalFill
            } else if isPressed {
                pressedFill ?? hoverFill ?? normalFill
            } else if isHovered {
                hoverFill ?? normalFill
            } else if isActive {
                activeFill ?? normalFill
            } else {
                normalFill
            }
        layer?.backgroundColor = color.map { resolvedCGColor($0) }
        let alpha = restingAlpha * (isEnabled ? (isPressed ? pressedAlpha : 1) : disabledAlpha)
        if alphaValue != alpha { alphaValue = alpha }
    }
}

/// The breathing dot of a working agent, animated by Core Animation so a
/// working agent with nothing arriving costs the main thread nothing.
final class MacWorkingDot: MacView {
    private let dotLayer = CALayer()
    private let dotSize: CGFloat

    init(slotSize: CGFloat = 14, dotSize: CGFloat = 6) {
        self.dotSize = dotSize
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        constrainSize(width: slotSize, height: slotSize)
        setAccessibilityElement(true)
        setAccessibilityLabel("Working")
        dotLayer.cornerRadius = dotSize / 2
        layer?.addSublayer(dotLayer)
        applyAppearance()
    }

    override func layout() {
        super.layout()
        dotLayer.frame = CGRect(
            x: (bounds.width - dotSize) / 2,
            y: (bounds.height - dotSize) / 2,
            width: dotSize,
            height: dotSize
        )
    }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if window != nil {
            startAnimation()
        } else {
            dotLayer.removeAllAnimations()
        }
    }

    override func applyAppearance() {
        super.applyAppearance()
        dotLayer.backgroundColor = resolvedCGColor(MacPalette.working)
    }

    private func startAnimation() {
        dotLayer.removeAllAnimations()
        let period = 1.4
        let offset = Date().timeIntervalSinceReferenceDate.truncatingRemainder(dividingBy: period)

        let opacity = CAKeyframeAnimation(keyPath: "opacity")
        opacity.values = [1.0, 0.35, 1.0]
        opacity.keyTimes = [0, 0.5, 1]
        opacity.timingFunctions = [
            CAMediaTimingFunction(name: .easeInEaseOut),
            CAMediaTimingFunction(name: .easeInEaseOut),
        ]
        opacity.duration = period
        opacity.repeatCount = .infinity
        opacity.timeOffset = offset
        dotLayer.add(opacity, forKey: "amux.working.opacity")

        if !NSWorkspace.shared.accessibilityDisplayShouldReduceMotion {
            let scale = CAKeyframeAnimation(keyPath: "transform.scale")
            scale.values = [1.0, 0.85, 1.0]
            scale.keyTimes = [0, 0.5, 1]
            scale.timingFunctions = [
                CAMediaTimingFunction(name: .easeInEaseOut),
                CAMediaTimingFunction(name: .easeInEaseOut),
            ]
            scale.duration = period
            scale.repeatCount = .infinity
            scale.timeOffset = offset
            dotLayer.add(scale, forKey: "amux.working.scale")
        }
    }
}

/// Native AppKit window chrome controller: configures the transparent hidden
/// title bar, positions the three traffic-light window buttons centered inside
/// the 48 pt title row, and tracks full-screen transitions.
@MainActor
final class MacWindowChrome {
    private weak var window: NSWindow?
    private var observers: [NSObjectProtocol] = []
    var onFullScreenChanged: ((Bool) -> Void)?

    init(window: NSWindow, onFullScreenChanged: ((Bool) -> Void)? = nil) {
        self.window = window
        self.onFullScreenChanged = onFullScreenChanged
        configure(window)
    }

    isolated deinit {
        observers.forEach(NotificationCenter.default.removeObserver)
    }

    private func configure(_ window: NSWindow) {
        window.titlebarAppearsTransparent = true
        window.titleVisibility = .hidden
        window.titlebarSeparatorStyle = .none
        window.styleMask.insert(.fullSizeContentView)
        window.toolbar = nil
        // The title row is drawn up into the title bar, and a movable window
        // takes every press over its title bar as the start of a move, so the
        // row's buttons would never see one. The frame's ground view moves
        // the window itself (`MacWindowGroundView`).
        window.isMovable = false

        let center = NotificationCenter.default
        for (name, on) in [
            (NSWindow.didEnterFullScreenNotification, true),
            (NSWindow.willExitFullScreenNotification, false),
        ] {
            observers.append(
                center.addObserver(forName: name, object: window, queue: .main) { [weak self] _ in
                    MainActor.assumeIsolated { self?.onFullScreenChanged?(on) }
                }
            )
        }
        for name in [
            NSWindow.didResizeNotification,
            NSWindow.didEndLiveResizeNotification,
            NSWindow.didExitFullScreenNotification,
            NSWindow.didBecomeKeyNotification,
            NSWindow.didResignKeyNotification,
        ] {
            observers.append(
                center.addObserver(forName: name, object: window, queue: .main) { [weak self] _ in
                    MainActor.assumeIsolated { self?.placeButtons() }
                }
            )
        }
        onFullScreenChanged?(window.styleMask.contains(.fullScreen))
        placeButtons()
    }

    func placeButtons() {
        guard let window, !window.styleMask.contains(.fullScreen),
            let close = window.standardWindowButton(.closeButton),
            let titleBar = close.superview,
            let container = titleBar.superview,
            let frame = container.superview
        else { return }
        let height = Metrics.titleRow
        let placed = NSRect(x: 0, y: frame.bounds.height - height, width: frame.bounds.width, height: height)
        if container.frame != placed { container.frame = placed }
        if titleBar.frame != container.bounds { titleBar.frame = container.bounds }
        let kinds: [NSWindow.ButtonType] = [.closeButton, .miniaturizeButton, .zoomButton]
        for (index, kind) in kinds.enumerated() {
            guard let button = window.standardWindowButton(kind) else { continue }
            let origin = NSPoint(
                x: Metrics.windowButtonsInset + CGFloat(index) * 20,
                y: ((height - button.frame.height) / 2).rounded()
            )
            if button.frame.origin != origin { button.setFrameOrigin(origin) }
        }
    }
}

/// Frame backdrop view: drags the window on press and performs the System
/// Settings double-click title bar action (zoom / minimize / none).
public class MacWindowGroundView: MacView {
    public override func mouseDown(with event: NSEvent) {
        guard let window else { return }
        if event.clickCount == 2 {
            switch UserDefaults.standard.string(forKey: "AppleActionOnDoubleClick") {
            case "Minimize": window.performMiniaturize(nil)
            case "None": break
            default: window.performZoom(nil)
            }
        } else {
            window.performDrag(with: event)
        }
    }
}
