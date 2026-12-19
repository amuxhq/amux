import AmuxValues
import AmuxWords
import AppKit
import CoreImage.CIFilterBuiltins
import QuartzCore

/// What a device asking this Mac to pair is said to do, on its card and in
/// the notification.
public enum AskWords {
    public static func wants(_ device: String) -> String { "\(device) wants to pair" }
    public static func check(_ device: String, shows digits: String) -> String {
        "Check that \(device) shows \(digits)."
    }
    /// Which profile it asks, when that is not the one on screen.
    public static func asks(_ profile: String) -> String { "It asks your \(profile) profile." }
    public static func asks(_ profile: ProfileView) -> String { asks(Words.profileName(profile)) }
}

/// A checkbox in ink whether or not the window is in front; the system's goes
/// grey in a background window. Supports both leading (default) and trailing
/// box placements, and either a title + optional detail or a custom label view.
final class MacCheckboxView: MacView {
    var isOn: Bool {
        didSet {
            if isOn != oldValue {
                updateState()
            }
        }
    }
    var isEnabled: Bool = true {
        didSet {
            alphaValue = isEnabled ? 1 : 0.45
            setAccessibilityEnabled(isEnabled)
        }
    }
    var onToggle: (@MainActor (Bool) -> Void)?

    private let box = MacSurfaceView(cornerRadius: 4)
    private let checkIcon = MacIconView(.check, size: 11, tint: Palette.nsContent, optical: false)
    private let titleLabel: MacLabel?
    private let detailLabel: MacLabel?
    private let trailing: Bool

    init(
        title: String,
        detail: String? = nil,
        isOn: Bool = false,
        trailing: Bool = false,
        onToggle: (@MainActor (Bool) -> Void)? = nil
    ) {
        self.isOn = isOn
        self.trailing = trailing
        self.onToggle = onToggle
        let titleLbl = MacLabel(title, size: .body, color: Palette.nsText, lines: 0)
        self.titleLabel = titleLbl
        let detailLbl: MacLabel?
        if let detail, !detail.isEmpty {
            detailLbl = MacLabel(detail, size: .meta, color: Palette.nsTextSecondary, lines: 0)
        } else {
            detailLbl = nil
        }
        self.detailLabel = detailLbl

        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false

        let textStack = MacVStackView(spacing: 2, alignment: .leading)
        textStack.addArrangedSubview(titleLbl)
        if let detailLbl {
            textStack.addArrangedSubview(detailLbl)
        }

        configureLayout(content: textStack, trailing: trailing)
        setAccessibilityElement(true)
        setAccessibilityRole(.checkBox)
        setAccessibilityLabel(title)
        updateState()
    }

    init(
        label: String,
        content: NSView,
        isOn: Bool = false,
        trailing: Bool = false,
        onToggle: (@MainActor (Bool) -> Void)? = nil
    ) {
        self.isOn = isOn
        self.trailing = trailing
        self.onToggle = onToggle
        self.titleLabel = nil
        self.detailLabel = nil

        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false

        configureLayout(content: content, trailing: trailing)
        setAccessibilityElement(true)
        setAccessibilityRole(.checkBox)
        setAccessibilityLabel(label)
        updateState()
    }

    private func configureLayout(content: NSView, trailing: Bool) {
        box.constrainSize(width: 16, height: 16)
        box.addSubview(checkIcon)
        checkIcon.center(in: box)

        content.setContentHuggingPriority(.defaultLow, for: .horizontal)
        content.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)

        if trailing {
            let row = MacHStackView(spacing: 8, alignment: .centerY, arrangedSubviews: [content, box])
            addPinnedSubview(row)
        } else {
            let boxHolder = NSView()
            boxHolder.translatesAutoresizingMaskIntoConstraints = false
            boxHolder.addSubview(box)
            NSLayoutConstraint.activate([
                box.topAnchor.constraint(equalTo: boxHolder.topAnchor, constant: 1),
                box.leadingAnchor.constraint(equalTo: boxHolder.leadingAnchor),
                box.trailingAnchor.constraint(equalTo: boxHolder.trailingAnchor),
                box.bottomAnchor.constraint(lessThanOrEqualTo: boxHolder.bottomAnchor),
            ])
            let row = MacHStackView(spacing: 8, alignment: .top, arrangedSubviews: [boxHolder, content])
            addPinnedSubview(row)
        }
    }

    func update(title: String, detail: String? = nil, isOn: Bool, enabled: Bool = true) {
        titleLabel?.stringValue = title
        setAccessibilityLabel(title)
        if let detailLabel {
            detailLabel.stringValue = detail ?? ""
            detailLabel.isHidden = (detail ?? "").isEmpty
        }
        self.isOn = isOn
        self.isEnabled = enabled
    }

    override func applyAppearance() {
        super.applyAppearance()
        updateState()
    }

    private func updateState() {
        box.fillColor = isOn ? Palette.nsText : nil
        box.borderColor = isOn ? nil : Palette.nsText.withAlphaComponent(0.3)
        box.borderWidth = isOn ? 0 : 1
        checkIcon.isHidden = !isOn
        setAccessibilityValue(isOn ? 1 : 0)
    }

    override func mouseUp(with event: NSEvent) {
        guard isEnabled else { return }
        let point = convert(event.locationInWindow, from: nil)
        if bounds.contains(point) {
            toggle()
        }
    }

    override func accessibilityPerformPress() -> Bool {
        guard isEnabled else { return false }
        toggle()
        return true
    }

    private func toggle() {
        let next = !isOn
        onToggle?(next)
    }
}

