import AmuxValues
import AmuxWords
import AppKit

extension Palette {
    /// What is left of a limit, as a level: grey while there is room, yellow
    /// once nearly out, and the failure's red while the provider refuses
    /// work.
    static func nsLevel(_ standing: LimitStanding) -> NSColor {
        switch standing {
        case .fine: nsTextSecondary
        case .nearlyOut: nsNearlyOutFill
        case .blocked: nsFailure
        }
    }

    /// The same beside it in words, which are `ink` while there is room.
    static func nsLimit(_ standing: LimitStanding, ink: NSColor = nsText) -> NSColor {
        switch standing {
        case .fine: ink
        case .nearlyOut: nsNearlyOut
        case .blocked: nsFailure
        }
    }

    /// A provider's part of a chart, in the colour every client draws it.
    static func nsChart(_ rgb: UInt32) -> NSColor {
        NSColor(
            srgbRed: CGFloat((rgb >> 16) & 0xFF) / 255,
            green: CGFloat((rgb >> 8) & 0xFF) / 255,
            blue: CGFloat(rgb & 0xFF) / 255,
            alpha: 1
        )
    }
}

/// What is left of one window, filled from the left, with a tick where it
/// would stand had it been used evenly since it started: a fill short of
/// the tick is being used faster than it lasts.
final class LimitMeterView: MacView {
    private var limit: LimitView
    private let barHeight: CGFloat

    init(limit: LimitView, height: CGFloat = 5) {
        self.limit = limit
        self.barHeight = height
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        constrainSize(height: height + 6)
        setAccessibilityElement(false)
        update(limit: limit)
    }

    func update(limit: LimitView) {
        self.limit = limit
        toolTip = limit.pace == nil ? nil : "The mark is where an even pace would be"
        needsDisplay = true
    }

    override func applyAppearance() {
        super.applyAppearance()
        needsDisplay = true
    }

    override func draw(_ dirtyRect: NSRect) {
        guard bounds.width > 0 else { return }
        let tint = Palette.nsLevel(limit.standing)
        let trackY = (bounds.height - barHeight) / 2
        let trackRect = NSRect(x: 0, y: trackY, width: bounds.width, height: barHeight)
        let trackRadius = barHeight / 2

        let trackColor = limit.standing == .blocked
            ? tint.withAlphaComponent(0.35)
            : Palette.nsText.withAlphaComponent(0.1)
        trackColor.setFill()
        NSBezierPath(roundedRect: trackRect, xRadius: trackRadius, yRadius: trackRadius).fill()

        if limit.leftPercent > 0 {
            let fillWidth = min(bounds.width, max(barHeight, bounds.width * CGFloat(limit.leftPercent) / 100))
            let fillRect = NSRect(x: 0, y: trackY, width: fillWidth, height: barHeight)
            tint.setFill()
            NSBezierPath(roundedRect: fillRect, xRadius: trackRadius, yRadius: trackRadius).fill()
        }

        if let pace = limit.pace {
            let tickWidth: CGFloat = 2
            let tickX = min(bounds.width - tickWidth, max(0, bounds.width * CGFloat(pace.evenLeftPercent) / 100 - 1))
            let tickRect = NSRect(x: tickX, y: 0, width: tickWidth, height: bounds.height)
            Palette.nsText.setFill()
            NSBezierPath(roundedRect: tickRect, xRadius: 1, yRadius: 1).fill()
        }
    }
}

/// One window: its name, what is left of it, and when it starts again or
/// runs out first.
final class LimitLineView: MacView {
    private let windowLabel = MacLabel("", size: .body, color: Palette.nsText, lines: 1)
    private let resetsLabel = MacLabel("", size: .meta, color: Palette.nsTextSecondary, lines: 1)
    private let leftLabel = MacLabel("", size: .body, digits: true, color: Palette.nsText, lines: 1)
    private let meterView: LimitMeterView
    private let paceLabel = MacLabel("", size: .meta, color: Palette.nsTextSecondary, lines: 0)

