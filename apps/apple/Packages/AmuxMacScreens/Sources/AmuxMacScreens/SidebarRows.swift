import AmuxValues
import AmuxWords
import AppKit
import QuartzCore

/// Where the first agents' rows will stand, fading out down the sidebar.
final class PlacesToComeView: MacView {
    private let cards: [PlaceholderCard]

    init() {
        self.cards = [1.0, 0.65, 0.3].map { PlaceholderCard(opacity: $0) }
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        setAccessibilityElement(false)
        let stack = MacVStackView(spacing: 8, alignment: .leading, arrangedSubviews: cards)
        addPinnedSubview(stack)
        for card in cards {
            card.widthAnchor.constraint(equalTo: stack.widthAnchor).isActive = true
        }
    }

    private final class PlaceholderCard: MacView {
        private let borderLayer = CAShapeLayer()
        private let tileView = MacView()
        private let bar1 = MacView()
        private let bar2 = MacView()

        init(opacity: CGFloat) {
            super.init(frame: .zero)
            translatesAutoresizingMaskIntoConstraints = false
            alphaValue = opacity
            constrainSize(height: 52)
            setAccessibilityElement(false)

            borderLayer.fillColor = nil
            borderLayer.lineWidth = 1
            borderLayer.lineDashPattern = [4, 4]
            layer?.addSublayer(borderLayer)

            tileView.translatesAutoresizingMaskIntoConstraints = false
            tileView.layer?.cornerRadius = 5
            tileView.layer?.cornerCurve = .continuous
            tileView.constrainSize(width: 18, height: 18)

            bar1.translatesAutoresizingMaskIntoConstraints = false
            bar1.layer?.cornerRadius = 2.5
            bar1.constrainSize(width: 112, height: 5)

            bar2.translatesAutoresizingMaskIntoConstraints = false
            bar2.layer?.cornerRadius = 2
            bar2.alphaValue = 0.6
            bar2.constrainSize(width: 72, height: 4)

            let bars = MacVStackView(spacing: 7, alignment: .leading, arrangedSubviews: [bar1, bar2])
            let spacer = NSView()
            spacer.translatesAutoresizingMaskIntoConstraints = false
            spacer.setContentHuggingPriority(.defaultLow, for: .horizontal)

            let row = MacHStackView(
                spacing: 10,
                alignment: .centerY,
                insets: NSEdgeInsets(top: 0, left: 12, bottom: 0, right: 12),
                arrangedSubviews: [tileView, bars, spacer]
            )
            addPinnedSubview(row)
            applyAppearance()
        }

        override func layout() {
            super.layout()
            borderLayer.frame = bounds
            let inset = bounds.insetBy(dx: 0.5, dy: 0.5)
            borderLayer.path = CGPath(
                roundedRect: inset,
                cornerWidth: Radius.row,
                cornerHeight: Radius.row,
                transform: nil
            )
        }

        override func applyAppearance() {
            super.applyAppearance()
            let well = resolvedCGColor(Palette.nsWell)
            tileView.layer?.backgroundColor = well
            bar1.layer?.backgroundColor = well
            bar2.layer?.backgroundColor = well
            borderLayer.strokeColor = resolvedCGColor(Palette.nsEdge)
        }
    }
}

/// The way to the New Agent page, over the agents: "New agent" while
/// nothing is written there, else what is, so a message begun and left is
/// in sight and a click away.
final class NewAgentRowView: MacView {
    var onOpen: (@MainActor () -> Void)?

    private let iconView = MacIconView(.newAgent, size: 16, tint: Palette.nsTextSecondary)
    private let titleLabel = MacLabel("New agent", size: .row, weight: .medium, color: Palette.nsText, lines: 1)
    private let trailingLabel = MacLabel("⌘N", size: .meta, color: Palette.nsTextTertiary, lines: 1)

    private var waiting: String?
    private var selected: Bool
    private var hasApplied = false
    private var isHovered = false
    private var isPressed = false
    private var trackingArea: NSTrackingArea?