/// "Also pair it with winvm", ticked or not, where there are others to pair
/// it with. Hides itself automatically when `names` is empty.
final class OthersTickView: MacView {
    private let checkbox: MacCheckboxView
    private var what: OthersWords

    var onToggle: (@MainActor (Bool) -> Void)? {
        get { checkbox.onToggle }
        set { checkbox.onToggle = newValue }
    }

    init(
        what: OthersWords = .pair,
        names: [String] = [],
        on: Bool = false,
        enabled: Bool = true,
        onToggle: (@MainActor (Bool) -> Void)? = nil
    ) {
        self.what = what
        self.checkbox = MacCheckboxView(
            title: names.isEmpty ? "" : what.offer(names),
            detail: names.isEmpty ? "" : OthersWords.when(names),
            isOn: on,
            onToggle: onToggle
        )
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        addPinnedSubview(checkbox)
        update(what: what, names: names, on: on, enabled: enabled)
    }

    func update(what: OthersWords = .pair, names: [String], on: Bool, enabled: Bool = true, help: String? = nil) {
        self.what = what
        isHidden = names.isEmpty
        if !names.isEmpty {
            checkbox.update(title: what.offer(names), detail: OthersWords.when(names), isOn: on, enabled: enabled)
        }
        checkbox.toolTip = help
    }
}

/// A kind of device on a plain rounded tile.
final class DeviceTileView: MacView {
    private let surface: MacSurfaceView
    private let iconView: MacIconView

    init(icon: AmuxIcon, size: CGFloat = 28) {
        self.surface = MacSurfaceView(
            fill: Palette.nsWell,
            border: Palette.nsLine,
            borderWidth: 1,
            cornerRadius: size * 0.3
        )
        self.iconView = MacIconView(icon, size: size * 0.56, tint: Palette.nsTextSecondary, optical: false)
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        constrainSize(width: size, height: size)
        addPinnedSubview(surface)
        surface.addSubview(iconView)
        iconView.center(in: surface)
    }

    func update(icon: AmuxIcon) {
        iconView.glyph = .icon(icon)
    }
}

/// One thing in the middle of the centre: the device, and what is happening
/// with it.
final class PairingPageView: MacView {
    private let tile: DeviceTileView
    let contentStack: MacVStackView

    init(icon: AmuxIcon, arrangedSubviews: [NSView] = []) {
        self.tile = DeviceTileView(icon: icon, size: 56)
        self.contentStack = MacVStackView(spacing: 16, alignment: .centerX)
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false

        contentStack.addArrangedSubview(tile)
        for view in arrangedSubviews {
            contentStack.addArrangedSubview(view)
        }

        addSubview(contentStack)
        NSLayoutConstraint.activate([
            contentStack.centerXAnchor.constraint(equalTo: centerXAnchor),
            contentStack.centerYAnchor.constraint(equalTo: centerYAnchor),
            contentStack.leadingAnchor.constraint(greaterThanOrEqualTo: leadingAnchor, constant: Metrics.gutter),
            contentStack.trailingAnchor.constraint(lessThanOrEqualTo: trailingAnchor, constant: -Metrics.gutter),
            contentStack.topAnchor.constraint(greaterThanOrEqualTo: topAnchor, constant: Metrics.gutter),
            contentStack.bottomAnchor.constraint(lessThanOrEqualTo: bottomAnchor, constant: -Metrics.gutter),
        ])
    }

    func update(icon: AmuxIcon) {
        tile.update(icon: icon)
    }

    func setBody(_ views: [NSView]) {
        for subview in contentStack.arrangedSubviews where subview !== tile {
            contentStack.removeArrangedSubview(subview)
            subview.removeFromSuperview()
        }
        for view in views {
            contentStack.addArrangedSubview(view)
        }
    }
}

