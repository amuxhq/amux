import AmuxAppCore
import AmuxValues
import AmuxWords
import AppKit

extension MacPillButton {
    /// Applies an `Offer` to this pill button (visibility, enabled state, tooltip, click).
    func apply(_ offer: Offer, desk: DeskDoing, defaultHelp: String? = nil) {
        isHidden = !offer.shown
        isEnabled = offer.ready != nil
        toolTip = offer.why.map(ChatWords.why) ?? defaultHelp
        onClick = { desk.press(offer) }
    }
}

/// One device, opened from the sidebar: how this Mac stands with it, what it
/// is, and what there is to do about that. Its agents are the fleet's, in
/// the sidebar; a list of them here only repeated it.
public final class HostPageView: MacView {
    private let desk: DeskDoing
    private let openURL: @MainActor (URL) -> Void

    private let scrollView = NSScrollView()
    private let documentView = MacView()
    private let contentStack = MacVStackView(spacing: 26, alignment: .leading)

    // Header
    private let nameLabel = MacLabel("", size: .heading, weight: .semibold, color: Palette.nsText, lines: 0, selectable: true)
    private let platformIcon = MacIconView(.laptop, size: 14, tint: Palette.nsTextSecondary)
    private let summaryLabel = MacLabel("", size: .body, color: Palette.nsTextSecondary, lines: 0, selectable: true)
    private let meaningLabel = MacLabel("", size: .body, color: Palette.nsTextSecondary, lines: 0)
    private let lastErrorLabel = MacLabel("", size: .body, color: Palette.nsTextSecondary, lines: 0, selectable: true)

    // Unpaired section
    private let offeredStack = MacVStackView(spacing: 16, alignment: .leading)
    private let offeredPitch = MacLabel(
        "Pair to see its agents here and start new ones on it.",
        size: .title, color: Palette.nsText, lines: 0
    )
    private let offeredButtons = MacHStackView(spacing: 8, alignment: .centerY)
    private let offeredPairBtn = MacPillButton("Pair", style: .prominent)
    private let offeredIgnoreBtn = MacPillButton("Ignore", style: .quiet)
    private let offeredRestoreBtn = MacPillButton("Restore", style: .quiet)

    // Known sections
    private let toolsGroup = MacTitledView("Coding tools")
    private let deviceGroup = MacTitledView("Device")
    private let addressesGroup = MacTitledView("Address")
    private let knownButtons = MacHStackView(spacing: 8, alignment: .centerY)
    private let newAgentBtn = MacPillButton("New Agent", style: .prominent)
    private let pairAgainBtn = MacPillButton("Pair Again", style: .prominent)
    private let removeBtn = MacPillButton("Remove", style: .quiet)
    private let filesBtn = MacPillButton(FilesWords.browse, style: .quiet)
    private let unpairBtn = MacPillButton("Unpair…", style: .destructive)

    public init(
        row: DeviceRow,
        now: Date,
        desk: DeskDoing,
        openURL: @escaping @MainActor (URL) -> Void = { NSWorkspace.shared.open($0) }
    ) {
        self.desk = desk
        self.openURL = openURL
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        setupViews()
        update(row: row, now: now)
    }