    init(limit: LimitView, now: Date) {
        self.meterView = LimitMeterView(limit: limit)
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false

        windowLabel.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        resetsLabel.setContentCompressionResistancePriority(.defaultHigh, for: .horizontal)
        leftLabel.setContentCompressionResistancePriority(.required, for: .horizontal)
        leftLabel.setContentHuggingPriority(.required, for: .horizontal)

        let spacer = NSView()
        spacer.translatesAutoresizingMaskIntoConstraints = false
        spacer.setContentHuggingPriority(.defaultLow, for: .horizontal)
        spacer.widthAnchor.constraint(greaterThanOrEqualToConstant: 8).isActive = true

        let header = MacHStackView(
            spacing: 8,
            alignment: .firstBaseline,
            arrangedSubviews: [windowLabel, spacer, resetsLabel, leftLabel]
        )

        let stack = MacVStackView(spacing: 5, alignment: .leading, arrangedSubviews: [header, meterView, paceLabel])
        header.widthAnchor.constraint(equalTo: stack.widthAnchor).isActive = true
        meterView.widthAnchor.constraint(equalTo: stack.widthAnchor).isActive = true
        paceLabel.widthAnchor.constraint(lessThanOrEqualTo: stack.widthAnchor).isActive = true
        addPinnedSubview(stack)

        setAccessibilityElement(true)
        setAccessibilityRole(.group)
        update(limit: limit, now: now)
    }

    func update(limit: LimitView, now: Date) {
        let windowText = UsageWords.window(limit)
        let resetsText = UsageWords.resets(limit, now: now)
        let leftText = UsageWords.left(limit)
        let paceText = UsageWords.pace(limit, now: now)

        windowLabel.stringValue = windowText
        if let resetsText {
            resetsLabel.stringValue = resetsText
            resetsLabel.isHidden = false
        } else {
            resetsLabel.isHidden = true
        }
        leftLabel.stringValue = leftText
        leftLabel.textColor = Palette.nsLimit(limit.standing)
        meterView.update(limit: limit)

        if let paceText {
            paceLabel.stringValue = paceText
            paceLabel.isHidden = false
        } else {
            paceLabel.isHidden = true
        }

        let parts = [windowText, leftText, resetsText, paceText].compactMap { $0 }.filter { !$0.isEmpty }
        setAccessibilityLabel(parts.joined(separator: ", "))
    }
}

/// Every account signed in to and every window of it, beside the rail's
/// Usage button while the pointer rests there.
final class UsagePopoverView: MacView {
    static let width: CGFloat = 340

    private let maxListHeight: CGFloat
    private let open: @MainActor () -> Void
    private let openAt: @MainActor (UsageAccount) -> Void

    private let card = MacSurfaceView(
        fill: Palette.nsCard,
        border: Palette.nsLine,
        borderWidth: 1,
        cornerRadius: Radius.card,
        clipsToBounds: true
    )
    private let scrollView = NSScrollView()
    private let documentView = MacView()
    private let listStack = MacVStackView(spacing: 0, alignment: .leading)
    private var scrollHeightConstraint: NSLayoutConstraint?

    init(
        accounts: [UsageAccount],
        now: Date,
        maxListHeight: CGFloat = 520,
        open: @escaping @MainActor () -> Void,
        openAt: @escaping @MainActor (UsageAccount) -> Void
    ) {
        self.maxListHeight = maxListHeight
        self.open = open
        self.openAt = openAt
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        constrainSize(width: Self.width)
        Elevation.floating.apply(to: layer)

        scrollView.translatesAutoresizingMaskIntoConstraints = false
        scrollView.drawsBackground = false
        scrollView.borderType = .noBorder
        scrollView.hasVerticalScroller = true
        scrollView.hasHorizontalScroller = false
        scrollView.autohidesScrollers = true
        scrollView.scrollerStyle = .overlay

        documentView.translatesAutoresizingMaskIntoConstraints = false
        documentView.addPinnedSubview(listStack)
        let listWidth = listStack.widthAnchor.constraint(equalToConstant: Self.width)
        listWidth.priority = .defaultHigh
        listWidth.isActive = true
        scrollView.documentView = documentView

        let clip = scrollView.contentView
        NSLayoutConstraint.activate([
            documentView.topAnchor.constraint(equalTo: clip.topAnchor),
            documentView.leadingAnchor.constraint(equalTo: clip.leadingAnchor),
            documentView.trailingAnchor.constraint(equalTo: clip.trailingAnchor),
            documentView.widthAnchor.constraint(equalTo: clip.widthAnchor),
        ])
        let hConstraint = scrollView.heightAnchor.constraint(equalToConstant: 0)
        hConstraint.isActive = true
        scrollHeightConstraint = hConstraint

        let hairline = MacHairlineView(axis: .horizontal)

        let openTitle = MacLabel("Open Usage", size: .body, color: Palette.nsText, lines: 1)
        let openSpacer = NSView()
        openSpacer.translatesAutoresizingMaskIntoConstraints = false
        openSpacer.setContentHuggingPriority(.defaultLow, for: .horizontal)
        let openHint = MacLabel("⌘3", size: .body, color: Palette.nsTextTertiary, lines: 1)
        let openRow = MacHStackView(
            spacing: 8,
            alignment: .centerY,
            insets: NSEdgeInsets(top: 0, left: 10, bottom: 0, right: 10),
            arrangedSubviews: [openTitle, openSpacer, openHint]
        )
        let openButton = MacButton(label: "Open Usage", cornerRadius: Radius.row, content: openRow)
        openButton.constrainSize(height: 30)
        openButton.onClick = open
        let footerWrap = NSView()
        footerWrap.translatesAutoresizingMaskIntoConstraints = false
        footerWrap.addPinnedSubview(openButton, inset: 4)

        let root = MacVStackView(spacing: 0, alignment: .leading, arrangedSubviews: [scrollView, hairline, footerWrap])
        scrollView.widthAnchor.constraint(equalTo: root.widthAnchor).isActive = true
        hairline.widthAnchor.constraint(equalTo: root.widthAnchor).isActive = true
        footerWrap.widthAnchor.constraint(equalTo: root.widthAnchor).isActive = true

        card.addPinnedSubview(root)
        addPinnedSubview(card)

        update(accounts: accounts, now: now)
    }