/// The number both devices show, in two groups of three as people read it.
final class PairingNumberView: MacView {
    private let label: MacLabel

    init(digits: String = "", size: TextSize = .number) {
        self.label = MacLabel(
            digits,
            size: size,
            weight: .semibold,
            mono: true,
            color: Palette.nsText,
            lines: 1,
            selectable: true
        )
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        addPinnedSubview(label)
        update(digits: digits)
    }

    func update(digits: String) {
        label.stringValue = digits
        label.setAccessibilityLabel(PairingWords.spoken(digits))
        setAccessibilityLabel(PairingWords.spoken(digits))
    }
}

/// The code, dimmed under a spinner while a phone is pairing with it: it
/// has done its work, and scanning it again would not help.
final class PairingCodeView: MacView {
    private static let ciContext = CIContext()

    private let placeholder = MacSurfaceView(fill: Palette.nsWell, cornerRadius: Radius.sheet)
    private let placeholderSpinner = NSProgressIndicator()
    private let card = MacSurfaceView(fill: .white, border: Palette.nsLine, borderWidth: 1, cornerRadius: Radius.sheet)
    private let qrView = NearestImageView()
    private let joiningBadge = MacSurfaceView(fill: Palette.nsRaised, cornerRadius: 22)
    private let joiningSpinner = NSProgressIndicator()

    private var currentLink: String?
    private var currentJoining = false

    init(link: String? = nil, joining: Bool = false, size: CGFloat = 150) {
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        constrainSize(width: size, height: size)

        placeholderSpinner.translatesAutoresizingMaskIntoConstraints = false
        placeholderSpinner.style = .spinning
        placeholderSpinner.controlSize = .regular
        placeholder.addSubview(placeholderSpinner)
        placeholderSpinner.center(in: placeholder)
        addPinnedSubview(placeholder)

        card.addPinnedSubview(qrView, inset: 10)
        addPinnedSubview(card)

        joiningBadge.constrainSize(width: 44, height: 44)
        Elevation.raised.apply(to: joiningBadge.layer)
        joiningSpinner.translatesAutoresizingMaskIntoConstraints = false
        joiningSpinner.style = .spinning
        joiningSpinner.controlSize = .small
        joiningBadge.addSubview(joiningSpinner)
        joiningSpinner.center(in: joiningBadge)
        addSubview(joiningBadge)
        joiningBadge.center(in: self)

        setAccessibilityElement(true)
        setAccessibilityRole(.image)
        setAccessibilityLabel("QR code to pair your phone, or get amux from the App Store or Google Play")

        update(link: link, joining: joining)
    }

    func update(link: String?, joining: Bool) {
        if link != currentLink {
            currentLink = link
            qrView.cgImage = link.flatMap(Self.qrImage)
        }
        currentJoining = joining

        let hasQR = qrView.cgImage != nil
        placeholder.isHidden = hasQR
        card.isHidden = !hasQR
        if hasQR {
            placeholderSpinner.stopAnimation(nil)
            card.alphaValue = joining ? 0.3 : 1
            joiningBadge.isHidden = !joining
            if joining {
                joiningSpinner.startAnimation(nil)
            } else {
                joiningSpinner.stopAnimation(nil)
            }
        } else {
            placeholderSpinner.startAnimation(nil)
            joiningBadge.isHidden = true
            joiningSpinner.stopAnimation(nil)
        }
    }

    /// Drawn by Core Image eight pixels to a module and scaled without
    /// smoothing, black on white whatever the appearance, so a phone's camera
    /// reads it.
    static func qrImage(_ text: String) -> CGImage? {
        let filter = CIFilter.qrCodeGenerator()
        filter.message = Data(text.utf8)
        filter.correctionLevel = "M"
        guard let output = filter.outputImage?.transformed(by: CGAffineTransform(scaleX: 8, y: 8)) else {
            return nil
        }
        return ciContext.createCGImage(output, from: output.extent)
    }

    private final class NearestImageView: MacView {
        var cgImage: CGImage? {
            didSet { needsDisplay = true }
        }

        override func draw(_ dirtyRect: NSRect) {
            guard let cgImage, let context = NSGraphicsContext.current?.cgContext else { return }
            let side = min(bounds.width, bounds.height)
            let rect = CGRect(
                x: (bounds.width - side) / 2,
                y: (bounds.height - side) / 2,
                width: side,
                height: side
            )
            context.saveGState()
            context.interpolationQuality = .none
            context.translateBy(x: 0, y: rect.minY + rect.maxY)
            context.scaleBy(x: 1, y: -1)
            context.draw(cgImage, in: rect)
            context.restoreGState()
        }
    }
}