    private func setupViews() {
        scrollView.translatesAutoresizingMaskIntoConstraints = false
        scrollView.drawsBackground = false
        scrollView.borderType = .noBorder
        scrollView.hasVerticalScroller = true
        scrollView.hasHorizontalScroller = false
        scrollView.autohidesScrollers = true
        scrollView.scrollerStyle = .overlay

        documentView.translatesAutoresizingMaskIntoConstraints = false
        scrollView.documentView = documentView
        addPinnedSubview(scrollView)

        let clip = scrollView.contentView
        NSLayoutConstraint.activate([
            documentView.topAnchor.constraint(equalTo: clip.topAnchor),
            documentView.leadingAnchor.constraint(equalTo: clip.leadingAnchor),
            documentView.trailingAnchor.constraint(equalTo: clip.trailingAnchor),
            documentView.widthAnchor.constraint(equalTo: clip.widthAnchor),
        ])

        // Centered max-620 column with horizontal gutter padding
        let column = NSView()
        column.translatesAutoresizingMaskIntoConstraints = false
        column.addPinnedSubview(contentStack)
        documentView.addSubview(column)

        let maxW = column.widthAnchor.constraint(lessThanOrEqualToConstant: 620)
        let prefW = column.widthAnchor.constraint(equalTo: documentView.widthAnchor, constant: -(Metrics.gutter * 2))
        prefW.priority = .defaultHigh
        NSLayoutConstraint.activate([
            maxW,
            prefW,
            column.centerXAnchor.constraint(equalTo: documentView.centerXAnchor),
            column.leadingAnchor.constraint(greaterThanOrEqualTo: documentView.leadingAnchor, constant: Metrics.gutter),
            column.trailingAnchor.constraint(lessThanOrEqualTo: documentView.trailingAnchor, constant: -Metrics.gutter),
            column.topAnchor.constraint(equalTo: documentView.topAnchor, constant: 24),
            column.bottomAnchor.constraint(equalTo: documentView.bottomAnchor, constant: -24),
        ])

        // Header stack
        let summaryRow = MacHStackView(spacing: 8, alignment: .centerY, arrangedSubviews: [platformIcon, summaryLabel])
        let headerStack = MacVStackView(
            spacing: 8,
            alignment: .leading,
            arrangedSubviews: [nameLabel, summaryRow, meaningLabel, lastErrorLabel]
        )
        nameLabel.widthAnchor.constraint(lessThanOrEqualTo: headerStack.widthAnchor).isActive = true
        meaningLabel.widthAnchor.constraint(lessThanOrEqualTo: headerStack.widthAnchor).isActive = true
        lastErrorLabel.widthAnchor.constraint(lessThanOrEqualTo: headerStack.widthAnchor).isActive = true

        // Offered section
        offeredButtons.addArrangedSubview(offeredPairBtn)
        offeredButtons.addArrangedSubview(offeredIgnoreBtn)
        offeredButtons.addArrangedSubview(offeredRestoreBtn)
        offeredStack.addArrangedSubview(offeredPitch)
        offeredStack.addArrangedSubview(offeredButtons)
        offeredPitch.widthAnchor.constraint(lessThanOrEqualTo: offeredStack.widthAnchor).isActive = true

        // Known action buttons
        knownButtons.addArrangedSubview(newAgentBtn)
        knownButtons.addArrangedSubview(pairAgainBtn)
        knownButtons.addArrangedSubview(removeBtn)
        knownButtons.addArrangedSubview(filesBtn)
        knownButtons.addArrangedSubview(unpairBtn)

        for section in [headerStack, offeredStack, toolsGroup, deviceGroup, addressesGroup, knownButtons] {
            contentStack.addArrangedSubview(section)
            section.widthAnchor.constraint(equalTo: contentStack.widthAnchor).isActive = true
        }
    }