    func update(accounts: [UsageAccount], now: Date) {
        for sub in listStack.arrangedSubviews {
            listStack.removeArrangedSubview(sub)
            sub.removeFromSuperview()
        }

        for (index, account) in accounts.enumerated() {
            if index > 0 {
                let line = MacHairlineView(axis: .horizontal)
                listStack.addArrangedSubview(line)
                line.widthAnchor.constraint(equalTo: listStack.widthAnchor).isActive = true
            }
            let section = PopoverAccountView(account: account, now: now) { [openAt] in
                openAt(account)
            }
            listStack.addArrangedSubview(section)
            section.widthAnchor.constraint(equalTo: listStack.widthAnchor).isActive = true
        }

        layoutSubtreeIfNeeded()
        let contentHeight = listStack.fittingSize.height
        scrollHeightConstraint?.constant = min(contentHeight, maxListHeight)
    }

    private final class PopoverAccountView: MacView {
        private let onTap: @MainActor () -> Void

        init(account: UsageAccount, now: Date, onTap: @escaping @MainActor () -> Void) {
            self.onTap = onTap
            super.init(frame: .zero)
            translatesAutoresizingMaskIntoConstraints = false

            var headerViews: [NSView] = []
            if let mark = ProviderMark.glyph(account.provider) {
                headerViews.append(MacIconView(mark, size: 14, tint: Palette.nsTextSecondary, brand: true))
            }
            let providerLabel = MacLabel(account.providerName, size: .body, weight: .medium, color: Palette.nsText, lines: 1)
            providerLabel.setContentCompressionResistancePriority(.required, for: .horizontal)
            headerViews.append(providerLabel)
            let detailLabel = MacLabel(
                UsageWords.detail(account),
                size: .meta,
                color: Palette.nsTextSecondary,
                lines: 1,
                lineBreakMode: .byTruncatingMiddle
            )
            detailLabel.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
            headerViews.append(detailLabel)
            let header = MacHStackView(spacing: 8, alignment: .centerY, arrangedSubviews: headerViews)

            let stack = MacVStackView(
                spacing: 10,
                alignment: .leading,
                insets: NSEdgeInsets(top: 14, left: 14, bottom: 14, right: 14)
            )
            stack.addArrangedSubview(header)
            header.widthAnchor.constraint(lessThanOrEqualTo: stack.widthAnchor, constant: -28).isActive = true

            if account.limits.isEmpty {
                let empty = MacLabel(UsageWords.noLimits(account), size: .meta, color: Palette.nsTextSecondary, lines: 0)
                stack.addArrangedSubview(empty)
                empty.widthAnchor.constraint(lessThanOrEqualTo: stack.widthAnchor, constant: -28).isActive = true
            } else {
                for limit in account.limits {
                    let line = LimitLineView(limit: limit, now: now)
                    stack.addArrangedSubview(line)
                    line.widthAnchor.constraint(equalTo: stack.widthAnchor, constant: -28).isActive = true
                }
            }

            if let resets = UsageWords.toRedeem(account) {
                let icon = MacIconView(.refreshCw, size: 12, tint: Palette.nsTextSecondary)
                let label = MacLabel(resets, size: .meta, color: Palette.nsTextSecondary, lines: 1)
                let row = MacHStackView(spacing: 6, alignment: .centerY, arrangedSubviews: [icon, label])
                stack.addArrangedSubview(row)
            }

            addPinnedSubview(stack)
        }

        override func mouseUp(with event: NSEvent) {
            if bounds.contains(convert(event.locationInWindow, from: nil)) {
                onTap()
            }
        }
    }
}