    init(waiting: String?, selected: Bool, open: @escaping @MainActor () -> Void) {
        self.waiting = waiting
        self.selected = selected
        self.onOpen = open
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        layer?.cornerRadius = Radius.row
        layer?.cornerCurve = .continuous
        constrainSize(height: 34)

        titleLabel.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        trailingLabel.setContentCompressionResistancePriority(.required, for: .horizontal)
        trailingLabel.setContentHuggingPriority(.required, for: .horizontal)

        let spacer = NSView()
        spacer.translatesAutoresizingMaskIntoConstraints = false
        spacer.setContentHuggingPriority(.defaultLow, for: .horizontal)
        spacer.widthAnchor.constraint(greaterThanOrEqualToConstant: 6).isActive = true

        let row = MacHStackView(
            spacing: 8,
            alignment: .centerY,
            insets: NSEdgeInsets(top: 0, left: 10, bottom: 0, right: 10),
            arrangedSubviews: [iconView, titleLabel, spacer, trailingLabel]
        )
        addPinnedSubview(row)

        toolTip = "New agent (⌘N)"
        setAccessibilityElement(true)
        setAccessibilityRole(.button)
        update(waiting: waiting, selected: selected)
    }

    func update(waiting: String?, selected: Bool) {
        if hasApplied && self.waiting == waiting && self.selected == selected { return }
        hasApplied = true
        self.waiting = waiting
        self.selected = selected
        titleLabel.stringValue = waiting ?? "New agent"
        trailingLabel.stringValue = waiting == nil ? "⌘N" : "Draft"
        setAccessibilityLabel(waiting.map { "New agent, draft: \($0)" } ?? "New agent")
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
            onOpen?()
        }
    }

    override func accessibilityPerformPress() -> Bool {
        onOpen?()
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

extension FleetRow {
    /// The agent itself waits on the person, rather than one it started.
    public var waitsOnYou: Bool { card.state == .needsYou && !memberAsks }
}

/// Something a row offers under the pointer.
struct QuickAction {
    let symbol: AmuxIcon
    let help: String
    let action: @MainActor () -> Void
}

/// A thread of work as a card of three lines: where it works (its
/// repository's monogram and name, its device too when the fleet is on
/// more than one, a pin when pinned) with its status's mark at the right;
/// its name; then the agent's own words for where it stands, with the
/// provider's glyph at the right. Every row is the same height, so the list
/// reads evenly, and the ones with something new read bright.
final class FleetRowView: MacView {
    enum Shape: Equatable {
        case card
        /// One line: a settled agent, out of the way.
        case settled
        /// One line, quieter still: an agent at work, under the heading that
        /// says so.
        case working
    }

    /// How tall the line of an agent at work is.
    static let line: CGFloat = 28

    var onSelect: (@MainActor () -> Void)?
    var buildContextMenu: (@MainActor () -> NSMenu?)?

    private var row: FleetRow
    private var now: Date
    private var selected: Bool
    private var quick: [QuickAction]
    private var shape: Shape
    private var isHovered = false
    private var isPressed = false
    private var trackingArea: NSTrackingArea?

    // Card layout views
    private let cardStack = MacVStackView(spacing: 2, alignment: .leading)
    private let cardTopRow = MacHStackView(spacing: 6, alignment: .centerY)
    private let cardTile: RepositoryTileView
    private let placeLabel = MacLabel("", size: .meta, color: Palette.nsTextSecondary, lines: 1)
    private let pinIcon = MacIconView(.pin, size: 11, tint: Palette.nsTextTertiary)
    private let cardTrailingHost = NSView()
    private let cardNameLabel = MacLabel("", size: .row, weight: .medium, color: Palette.nsText, lines: 1)
    private let cardBottomRow = MacHStackView(spacing: 6, alignment: .centerY)
    private let wordsLabel = MacLabel("", size: .meta, color: Palette.nsTextSecondary, lines: 1)
    private let providerIcon = MacIconView(.provider(""), size: 12, tint: Palette.nsTextTertiary, brand: true)
    private let providerTextLabel = MacLabel("", size: .meta, color: Palette.nsTextTertiary, lines: 1)

    // Slim layout views
    private let slimRow = MacHStackView(spacing: 8, alignment: .centerY)
    private let slimTile: RepositoryTileView
    private let slimNameLabel = MacLabel("", size: .row, color: Palette.nsTextSecondary, lines: 1)
    private let slimTrailingHost = NSView()
    private var slimHeightConstraint: NSLayoutConstraint?

    // Shared trailing elements (reparented into cardTrailingHost or slimTrailingHost)
    private let quickStack = MacHStackView(spacing: 0, alignment: .centerY)
    private let statusBadge = StatusBadgeView()

    private var cardConstraints: [NSLayoutConstraint] = []
    private var slimConstraints: [NSLayoutConstraint] = []
    private var appliedShape: Shape?
    private var quickButtonsDirty = true
    private var lastQuickSignature: [(AmuxIcon, String)] = []

    init(
        row: FleetRow,
        now: Date,
        selected: Bool,
        quick: [QuickAction] = [],
        shape: Shape = .card
    ) {
        self.row = row
        self.now = now
        self.selected = selected
        self.quick = quick
        self.shape = shape
        self.cardTile = RepositoryTileView(repository: row.card.repository, size: 14, native: row.native)
        self.slimTile = RepositoryTileView(repository: row.card.repository, size: 14, native: row.native, quiet: true)
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        layer?.cornerRadius = Radius.row
        layer?.cornerCurve = .continuous

        setAccessibilityElement(true)
        setAccessibilityRole(.button)

        setupCardLayout()
        setupSlimLayout()
        update(row: row, now: now, selected: selected, quick: quick, shape: shape)
    }

    private func setupCardLayout() {
        placeLabel.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        cardNameLabel.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        wordsLabel.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        providerTextLabel.setContentCompressionResistancePriority(.fittingSizeCompression, for: .horizontal)

        let topSpacer = NSView()
        topSpacer.translatesAutoresizingMaskIntoConstraints = false
        topSpacer.setContentHuggingPriority(.defaultLow, for: .horizontal)
        topSpacer.widthAnchor.constraint(greaterThanOrEqualToConstant: 4).isActive = true

        cardTrailingHost.translatesAutoresizingMaskIntoConstraints = false
        cardTrailingHost.setContentHuggingPriority(.required, for: .horizontal)
        cardTrailingHost.setContentCompressionResistancePriority(.required, for: .horizontal)

        cardTopRow.addArrangedSubview(cardTile)
        cardTopRow.addArrangedSubview(placeLabel)
        cardTopRow.addArrangedSubview(pinIcon)
        cardTopRow.addArrangedSubview(topSpacer)
        cardTopRow.addArrangedSubview(cardTrailingHost)
        cardTopRow.constrainSize(height: 16)

        cardNameLabel.constrainSize(height: 20)

        let bottomSpacer = NSView()
        bottomSpacer.translatesAutoresizingMaskIntoConstraints = false
        bottomSpacer.setContentHuggingPriority(.defaultLow, for: .horizontal)
        bottomSpacer.widthAnchor.constraint(greaterThanOrEqualToConstant: 4).isActive = true

        cardBottomRow.addArrangedSubview(wordsLabel)
        cardBottomRow.addArrangedSubview(bottomSpacer)
        cardBottomRow.addArrangedSubview(providerIcon)
        cardBottomRow.addArrangedSubview(providerTextLabel)
        cardBottomRow.constrainSize(height: 16)

        cardStack.edgeInsets = NSEdgeInsets(top: 8, left: 10, bottom: 8, right: 10)
        cardStack.addArrangedSubview(cardTopRow)
        cardStack.addArrangedSubview(cardNameLabel)
        cardStack.addArrangedSubview(cardBottomRow)
        cardTopRow.widthAnchor.constraint(equalTo: cardStack.widthAnchor, constant: -20).isActive = true
        cardNameLabel.widthAnchor.constraint(equalTo: cardStack.widthAnchor, constant: -20).isActive = true
        cardBottomRow.widthAnchor.constraint(equalTo: cardStack.widthAnchor, constant: -20).isActive = true

        addSubview(cardStack)
        cardConstraints = [
            cardStack.topAnchor.constraint(equalTo: topAnchor),
            cardStack.leadingAnchor.constraint(equalTo: leadingAnchor),
            cardStack.trailingAnchor.constraint(equalTo: trailingAnchor),
            cardStack.bottomAnchor.constraint(equalTo: bottomAnchor),
        ]
    }

    private func setupSlimLayout() {
        slimNameLabel.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)

        let spacer = NSView()
        spacer.translatesAutoresizingMaskIntoConstraints = false
        spacer.setContentHuggingPriority(.defaultLow, for: .horizontal)
        spacer.widthAnchor.constraint(greaterThanOrEqualToConstant: 4).isActive = true

        slimTrailingHost.translatesAutoresizingMaskIntoConstraints = false
        slimTrailingHost.setContentHuggingPriority(.required, for: .horizontal)
        slimTrailingHost.setContentCompressionResistancePriority(.required, for: .horizontal)

        slimRow.edgeInsets = NSEdgeInsets(top: 0, left: 10, bottom: 0, right: 10)
        slimRow.addArrangedSubview(slimTile)
        slimRow.addArrangedSubview(slimNameLabel)
        slimRow.addArrangedSubview(spacer)
        slimRow.addArrangedSubview(slimTrailingHost)

        addSubview(slimRow)
        let heightConstraint = slimRow.heightAnchor.constraint(equalToConstant: 36)
        slimHeightConstraint = heightConstraint
        slimConstraints = [
            slimRow.topAnchor.constraint(equalTo: topAnchor),
            slimRow.leadingAnchor.constraint(equalTo: leadingAnchor),
            slimRow.trailingAnchor.constraint(equalTo: trailingAnchor),
            slimRow.bottomAnchor.constraint(equalTo: bottomAnchor),
            heightConstraint,
        ]
    }

    func refreshAge(now: Date) {
        self.now = now
        let face = FleetCardFace(row: row, now: now)
        if shape == .card {
            if let words = face.words {
                wordsLabel.stringValue = words.text
                wordsLabel.textColor = Self.color(words.tone)
                wordsLabel.isHidden = false
            } else {
                wordsLabel.stringValue = ""
                wordsLabel.isHidden = true
            }
            let a11yName = row.card.unseen ? "\(face.name), new" : face.name
            let a11yParts = [face.place, a11yName, face.words?.text, face.status?.word]
                .compactMap { $0 }
                .filter { !$0.isEmpty }
            setAccessibilityLabel(a11yParts.joined(separator: ", "))
        }
        toolTip = described(face: face)
    }

    func update(
        row: FleetRow,
        now: Date,
        selected: Bool,
        quick: [QuickAction] = [],
        shape: Shape = .card
    ) {
        if appliedShape == shape && self.row == row && self.selected == selected {
            self.quick = quick
            self.quickButtonsDirty = true
            if isHovered {
                updateTrailing(face: FleetCardFace(row: row, now: now))
            }
            if self.now != now {
                refreshAge(now: now)
            }
            return
        }
        self.row = row
        self.now = now
        self.selected = selected
        self.quick = quick
        self.shape = shape

        let face = FleetCardFace(row: row, now: now)
        let isCard = shape == .card
        if appliedShape != shape {
            appliedShape = shape
            cardStack.isHidden = !isCard
            slimRow.isHidden = isCard
            if isCard {
                NSLayoutConstraint.deactivate(slimConstraints)
                NSLayoutConstraint.activate(cardConstraints)
            } else {
                NSLayoutConstraint.deactivate(cardConstraints)
                slimHeightConstraint?.constant = shape == .working ? Self.line : 36
                NSLayoutConstraint.activate(slimConstraints)
            }
        }

        if isCard {
            cardTile.update(repository: row.card.repository, native: row.native)
            placeLabel.stringValue = face.place
            pinIcon.isHidden = !face.pinned
            cardNameLabel.stringValue = face.name
            cardNameLabel.font = Faces.ui(.row, weight: face.dimmed ? .regular : .medium)
            cardNameLabel.textColor = face.dimmed ? Palette.nsText.withAlphaComponent(0.75) : Palette.nsText

            if let words = face.words {
                wordsLabel.stringValue = words.text
                wordsLabel.textColor = Self.color(words.tone)
                wordsLabel.isHidden = false
            } else {
                wordsLabel.stringValue = ""
                wordsLabel.isHidden = true
            }

            if let provider = face.provider {
                if let glyph = ProviderMark.glyph(provider.id) {
                    providerIcon.glyph = glyph
                    providerIcon.toolTip = provider.name
                    providerIcon.isHidden = false
                    providerTextLabel.isHidden = true
                } else {
                    providerTextLabel.stringValue = provider.name
                    providerTextLabel.isHidden = false
                    providerIcon.isHidden = true
                }
            } else {
                providerIcon.isHidden = true
                providerTextLabel.isHidden = true
            }
        } else {
            let working = shape == .working
            slimTile.update(repository: row.card.repository, native: row.native, quiet: true)
            slimTile.alphaValue = working ? 0.7 : 1.0
            slimNameLabel.stringValue = row.name
            slimNameLabel.font = Faces.ui(working ? .body : .row)
            slimNameLabel.textColor =
                !working ? Palette.nsText.withAlphaComponent(0.75)
                : selected ? Palette.nsText : Palette.nsTextSecondary
        }

        quickButtonsDirty = true
        updateTrailing(face: face)

        toolTip = described(face: face)
        let a11yName = row.card.unseen ? "\(face.name), new" : face.name
        let a11yParts = [face.place, a11yName, face.words?.text, face.status?.word].compactMap { $0 }.filter { !$0.isEmpty }
        // One at work shows no mark in its line.
        let slimParts = [a11yName, shape == .working ? nil : face.status?.word].compactMap { $0 }
        setAccessibilityLabel((isCard ? a11yParts : slimParts).joined(separator: ", "))
        setAccessibilitySelected(selected)
        applyAppearance()
    }

    private func syncQuickButtons() {
        guard quickButtonsDirty else { return }
        quickButtonsDirty = false
        let sig = quick.map { ($0.symbol, $0.help) }
        let sameShape = sig.count == lastQuickSignature.count
            && zip(sig, lastQuickSignature).allSatisfy { $0.0 == $1.0 && $0.1 == $1.1 }
        if sameShape, quickStack.arrangedSubviews.count == quick.count {
            for (view, action) in zip(quickStack.arrangedSubviews, quick) {
                (view as? MacButton)?.onClick = action.action
            }
            return
        }
        lastQuickSignature = sig
        for view in quickStack.arrangedSubviews {
            quickStack.removeArrangedSubview(view)
            view.removeFromSuperview()
        }
        for action in quick {
            let icon = MacIconView(action.symbol, size: 13, tint: Palette.nsTextSecondary)
            let btn = MacButton(label: action.help, help: action.help, cornerRadius: Radius.row)
            btn.addSubview(icon)
            icon.center(in: btn)
            btn.constrainSize(width: 20, height: 18)
            btn.onClick = action.action
            quickStack.addArrangedSubview(btn)
        }
    }

    private func updateTrailing(face: FleetCardFace) {
        let host = shape == .card ? cardTrailingHost : slimTrailingHost
        let otherHost = shape == .card ? slimTrailingHost : cardTrailingHost
        for sub in otherHost.subviews { sub.removeFromSuperview() }

        let showTrailing = shape != .working || isHovered
        guard showTrailing else {
            for sub in host.subviews { sub.removeFromSuperview() }
            return
        }

        if isHovered && !quick.isEmpty {
            syncQuickButtons()
            if statusBadge.superview === host { statusBadge.removeFromSuperview() }
            if quickStack.superview !== host {
                host.addSubview(quickStack)
                quickStack.pin(to: host)
            }
        } else if let status = face.status {
            if quickStack.superview === host { quickStack.removeFromSuperview() }
            statusBadge.update(
                icon: Self.icon(status.mark),
                color: Self.color(status.tone),
                ring: status.mark == .needsYou,
                word: status.word
            )
            if statusBadge.superview !== host {
                host.addSubview(statusBadge)
                NSLayoutConstraint.activate([
                    statusBadge.topAnchor.constraint(equalTo: host.topAnchor, constant: -3),
                    statusBadge.bottomAnchor.constraint(equalTo: host.bottomAnchor, constant: 3),
                    statusBadge.leadingAnchor.constraint(equalTo: host.leadingAnchor),
                    statusBadge.trailingAnchor.constraint(equalTo: host.trailingAnchor, constant: 5),
                ])
            }
        } else {
            for sub in host.subviews { sub.removeFromSuperview() }
        }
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
        findPointer()
    }

    /// Looks for the pointer over the row. AppKit tells a row that moved
    /// under a pointer at rest nothing until the pointer crosses its edge.
    func findPointer() {
        guard NSApp.isActive, let window else { return }
        hover(visibleRect.contains(convert(window.mouseLocationOutsideOfEventStream, from: nil)))
    }

    override func mouseEntered(with event: NSEvent) {
        super.mouseEntered(with: event)
        hover(true)
    }

    override func mouseExited(with event: NSEvent) {
        super.mouseExited(with: event)
        isPressed = false
        hover(false)
        applyAppearance()
    }

    private func hover(_ over: Bool) {
        guard over != isHovered else { return }
        isHovered = over
        updateTrailing(face: FleetCardFace(row: row, now: now))
        applyAppearance()
    }

    /// A row taken out from under the pointer is not told the pointer left.
    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        guard window == nil, isHovered || isPressed else { return }
        isHovered = false
        isPressed = false
        updateTrailing(face: FleetCardFace(row: row, now: now))
        applyAppearance()
    }

    override func mouseDown(with event: NSEvent) {
        let point = convert(event.locationInWindow, from: nil)
        if quickStack.superview != nil, quickStack.frame.contains(convert(point, to: quickStack.superview)) {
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

    private func described(face: FleetCardFace) -> String {
        let age = row.age(at: now)
        return [
            row.name, face.words?.text ?? "",
            // Under the pointer the row's buttons stand where the mark did.
            face.status?.mark == .draft ? face.status?.word ?? "" : "",
            "\(PlaceNames.host(row.hostName)) · \(PlaceNames.path(row.workingDirectory))",
            row.state == .working ? "Working for \(age)" : "\(age) ago",
        ]
        .filter { !$0.isEmpty }
        .joined(separator: "\n")
    }

    private static func icon(_ mark: FleetCardFace.Mark) -> AmuxIcon {
        switch mark {
        case .needsYou: .needsYou
        case .working: .working
        case .done: .done
        case .failed: .failed
        case .offline: .offline
        case .draft: .draft
        }
    }

    private static func color(_ tone: FleetCardFace.Tone) -> NSColor {
        switch tone {
        case .you: Palette.nsYou
        case .working: Palette.nsTextTertiary
        case .done: Palette.nsText
        case .failure: Palette.nsFailure
        case .caution: Palette.nsCaution
        case .quiet: Palette.nsTextSecondary
        case .faint: Palette.nsTextTertiary
        }
    }

    private final class StatusBadgeView: MacView {
        private let iconView = MacIconView(.done, size: 14, tint: Palette.nsText, optical: false)
        private var badgeColor: NSColor = Palette.nsText
        private var hasRing = false

        init() {
            super.init(frame: .zero)
            translatesAutoresizingMaskIntoConstraints = false
            constrainSize(width: 22, height: 22)
            layer?.cornerRadius = 11
            addSubview(iconView)
            iconView.center(in: self)
            setAccessibilityElement(true)
            setAccessibilityRole(.image)
        }

        func update(icon: AmuxIcon, color: NSColor, ring: Bool, word: String) {
            iconView.glyph = .icon(icon)
            iconView.tint = color
            badgeColor = color
            hasRing = ring
            toolTip = word
            setAccessibilityLabel(word)
            applyAppearance()
        }

        override func applyAppearance() {
            super.applyAppearance()
            layer?.backgroundColor = hasRing ? resolvedCGColor(badgeColor.withAlphaComponent(0.14)) : nil
        }
    }
}

/// The row at the sidebar's foot, under a hairline, that swaps the list for
/// the other one: "Settled 4 ›", and from there "‹ Agents 5".
final class FootRowView: MacView {
    private let hairline = MacHairlineView(axis: .horizontal)
    private let button: MacButton
    private let leftArrow = MacIconView(.chevronLeft, size: 12, tint: Palette.nsTextTertiary)
    private let titleLabel = MacLabel("", size: .meta, weight: .medium, color: Palette.nsTextSecondary, lines: 1)
    private let countLabel = MacLabel("", size: .meta, weight: .medium, digits: true, color: Palette.nsTextTertiary, lines: 1)
    private let rightArrow = MacIconView(.chevronRight, size: 12, tint: Palette.nsTextTertiary)

    var onOpen: (@MainActor () -> Void)? {
        get { button.onClick }
        set { button.onClick = newValue }
    }

    var helpText: String? {
        get { button.toolTip }
        set { button.toolTip = newValue }
    }

    init(title: String, count: Int, back: Bool, open: @escaping @MainActor () -> Void) {
        let spacer = NSView()
        spacer.translatesAutoresizingMaskIntoConstraints = false
        spacer.setContentHuggingPriority(.defaultLow, for: .horizontal)

        let row = MacHStackView(
            spacing: 6,
            alignment: .centerY,
            insets: NSEdgeInsets(top: 0, left: 10, bottom: 0, right: 10),
            arrangedSubviews: [leftArrow, titleLabel, spacer, countLabel, rightArrow]
        )
        self.button = MacButton(label: title, cornerRadius: Radius.row, content: row)
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false

        button.onClick = open
        button.constrainSize(height: 30)

        let container = MacVStackView(spacing: 0, alignment: .leading)
        container.addArrangedSubview(hairline)
        hairline.widthAnchor.constraint(equalTo: container.widthAnchor).isActive = true

        let pad = NSView()
        pad.translatesAutoresizingMaskIntoConstraints = false
        pad.addPinnedSubview(button, insets: NSEdgeInsets(top: 4, left: 8, bottom: 4, right: 8))
        container.addArrangedSubview(pad)
        pad.widthAnchor.constraint(equalTo: container.widthAnchor).isActive = true

        addPinnedSubview(container)
        update(title: title, count: count, back: back)
    }

    func update(title: String, count: Int, back: Bool) {
        titleLabel.stringValue = title
        countLabel.stringValue = "\(count)"
        leftArrow.isHidden = !back
        rightArrow.isHidden = back
        button.setAccessibilityLabel("\(title), \(count)")
    }
}

/// The heading over the agents at work, "Working 3", which folds and unfolds
/// them.
final class WorkingHeadingView: MacView {
    private let button: MacButton
    private let workingIcon = MacIconView(.working, size: 14, tint: Palette.nsTextTertiary, optical: false)
    private let titleLabel = MacLabel("Working", size: .meta, weight: .medium, color: Palette.nsTextSecondary, lines: 1)
    private let countLabel = MacLabel("0", size: .meta, weight: .medium, digits: true, color: Palette.nsTextTertiary, lines: 1)
    private let chevronIcon = MacIconView(.chevronRight, size: 12, tint: Palette.nsTextTertiary)

    var onToggle: (@MainActor () -> Void)? {
        get { button.onClick }
        set { button.onClick = newValue }
    }

    init(count: Int, open: Bool, toggle: @escaping @MainActor () -> Void) {
        let iconWrap = NSView()
        iconWrap.translatesAutoresizingMaskIntoConstraints = false
        iconWrap.addPinnedSubview(workingIcon, insets: NSEdgeInsets(top: 0, left: 0, bottom: 0, right: 2))

        let spacer = NSView()
        spacer.translatesAutoresizingMaskIntoConstraints = false
        spacer.setContentHuggingPriority(.defaultLow, for: .horizontal)

        let row = MacHStackView(
            spacing: 6,
            alignment: .centerY,
            insets: NSEdgeInsets(top: 0, left: 10, bottom: 0, right: 10),
            arrangedSubviews: [iconWrap, titleLabel, spacer, countLabel, chevronIcon]
        )
        self.button = MacButton(label: "\(count) working", cornerRadius: Radius.row, content: row)
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        button.onClick = toggle
        button.constrainSize(height: 30)
        addPinnedSubview(button)
        update(count: count, open: open)
    }

    func update(count: Int, open: Bool) {
        countLabel.stringValue = "\(count)"
        chevronIcon.glyph = .icon(open ? .chevronDown : .chevronRight)
        button.setAccessibilityLabel("\(count) working")
        button.setAccessibilityValue(open ? "Expanded" : "Collapsed")
    }
}

/// Search as a plain row, the field showing only once it is used, so an
/// idle sidebar holds rows, not an empty box. Return, the down arrow and
/// Escape go to what it searches, where it says what they do; Escape
/// otherwise clears it.
final class SearchFieldView: MacView, FieldFocusDelegate {
    let textField = MacTextField()
    private let searchIcon = MacIconView(.search, size: 15, tint: Palette.nsTextSecondary)
    private let clearButton: MacButton
    private let hintLabel: MacLabel

    var onTextChanged: (@MainActor (String) -> Void)?
    var onSubmit: (@MainActor () -> Void)?
    var onDown: (@MainActor () -> Void)?
    var onUp: (@MainActor () -> Void)?
    var onLeave: (@MainActor () -> Void)?
    var hint: String? {
        didSet {
            hintLabel.stringValue = hint ?? ""
            updateAccessories()
        }
    }

    var text: String {
        get { textField.stringValue }
        set {
            if textField.stringValue != newValue {
                textField.stringValue = newValue
                updateAccessories()
                applyAppearance()
            }
        }
    }

    private var isFocused = false
    private var isHovered = false
    private var trackingArea: NSTrackingArea?

    init(
        prompt: String = "Search",
        hint: String? = "⌘F",
        onTextChanged: (@MainActor (String) -> Void)? = nil,
        submit: (@MainActor () -> Void)? = nil,
        down: (@MainActor () -> Void)? = nil,
        up: (@MainActor () -> Void)? = nil,
        leave: (@MainActor () -> Void)? = nil
    ) {
        self.hint = hint
        self.onTextChanged = onTextChanged
        self.onSubmit = submit
        self.onDown = down
        self.onUp = up
        self.onLeave = leave

        let clearIcon = MacIconView(.x, size: 12, tint: Palette.nsTextTertiary)
        let clearHolder = NSView()
        clearHolder.translatesAutoresizingMaskIntoConstraints = false
        clearHolder.addSubview(clearIcon)
        clearIcon.center(in: clearHolder)
        self.clearButton = MacButton(label: "Clear search", help: "Clear search", cornerRadius: Radius.tag, content: clearHolder)
        self.hintLabel = MacLabel(hint ?? "", size: .caption, color: Palette.nsTextTertiary, lines: 1)

        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        layer?.cornerRadius = Radius.row
        layer?.cornerCurve = .continuous
        constrainSize(height: 28)

        let iconWrap = NSView()
        iconWrap.translatesAutoresizingMaskIntoConstraints = false
        iconWrap.constrainSize(width: 18, height: 18)
        iconWrap.addSubview(searchIcon)
        searchIcon.center(in: iconWrap)

        textField.translatesAutoresizingMaskIntoConstraints = false
        textField.isBordered = false
        textField.drawsBackground = false
        textField.focusRingType = .none
        textField.font = Faces.ui(.body)
        textField.textColor = Palette.nsText
        textField.placeholderString = prompt
        textField.cell?.usesSingleLineMode = true
        textField.cell?.isScrollable = true
        textField.delegate = self
        textField.setContentHuggingPriority(.defaultLow, for: .horizontal)
        textField.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)

        clearButton.constrainSize(width: 18, height: 18)
        clearButton.normalFill = nil
        clearButton.hoverFill = nil
        clearButton.pressedFill = nil
        clearButton.onClick(owner: self) { view in
            view.text = ""
            view.onTextChanged?("")
        }

        let row = MacHStackView(
            spacing: 8,
            alignment: .centerY,
            insets: NSEdgeInsets(top: 0, left: 8, bottom: 0, right: 8),
            arrangedSubviews: [iconWrap, textField, clearButton, hintLabel]
        )
        addPinnedSubview(row)
        updateAccessories()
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
        applyAppearance()
    }

    override func applyAppearance() {
        super.applyAppearance()
        let fill: NSColor? =
            if isFocused || !textField.stringValue.isEmpty {
                Palette.nsWell
            } else if isHovered {
                Palette.nsHover
            } else {
                nil
            }
        layer?.backgroundColor = fill.map { resolvedCGColor($0) }
    }

    private func updateAccessories() {
        let empty = textField.stringValue.isEmpty
        clearButton.isHidden = empty
        hintLabel.isHidden = !empty || isFocused || (hint ?? "").isEmpty
    }

    func fieldTookFocus() {
        isFocused = true
        updateAccessories()
        applyAppearance()
    }

    func controlTextDidEndEditing(_ obj: Notification) {
        isFocused = false
        updateAccessories()
        applyAppearance()
    }

    func controlTextDidChange(_ obj: Notification) {
        updateAccessories()
        applyAppearance()
        onTextChanged?(textField.stringValue)
    }

    func control(_ control: NSControl, textView: NSTextView, doCommandBy commandSelector: Selector) -> Bool {
        switch commandSelector {
        case #selector(NSResponder.insertNewline(_:)):
            onSubmit?()
            return true
        case #selector(NSResponder.moveDown(_:)):
            if let onDown {
                onDown()
                return true
            }
            return false
        case #selector(NSResponder.moveUp(_:)):
            if let onUp {
                onUp()
                return true
            }
            return false
        case #selector(NSResponder.cancelOperation(_:)):
            text = ""
            onTextChanged?("")
            onLeave?()
            return true
        default:
            return false
        }
    }
}