    public func update(row: DeviceRow, now: Date) {
        let hostName = PlaceNames.host(row.name)
        let unpaired = row.place == .ready || row.place == .ignored

        nameLabel.stringValue = hostName
        platformIcon.glyph = .icon(HostWords.symbol(row.platform))
        summaryLabel.stringValue = summary(row: row, now: now)

        if !unpaired, let meaning = DeviceWords.meaning(row) {
            meaningLabel.stringValue = meaning
            meaningLabel.isHidden = false
        } else {
            meaningLabel.isHidden = true
        }

        if let error = row.lastError {
            lastErrorLabel.stringValue = "Last try: \(error)"
            lastErrorLabel.isHidden = false
        } else {
            lastErrorLabel.isHidden = true
        }

        // Offered (unpaired) vs Known
        offeredStack.isHidden = !unpaired
        if unpaired {
            offeredPairBtn.apply(row.pair, desk: desk)
            offeredIgnoreBtn.apply(row.ignore, desk: desk)
            offeredRestoreBtn.apply(row.restore, desk: desk)
            toolsGroup.isHidden = true
            deviceGroup.isHidden = true
            knownButtons.isHidden = true
        } else {
            // Coding tools
            if row.tools.isEmpty {
                toolsGroup.isHidden = true
            } else {
                toolsGroup.isHidden = false
                let toolRows = row.tools.map { makeToolRow($0) }
                toolsGroup.update(title: "Coding tools", rows: toolRows)
            }

            // Device facts
            let paired = DeviceWords.paired(row, now: now)
            let seen = DeviceWords.lastSeen(row, now: now)
            var factRows: [NSView] = []
            if let paired { factRows.append(makeFactRow("Paired", paired)) }
            if let seen { factRows.append(makeFactRow("Last seen", seen)) }
            if let signedIn = row.signedIn {
                factRows.append(makeFactRow("amux account", signedIn ? "Signed in" : "Not signed in", quiet: !signedIn))
            }
            if factRows.isEmpty {
                deviceGroup.isHidden = true
            } else {
                deviceGroup.isHidden = false
                deviceGroup.update(title: "Device", rows: factRows)
            }

            // Known buttons
            knownButtons.isHidden = false
            newAgentBtn.title = "New Agent on \(hostName)"
            newAgentBtn.apply(row.newAgent, desk: desk)
            pairAgainBtn.apply(row.pair, desk: desk)
            removeBtn.apply(row.remove, desk: desk)
            filesBtn.apply(row.files, desk: desk)
            unpairBtn.title = "Unpair \(hostName)…"
            unpairBtn.apply(row.unpair, desk: desk)
        }

        // Addresses (shown for both unpaired and known when non-empty)
        if row.addresses.isEmpty {
            addressesGroup.isHidden = true
        } else {
            addressesGroup.isHidden = false
            let title = row.addresses.count == 1 ? "Address" : "Addresses"
            let rows = row.addresses.map { makeAddressRow($0) }
            addressesGroup.update(title: title, rows: rows)
        }
    }

    private func summary(row: DeviceRow, now: Date) -> String {
        let version = row.version.map { "amux \($0)" }
        return [DeviceWords.status(row, now: now), row.platform.name, version]
            .compactMap { $0 }
            .joined(separator: " · ")
    }

    private func makeFactRow(_ label: String, _ value: String, quiet: Bool = false) -> NSView {
        let left = MacLabel(label, size: .body, color: Palette.nsText, lines: 1)
        let right = MacLabel(
            value,
            size: .body,
            color: quiet ? Palette.nsTextTertiary : Palette.nsTextSecondary,
            lines: 1,
            selectable: true
        )
        let spacer = NSView()
        spacer.translatesAutoresizingMaskIntoConstraints = false
        spacer.setContentHuggingPriority(.defaultLow, for: .horizontal)
        spacer.widthAnchor.constraint(greaterThanOrEqualToConstant: 12).isActive = true

        let row = MacHStackView(
            spacing: 0,
            alignment: .centerY,
            insets: NSEdgeInsets(top: 0, left: 14, bottom: 0, right: 14),
            arrangedSubviews: [left, spacer, right]
        )
        row.constrainMinSize(height: 36)
        return row
    }

    private func makeAddressRow(_ address: String) -> NSView {
        let label = MacLabel(
            address,
            size: .callout,
            mono: true,
            color: Palette.nsTextSecondary,
            lines: 1,
            lineBreakMode: .byTruncatingMiddle,
            selectable: true
        )
        label.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        let spacer = NSView()
        spacer.translatesAutoresizingMaskIntoConstraints = false
        spacer.setContentHuggingPriority(.defaultLow, for: .horizontal)
        spacer.widthAnchor.constraint(greaterThanOrEqualToConstant: 12).isActive = true
        let copy = MacCopyButton(address, help: "Copy address")

        let row = MacHStackView(
            spacing: 8,
            alignment: .centerY,
            insets: NSEdgeInsets(top: 0, left: 14, bottom: 0, right: 14),
            arrangedSubviews: [label, spacer, copy]
        )
        row.constrainMinSize(height: 36)
        return row
    }

