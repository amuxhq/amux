import AmuxAppCore
import AmuxValues
import AmuxWords
import AppKit

/// The way back to the newest row the feed offers, as the phone offers it:
/// "New activity" while rows that arrived are held for a reader in history,
/// otherwise a round arrow while they are away from the bottom.
public enum NewestOffer: Equatable, Sendable {
    case newActivity
    case arrow

    @MainActor
    public static func of(_ chat: any ChatSurface) -> NewestOffer? {
        if chat.newActivity { return .newActivity }
        return chat.following ? nil : .arrow
    }
}

/// Floating pill or round arrow at the bottom of the feed to jump back to
/// the newest row.
@MainActor
final class ToNewestView: MacView {
    private var chat: any ChatSurface
    private let pillButton: MacButton
    private let arrowButton: MacButton
    private var shownOffer: NewestOffer?
    var onVisibilityChanged: (@MainActor () -> Void)?

    init(chat: any ChatSurface) {
        self.chat = chat

        let pillContent = MacHStackView(
            spacing: 5,
            alignment: .centerY,
            insets: NSEdgeInsets(top: 0, left: 12, bottom: 0, right: 12),
            arrangedSubviews: [
                MacIconView(.arrowDown, size: 12, tint: Palette.nsText),
                MacLabel("New activity", size: .meta, weight: .medium, color: Palette.nsText, lines: 1),
            ]
        )
        pillButton = MacButton(label: "New activity", help: "Go to newest", cornerRadius: 14, content: pillContent)
        pillButton.normalFill = Palette.nsRaised
        pillButton.hoverFill = Palette.nsRaised
        pillButton.pressedFill = Palette.nsWell
        pillButton.borderColor = Palette.nsLine
        pillButton.borderWidth = 1
        pillButton.constrainSize(height: 28)

        let arrowHolder = NSView()
        arrowHolder.translatesAutoresizingMaskIntoConstraints = false
        let arrowIcon = MacIconView(.arrowDown, size: 14, tint: Palette.nsText)
        arrowHolder.addSubview(arrowIcon)
        arrowIcon.center(in: arrowHolder)
        arrowButton = MacButton(label: "Go to newest", help: "Go to newest", cornerRadius: 14, content: arrowHolder)
        arrowButton.normalFill = Palette.nsRaised
        arrowButton.hoverFill = Palette.nsRaised
        arrowButton.pressedFill = Palette.nsWell
        arrowButton.borderColor = Palette.nsLine
        arrowButton.borderWidth = 1
        arrowButton.constrainSize(width: 28, height: 28)

        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        Elevation.raised.apply(to: pillButton.layer)
        Elevation.raised.apply(to: arrowButton.layer)

        pillButton.onClick(owner: self) { view in view.chat.jumpToNewest() }
        arrowButton.onClick(owner: self) { view in view.chat.jumpToNewest() }

        addSubview(pillButton)
        addSubview(arrowButton)
        pillButton.center(in: self)
        arrowButton.center(in: self)

        applyOffer()
        setNeedsUpdateProperties()
    }

    func update(chat: any ChatSurface) {
        guard self.chat !== chat else { return }
        self.chat = chat
        applyOffer()
        setNeedsUpdateProperties()
    }

    override func updateProperties() {
        super.updateProperties()
        applyOffer()
    }

    private func applyOffer() {
        let offer = NewestOffer.of(chat)
        guard offer != shownOffer || isHidden == (offer != nil) else { return }
        shownOffer = offer
        switch offer {
        case .newActivity?:
            isHidden = false
            pillButton.isHidden = false
            arrowButton.isHidden = true
        case .arrow?:
            isHidden = false
            pillButton.isHidden = true
            arrowButton.isHidden = false
        case nil:
            isHidden = true
            pillButton.isHidden = true
            arrowButton.isHidden = true
        }
        invalidateIntrinsicContentSize()
        onVisibilityChanged?()
    }

    override var intrinsicContentSize: NSSize {
        switch shownOffer {
        case .newActivity?: pillButton.fittingSize
        case .arrow?: NSSize(width: 28, height: 28)
        case nil: .zero
        }
    }
}

/// Inline text-link button matching SwiftUI `.buttonStyle(.link)`.
@MainActor
final class MacLinkButton: MacView {
    private let button: MacButton
    private let label: MacLabel
    private var isHovering = false

    var title: String {
        didSet {
            refreshText()
            button.setAccessibilityLabel(title)
        }
    }
    var isEnabled: Bool {
        get { button.isEnabled }
        set { button.isEnabled = newValue }
    }
    var onClick: (@MainActor () -> Void)? {
        get { button.onClick }
        set { button.onClick = newValue }
    }

    init(
        _ title: String,
        size: TextSize = .meta,
        help: String? = nil,
        action: @escaping @MainActor () -> Void = {}
    ) {
        self.title = title
        self.label = MacLabel(title, size: size, color: Palette.nsAccent, lines: 1)
        self.button = MacButton(label: title, help: help, cornerRadius: 4, content: label)
        button.hoverFill = nil
        button.pressedFill = nil
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        label.setContentHuggingPriority(.required, for: .horizontal)
        label.setContentCompressionResistancePriority(.required, for: .horizontal)
        button.onClick = action
        button.onHoverChanged = { [weak self] hovering in
            self?.isHovering = hovering
            self?.refreshText()
        }
        addPinnedSubview(button)
        refreshText()
    }

