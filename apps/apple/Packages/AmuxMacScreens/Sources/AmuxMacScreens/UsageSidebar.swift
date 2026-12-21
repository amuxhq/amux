import AmuxValues
import AmuxWords
import AppKit

final class UsageRowView: MacView {
    var onSelect: (@MainActor () -> Void)?

    private var selected: Bool
    private var isHovered = false
    private var isPressed = false
    private var trackingArea: NSTrackingArea?

    init(selected: Bool, mark: NSView, words: NSView, accessibilityLabel: String = "") {
        self.selected = selected
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        layer?.cornerRadius = Radius.row
        layer?.cornerCurve = .continuous

        let markBox = NSView()
        markBox.translatesAutoresizingMaskIntoConstraints = false
        markBox.constrainSize(width: 28, height: 28)
        markBox.addSubview(mark)
        mark.center(in: markBox)

        words.translatesAutoresizingMaskIntoConstraints = false
        words.setContentHuggingPriority(.defaultLow, for: .horizontal)
        words.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)

        let row = MacHStackView(
            spacing: 10,
            alignment: .centerY,
            insets: NSEdgeInsets(top: 8, left: 10, bottom: 8, right: 10),
            arrangedSubviews: [markBox, words]
        )
        addPinnedSubview(row)
        words.trailingAnchor.constraint(equalTo: trailingAnchor, constant: -10).isActive = true

        setAccessibilityElement(true)
        setAccessibilityRole(.button)
        if !accessibilityLabel.isEmpty {
            setAccessibilityLabel(accessibilityLabel)
        }
        update(selected: selected)
    }

    func update(selected: Bool, accessibilityLabel: String? = nil) {
        self.selected = selected
        if let accessibilityLabel {
            setAccessibilityLabel(accessibilityLabel)
        }
        setAccessibilitySelected(selected)
        applyAppearance()
    }

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        if let trackingArea { removeTrackingArea(trackingArea) }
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
        isHovered = true
        applyAppearance()
    }

    override func mouseExited(with event: NSEvent) {
        super.mouseExited(with: event)
        isHovered = false
        isPressed = false
        applyAppearance()
    }

    override func mouseDown(with event: NSEvent) {
        isPressed = true
        applyAppearance()
    }

    override func mouseUp(with event: NSEvent) {
        let wasPressed = isPressed
        isPressed = false
        applyAppearance()
        if wasPressed && bounds.contains(convert(event.locationInWindow, from: nil)) {
            onSelect?()
        }
    }

    override func accessibilityPerformPress() -> Bool {
        onSelect?()
        return true
    }

    override func applyAppearance() {
        super.applyAppearance()
        let fill: NSColor? =
            if selected {
                Palette.nsSelection
            } else if isPressed {
                Palette.nsPressed
            } else if isHovered {
                Palette.nsHover
            } else {
                nil
            }
        layer?.backgroundColor = fill.map { resolvedCGColor($0) }
        layer?.borderWidth = selected ? 1 : 0
        layer?.borderColor = selected ? resolvedCGColor(Palette.nsSelectionRing) : nil
    }
}

/// A provider's mark on a plain tile, as a device's kind has one; its
/// initial where the apps carry no mark for it.
final class ProviderTileView: MacView {
    private let iconView: MacIconView
    private let initialLabel = NSTextField(labelWithString: "")
    private let tileSize: CGFloat

    init(provider: String, name: String, size: CGFloat = 28) {
        self.tileSize = size
        self.iconView = MacIconView(.provider(""), size: size * 0.57, tint: Palette.nsText, brand: true, optical: false)
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        constrainSize(width: size, height: size)
        layer?.cornerRadius = size * 0.3
        layer?.cornerCurve = .continuous
        layer?.borderWidth = 1
        setAccessibilityElement(false)

        initialLabel.translatesAutoresizingMaskIntoConstraints = false
        initialLabel.alignment = .center
        initialLabel.textColor = Palette.nsTextSecondary
        let fontSize = size * 0.42
        let baseFont = NSFont.systemFont(ofSize: fontSize, weight: .semibold)
        if let rounded = baseFont.fontDescriptor.withDesign(.rounded) {
            initialLabel.font = NSFont(descriptor: rounded, size: fontSize) ?? baseFont
        } else {
            initialLabel.font = baseFont
        }

        addSubview(iconView)
        iconView.center(in: self)
        addSubview(initialLabel)
        initialLabel.center(in: self)

        update(provider: provider, name: name)
    }

    func update(provider: String, name: String) {
        if let mark = ProviderMark.glyph(provider) {
            iconView.glyph = mark
            iconView.isHidden = false
            initialLabel.isHidden = true
        } else {
            iconView.isHidden = true
            initialLabel.stringValue = String(name.prefix(1)).uppercased()
            initialLabel.isHidden = false
        }
        applyAppearance()
    }

    override func applyAppearance() {
        super.applyAppearance()
        layer?.backgroundColor = resolvedCGColor(Palette.nsWell)
        layer?.borderColor = resolvedCGColor(Palette.nsLine)
    }
}