    private func makeToolRow(_ tool: DeviceTool) -> NSView {
        let name = MacLabel(tool.name, size: .body, color: Palette.nsText, lines: 1)
        let spacer = NSView()
        spacer.translatesAutoresizingMaskIntoConstraints = false
        spacer.setContentHuggingPriority(.defaultLow, for: .horizontal)
        spacer.widthAnchor.constraint(greaterThanOrEqualToConstant: 12).isActive = true

        var views: [NSView] = [name, spacer]
        switch tool.state {
        case .signedIn:
            views.append(MacLabel("Signed in", size: .body, color: Palette.nsTextSecondary, lines: 1))
        case .signedOut(let command) where command.isEmpty:
            views.append(MacLabel("Not signed in", size: .body, color: Palette.nsTextTertiary, lines: 1))
        case .signedOut(let command):
            views.append(MacLabel("Not signed in. Run there:", size: .body, color: Palette.nsTextSecondary, lines: 1))
            views.append(MacCommandView(command))
        case .notInstalled(let urlString):
            views.append(MacLabel("Not installed", size: .body, color: Palette.nsTextTertiary, lines: 1))
            if let url = URL(string: urlString) {
                let openURL = self.openURL
                views.append(MacInlineLink("Install…") { openURL(url) })
            }
        }

        let row = MacHStackView(
            spacing: 8,
            alignment: .centerY,
            insets: NSEdgeInsets(top: 0, left: 14, bottom: 0, right: 14),
            arrangedSubviews: views
        )
        row.constrainMinSize(height: 36)
        return row
    }
}

/// Lines with a hairline between each.
final class MacSeparatedView: MacView {
    private let stack = MacVStackView(spacing: 0, alignment: .leading)
    private let inset: CGFloat

    init(inset: CGFloat = 14, rows: [NSView] = []) {
        self.inset = inset
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        addPinnedSubview(stack)
        setRows(rows)
    }

    func setRows(_ rows: [NSView]) {
        for sub in stack.arrangedSubviews {
            stack.removeArrangedSubview(sub)
            sub.removeFromSuperview()
        }
        for (index, row) in rows.enumerated() {
            if index > 0 {
                let lineWrap = NSView()
                lineWrap.translatesAutoresizingMaskIntoConstraints = false
                let hairline = MacHairlineView(axis: .horizontal)
                lineWrap.addPinnedSubview(hairline, insets: NSEdgeInsets(top: 0, left: inset, bottom: 0, right: 0))
                stack.addArrangedSubview(lineWrap)
                lineWrap.widthAnchor.constraint(equalTo: stack.widthAnchor).isActive = true
            }
            stack.addArrangedSubview(row)
            row.widthAnchor.constraint(equalTo: stack.widthAnchor).isActive = true
        }
    }
}

/// A titled group of lines on one surface, split by hairlines, as a desktop
/// settings pane groups them.
final class MacTitledView: MacView {
    private let titleLabel = MacLabel("", size: .meta, weight: .medium, color: Palette.nsTextSecondary, lines: 1)
    private let noteLabel = MacLabel("", size: .meta, color: Palette.nsTextSecondary, lines: 1)
    private let card = MacSurfaceView(
        fill: Palette.nsCard,
        border: Palette.nsLine,
        borderWidth: 1,
        cornerRadius: Radius.card,
        clipsToBounds: true
    )
    private let separated = MacSeparatedView()

    init(_ title: String, note: String? = nil, rows: [NSView] = []) {
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false

        let spacer = NSView()
        spacer.translatesAutoresizingMaskIntoConstraints = false
        spacer.setContentHuggingPriority(.defaultLow, for: .horizontal)

        let header = MacHStackView(
            spacing: 8,
            alignment: .centerY,
            insets: NSEdgeInsets(top: 0, left: 2, bottom: 0, right: 2),
            arrangedSubviews: [titleLabel, spacer, noteLabel]
        )

        card.addPinnedSubview(separated)

        let stack = MacVStackView(spacing: 8, alignment: .leading, arrangedSubviews: [header, card])
        header.widthAnchor.constraint(equalTo: stack.widthAnchor).isActive = true
        card.widthAnchor.constraint(equalTo: stack.widthAnchor).isActive = true
        addPinnedSubview(stack)

        update(title: title, note: note, rows: rows)
    }

    func update(title: String, note: String? = nil, rows: [NSView]) {
        titleLabel.stringValue = title
        if let note, !note.isEmpty {
            noteLabel.stringValue = note
            noteLabel.isHidden = false
        } else {
            noteLabel.isHidden = true
        }
        separated.setRows(rows)
    }
}

