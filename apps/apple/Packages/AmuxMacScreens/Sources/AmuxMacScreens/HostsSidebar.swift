import AmuxAppCore
import AmuxValues
import AmuxWords
import AppKit

/// A device as the agent rows are drawn: its kind's icon in the column
/// the agents' marks take, its name, and how this Mac reaches it. One it
/// cannot reach reads quieter; one nobody has looked at has a dot.
final class HostRowView: MacView {
    var onSelect: (@MainActor () -> Void)?
    var buildContextMenu: (@MainActor () -> NSMenu?)?

    private let tileView: HostTileView
    private let nameLabel = MacLabel("", size: .row, weight: .medium, color: Palette.nsText, lines: 1)
    private let statusLabel = MacLabel("", size: .meta, color: Palette.nsTextSecondary, lines: 1)
    private let newDot = MacSurfaceView(fill: Palette.nsAccent, cornerRadius: 3.5)
    private let trailingHost = NSView()

    private var row: DeviceRow
    private var now: Date
    private var selected: Bool
    private var fullStatusText = ""
    private var fallbackStatusText: String?
    private var isHovered = false
    private var isPressed = false
    private var trackingArea: NSTrackingArea?

    init(row: DeviceRow, now: Date, selected: Bool, trailing: NSView? = nil) {
        self.row = row
        self.now = now
        self.selected = selected
        self.tileView = HostTileView(platform: row.platform, present: HostWords.present(row), size: 28)
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        layer?.cornerRadius = Radius.row
        layer?.cornerCurve = .continuous

        nameLabel.constrainSize(height: 20)
        nameLabel.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        statusLabel.constrainSize(height: 16)
        statusLabel.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)

        let textStack = MacVStackView(spacing: 2, alignment: .leading, arrangedSubviews: [nameLabel, statusLabel])
        textStack.setContentHuggingPriority(.defaultLow, for: .horizontal)
        textStack.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        nameLabel.widthAnchor.constraint(lessThanOrEqualTo: textStack.widthAnchor).isActive = true
        statusLabel.widthAnchor.constraint(lessThanOrEqualTo: textStack.widthAnchor).isActive = true

        newDot.constrainSize(width: 7, height: 7)
        newDot.setAccessibilityElement(true)
        newDot.setAccessibilityLabel("New")

        trailingHost.translatesAutoresizingMaskIntoConstraints = false
        trailingHost.setContentHuggingPriority(.required, for: .horizontal)
        trailingHost.setContentCompressionResistancePriority(.required, for: .horizontal)

        let spacer = NSView()
        spacer.translatesAutoresizingMaskIntoConstraints = false
        spacer.setContentHuggingPriority(.defaultLow, for: .horizontal)

        let hStack = MacHStackView(
            spacing: 10,
            alignment: .centerY,
            insets: NSEdgeInsets(top: 8, left: 10, bottom: 8, right: 10),
            arrangedSubviews: [tileView, textStack, spacer, newDot, trailingHost]
        )
        addPinnedSubview(hStack)

        setAccessibilityElement(true)
        setAccessibilityRole(.button)
        setTrailing(trailing)
        update(row: row, now: now, selected: selected)
    }

    func update(row: DeviceRow, now: Date, selected: Bool) {
        self.row = row
        self.now = now
        self.selected = selected

        let present = HostWords.present(row)
        tileView.update(platform: row.platform, present: present)
        let hostName = PlaceNames.host(row.name)
        nameLabel.stringValue = hostName
        nameLabel.textColor = present ? Palette.nsText : Palette.nsText.withAlphaComponent(0.75)

        fullStatusText = DeviceWords.status(row, now: now)
        fallbackStatusText = DeviceWords.added(row)
        updateFittedStatus()

        newDot.isHidden = !row.new

        let a11yParts = [hostName, fullStatusText, row.new ? "New" : nil].compactMap { $0 }
        setAccessibilityLabel(a11yParts.joined(separator: ", "))
        setAccessibilitySelected(selected)
        applyAppearance()
    }

    func setTrailing(_ view: NSView?) {
        if let view, view.superview === trailingHost { return }
        for sub in trailingHost.subviews { sub.removeFromSuperview() }
        if let view {
            trailingHost.isHidden = false
            trailingHost.addPinnedSubview(view)
        } else {
            trailingHost.isHidden = true
        }
    }

    override func layout() {
        super.layout()
        updateFittedStatus()
    }

    private func updateFittedStatus() {
        let fitting: String
        if let fallback = fallbackStatusText, bounds.width > 0 {
            // The room beside the tile, not the label's own width, which is
            // only as wide as what it says now.
            var room = bounds.width - 10 - 28 - 10 - 10 - 10
            if !newDot.isHidden { room -= 7 + 10 }
            if !trailingHost.isHidden { room -= trailingHost.fittingSize.width + 10 }
            let font = statusLabel.font ?? Faces.ui(.meta)
            let full = (fullStatusText as NSString).size(withAttributes: [.font: font]).width
            fitting = full <= room ? fullStatusText : fallback
        } else {
            fitting = fullStatusText
        }
        if statusLabel.stringValue != fitting { statusLabel.stringValue = fitting }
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
        let point = convert(event.locationInWindow, from: nil)
        if !trailingHost.isHidden, trailingHost.bounds.contains(trailingHost.convert(point, from: self)) {
            super.mouseDown(with: event)
            return
        }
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

    override func menu(for event: NSEvent) -> NSMenu? {
        buildContextMenu?()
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

/// A device's kind on a plain tile, where a repository would have its
/// letters.
final class HostTileView: MacView {
    private let iconView: MacIconView
    private let tileSize: CGFloat

    init(platform: Platform?, present: Bool = true, size: CGFloat = 30) {
        self.tileSize = size
        self.iconView = MacIconView(
            HostWords.symbol(platform),
            size: size * 0.6,
            tint: Palette.nsTextSecondary,
            optical: false
        )
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        constrainSize(width: size, height: size)
        layer?.cornerRadius = size * 0.3
        layer?.cornerCurve = .continuous
        layer?.borderWidth = 1
        setAccessibilityElement(false)
        addSubview(iconView)
        iconView.center(in: self)
        update(platform: platform, present: present)
    }

    func update(platform: Platform?, present: Bool = true) {
        iconView.glyph = .icon(HostWords.symbol(platform))
        alphaValue = present ? 1 : 0.6
        applyAppearance()
    }

    override func applyAppearance() {
        super.applyAppearance()
        layer?.backgroundColor = resolvedCGColor(Palette.nsWell)
        layer?.borderColor = resolvedCGColor(Palette.nsLine)
    }
}

/// How the Mac draws a device, past the words every device list shares.
enum HostWords {
    /// It answers now, or is there to pair with; anything else reads
    /// quieter.
    static func present(_ row: DeviceRow) -> Bool {
        switch row.place {
        case .thisDevice, .ready: true
        case .paired: row.reach.online
        case .ignored: false
        }
    }

    /// A device's kind as one of the app's icons.
    static func symbol(_ platform: Platform?) -> AmuxIcon {
        switch platform {
        case .ios, .android: .phone
        case .linux, .windows: .server
        case .macos, .unspecified, nil: .laptop
        }
    }

    /// Whether agents run on it: a phone only follows them.
    static func runsAgents(_ platform: Platform) -> Bool { platform != .ios && platform != .android }
}