/// Something under way that the screen waits on.
final class WaitingWordsView: MacView {
    private let pulse = PulseDotView()
    private let label: MacLabel

    init(_ words: String = "") {
        self.label = MacLabel(words, size: .meta, color: Palette.nsTextSecondary, lines: 0)
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        let row = MacHStackView(spacing: 8, alignment: .centerY, arrangedSubviews: [pulse, label])
        addPinnedSubview(row)
    }

    func update(_ words: String) {
        label.stringValue = words
    }
}

/// The one blue dot on a screen that waits: something live.
private final class PulseDotView: MacView {
    private let dotLayer = CALayer()
    private let ringLayer = CAShapeLayer()
    private static let dotSize: CGFloat = 7

    override init(frame frameRect: NSRect = .zero) {
        super.init(frame: frameRect)
        translatesAutoresizingMaskIntoConstraints = false
        constrainSize(width: Self.dotSize, height: Self.dotSize)
        layer?.masksToBounds = false

        ringLayer.fillColor = nil
        ringLayer.lineWidth = 1
        layer?.addSublayer(ringLayer)

        dotLayer.cornerRadius = Self.dotSize / 2
        layer?.addSublayer(dotLayer)

        applyAppearance()
    }

    override func layout() {
        super.layout()
        let rect = CGRect(x: 0, y: 0, width: Self.dotSize, height: Self.dotSize)
        dotLayer.frame = rect
        ringLayer.frame = rect
        ringLayer.path = CGPath(ellipseIn: rect, transform: nil)
    }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if window != nil {
            startAnimation()
        } else {
            ringLayer.removeAllAnimations()
        }
    }

    override func applyAppearance() {
        super.applyAppearance()
        let accent = resolvedCGColor(Palette.nsAccent)
        dotLayer.backgroundColor = accent
        ringLayer.strokeColor = accent
    }

    private func startAnimation() {
        ringLayer.removeAllAnimations()
        guard !NSWorkspace.shared.accessibilityDisplayShouldReduceMotion else {
            ringLayer.opacity = 0
            return
        }
        let scale = CABasicAnimation(keyPath: "transform.scale")
        scale.fromValue = 1.0
        scale.toValue = 2.6

        let opacity = CABasicAnimation(keyPath: "opacity")
        opacity.fromValue = 0.5
        opacity.toValue = 0.0

        let group = CAAnimationGroup()
        group.animations = [scale, opacity]
        group.duration = 1.6
        group.timingFunction = CAMediaTimingFunction(name: .easeOut)
        group.repeatCount = .infinity
        ringLayer.add(group, forKey: "amux.pulse")
    }
}

/// A link in the words: underlined, in the words' own colour.
final class InlineLinkButton: MacView {
    var title: String {
        didSet { updateText() }
    }
    var isEnabled: Bool = true {
        didSet {
            alphaValue = isEnabled ? 1 : 0.4
            setAccessibilityEnabled(isEnabled)
            window?.invalidateCursorRects(for: self)
        }
    }
    var onClick: (@MainActor () -> Void)?

    private let textSize: TextSize
    private let label: MacLabel
    private var isPressed = false

    init(_ title: String, size: TextSize = .body, action: @escaping @MainActor () -> Void = {}) {
        self.title = title
        self.textSize = size
        self.onClick = action
        self.label = MacLabel(title, size: size, color: Palette.nsText, lines: 1)
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        addPinnedSubview(label)
        setAccessibilityElement(true)
        setAccessibilityRole(.link)
        updateText()
    }

    override func applyAppearance() {
        super.applyAppearance()
        updateText()
    }

    override func resetCursorRects() {
        if isEnabled {
            addCursorRect(bounds, cursor: .pointingHand)
        }
    }

    override func mouseDown(with event: NSEvent) {
        guard isEnabled else { return }
        isPressed = true
        alphaValue = 0.7
    }

    override func mouseUp(with event: NSEvent) {
        guard isEnabled else { return }
        let wasPressed = isPressed
        isPressed = false
        alphaValue = 1
        let point = convert(event.locationInWindow, from: nil)
        if wasPressed && bounds.contains(point) {
            onClick?()
        }
    }

    override func accessibilityPerformPress() -> Bool {
        guard isEnabled else { return false }
        onClick?()
        return true
    }

    private func updateText() {
        label.attributedStringValue = NSAttributedString(
            string: title,
            attributes: [
                .font: Faces.ui(textSize),
                .foregroundColor: Palette.nsText,
                .underlineStyle: NSUnderlineStyle.single.rawValue,
                .underlineColor: Palette.nsTextQuaternary,
            ]
        )
        setAccessibilityLabel(title)
    }
}