/// A command to run on another device, and a way to take it there.
final class MacCommandView: MacView {
    private let well = MacSurfaceView(fill: Palette.nsWell, cornerRadius: Radius.well)
    private let label = MacLabel("", size: .callout, mono: true, color: Palette.nsText, lines: 0, selectable: true)
    private let copyButton: MacCopyButton

    init(_ words: String) {
        self.copyButton = MacCopyButton(words, help: "Copy command")
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        well.addPinnedSubview(label, insets: NSEdgeInsets(top: 2, left: 6, bottom: 2, right: 6))
        let row = MacHStackView(spacing: 4, alignment: .centerY, arrangedSubviews: [well, copyButton])
        addPinnedSubview(row)
        update(words)
    }

    func update(_ words: String) {
        label.stringValue = words
        copyButton.update(text: words, help: "Copy command")
    }
}

/// Copies `text`, and says so for a moment.
final class MacCopyButton: MacView {
    private var text: String
    private var defaultHelp: String
    private let button: MacButton
    private let iconView = MacIconView(.copy, size: 14, tint: Palette.nsTextSecondary)
    private var resetTask: Task<Void, Never>?

    init(_ text: String, help: String) {
        self.text = text
        self.defaultHelp = help
        let holder = NSView()
        holder.translatesAutoresizingMaskIntoConstraints = false
        holder.addSubview(iconView)
        iconView.center(in: holder)
        self.button = MacButton(label: "Copy \(text)", help: help, cornerRadius: Radius.row, content: holder)
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        button.onClick(owner: self) { view in
            view.copy()
        }
        addPinnedSubview(button)
        constrainSize(width: 24, height: 24)
    }

    isolated deinit {
        resetTask?.cancel()
    }

    func update(text: String, help: String) {
        self.text = text
        self.defaultHelp = help
        button.setAccessibilityLabel("Copy \(text)")
        if resetTask == nil {
            button.toolTip = help
        }
    }

    private func copy() {
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(text, forType: .string)
        iconView.glyph = .icon(.check)
        button.toolTip = "Copied"
        resetTask?.cancel()
        resetTask = Task { [weak self] in
            try? await Task.sleep(for: .seconds(1.5))
            guard !Task.isCancelled, let self else { return }
            self.iconView.glyph = .icon(.copy)
            self.button.toolTip = self.defaultHelp
            self.resetTask = nil
        }
    }
}

/// A link in the words: underlined, in the words' own colour.
final class MacInlineLink: MacView {
    private let label = NSTextField(labelWithString: "")
    private let textSize: TextSize
    private var titleText: String
    var onClick: (@MainActor () -> Void)?
    var isEnabled: Bool = true {
        didSet {
            alphaValue = isEnabled ? 1 : 0.45
            setAccessibilityEnabled(isEnabled)
        }
    }

    init(_ title: String, size: TextSize = .body, action: @escaping @MainActor () -> Void = {}) {
        self.titleText = title
        self.textSize = size
        self.onClick = action
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        label.translatesAutoresizingMaskIntoConstraints = false
        label.isEditable = false
        label.isSelectable = false
        label.isBordered = false
        label.drawsBackground = false
        addPinnedSubview(label)
        setAccessibilityElement(true)
        setAccessibilityRole(.link)
        setAccessibilityLabel(title)
        applyAppearance()
    }

    func update(title: String) {
        titleText = title
        setAccessibilityLabel(title)
        applyAppearance()
    }

    override func applyAppearance() {
        super.applyAppearance()
        label.attributedStringValue = NSAttributedString(
            string: titleText,
            attributes: [
                .font: Faces.ui(textSize),
                .foregroundColor: Palette.nsText,
                .underlineStyle: NSUnderlineStyle.single.rawValue,
                .underlineColor: Palette.nsTextQuaternary,
            ]
        )
    }

    override func resetCursorRects() {
        if isEnabled {
            addCursorRect(bounds, cursor: .pointingHand)
        }
    }

    override func mouseUp(with event: NSEvent) {
        guard isEnabled else { return }
        if bounds.contains(convert(event.locationInWindow, from: nil)) {
            onClick?()
        }
    }

    override func accessibilityPerformPress() -> Bool {
        guard isEnabled else { return false }
        onClick?()
        return true
    }
}