    override func applyAppearance() {
        super.applyAppearance()
        refreshText()
    }

    private func refreshText() {
        var attrs: [NSAttributedString.Key: Any] = [
            .font: label.font as Any,
            .foregroundColor: Palette.nsAccent,
        ]
        if isHovering {
            attrs[.underlineStyle] = NSUnderlineStyle.single.rawValue
        }
        label.attributedStringValue = NSAttributedString(string: title, attributes: attrs)
    }
}

/// Messages this Mac sent that may not have reached the agent: each can be
/// sent again or put away, as the core offers.
@MainActor
final class LostListView: MacView {
    private let stack = MacVStackView(
        spacing: 4,
        alignment: .width,
        insets: NSEdgeInsets(top: 8, left: 12, bottom: 8, right: 12)
    )
    private let act: @MainActor (Act) -> Void
    private var lastLost: [UnderwayView] = []
    private var lastHost = ""

    init(lost: [UnderwayView] = [], host: String = "", act: @escaping @MainActor (Act) -> Void) {
        self.act = act
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        layer?.cornerRadius = Radius.card
        layer?.cornerCurve = .continuous
        addPinnedSubview(stack)
        applyAppearance()
        update(lost: lost, host: host)
    }

    func update(lost: [UnderwayView], host: String) {
        guard lost != lastLost || host != lastHost else { return }
        lastLost = lost
        lastHost = host
        for view in stack.arrangedSubviews {
            stack.removeArrangedSubview(view)
            view.removeFromSuperview()
        }
        for one in lost {
            let isLost = one.prompt.underway == .mayNotHaveArrived
            let icon = MacIconView(
                isLost ? .circleAlert : .clock, size: 12, tint: isLost ? Palette.nsFailure : Palette.nsTextTertiary)
            let words = MacLabel(ChatWords.text(of: one.prompt.text), size: .meta, color: Palette.nsText, lines: 1)
            words.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
            let status = MacLabel(
                ChatWords.underway(one.prompt.underway, host: host) ?? "queued",
                size: .meta, color: Palette.nsTextTertiary, lines: 1)
            status.setContentCompressionResistancePriority(.required, for: .horizontal)
            let spacer = NSView()
            spacer.translatesAutoresizingMaskIntoConstraints = false
            spacer.setContentHuggingPriority(.defaultLow, for: .horizontal)

            var items: [NSView] = [icon, words, status, spacer]
            if one.resend.shown {
                let resend = MacLinkButton("Send Again", help: one.resend.why.map(ChatWords.why)) { [act] in
                    if let ready = one.resend.ready { act(ready) }
                }
                resend.isEnabled = one.resend.ready != nil
                items.append(resend)
            }
            if one.discard.shown {
                let discard = MacLinkButton("Discard", help: one.discard.why.map(ChatWords.why)) { [act] in
                    if let ready = one.discard.ready { act(ready) }
                }
                discard.isEnabled = one.discard.ready != nil
                items.append(discard)
            }
            let row = MacHStackView(spacing: 8, alignment: .centerY, arrangedSubviews: items)
            stack.addArrangedSubview(row)
        }
    }

    override func applyAppearance() {
        super.applyAppearance()
        layer?.backgroundColor = resolvedCGColor(Palette.nsWell)
    }
}

/// Prompts waiting their turn, each to take back or send now.
@MainActor
final class QueueListView: MacView {
    struct Item {
        let row: QueuedRow
        let sendNow: (@MainActor () -> Void)?
        let takeBack: (@MainActor () -> Void)?
    }

    private let stack = MacVStackView(
        spacing: 4,
        alignment: .width,
        insets: NSEdgeInsets(top: 8, left: 12, bottom: 8, right: 12)
    )

    init(queue: [Item] = []) {
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        layer?.cornerRadius = Radius.card
        layer?.cornerCurve = .continuous
        addPinnedSubview(stack)
        applyAppearance()
        update(queue: queue)
    }

    func update(queue: [Item]) {
        for view in stack.arrangedSubviews {
            stack.removeArrangedSubview(view)
            view.removeFromSuperview()
        }
        for queued in queue {
            let icon = MacIconView(.clock, size: 12, tint: Palette.nsTextTertiary)
            let words = MacLabel(ChatWords.text(of: queued.row.text), size: .meta, color: Palette.nsText, lines: 1)
            words.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
            let status = MacLabel(ChatWords.queued(queued.row), size: .meta, color: Palette.nsTextTertiary, lines: 1)
            status.setContentCompressionResistancePriority(.required, for: .horizontal)
            let spacer = NSView()
            spacer.translatesAutoresizingMaskIntoConstraints = false
            spacer.setContentHuggingPriority(.defaultLow, for: .horizontal)

            var items: [NSView] = [icon, words, status, spacer]
            if let sendNow = queued.sendNow {
                items.append(MacLinkButton("Send Now", action: sendNow))
            }
            if let takeBack = queued.takeBack {
                items.append(MacLinkButton("Take Back", action: takeBack))
            }
            let row = MacHStackView(spacing: 8, alignment: .centerY, arrangedSubviews: items)
            stack.addArrangedSubview(row)
        }
    }

    override func applyAppearance() {
        super.applyAppearance()
        layer?.backgroundColor = resolvedCGColor(Palette.nsWell)
    }
}
