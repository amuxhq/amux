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
        pillButton.elevation = .raised
        arrowButton.elevation = .raised

        pillButton.onClick(owner: self) { view in view.chat.jumpToNewest() }
        arrowButton.onClick(owner: self) { view in view.chat.jumpToNewest() }

        addSubview(pillButton)
        addSubview(arrowButton)
        pillButton.center(in: self)
        arrowButton.center(in: self)
    }

    func update(chat: any ChatSurface) {
        guard self.chat !== chat else { return }
        self.chat = chat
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

/// A button drawn as an inline link: accent text, no bezel.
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
        action: @escaping @MainActor () -> Void = {}
    ) {
        self.title = title
        self.label = MacLabel(title, size: size, color: Palette.nsAccent, lines: 1)
        self.button = MacButton(label: title, cornerRadius: 4, content: label)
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

/// Messages the agent has not taken yet, over the composer: those queued
/// behind its turn, then those still on their way or perhaps lost. Each is one
/// line, so the marks, words and choices line up down the list.
@MainActor
final class WaitingListView: MacView {
    struct Row: Equatable {
        let words: String
        let state: String
        /// It may not have arrived.
        var lost = false
        let choices: [Choice]
    }

    struct Choice: Equatable {
        let title: String
        let offer: Offer
    }

    private let stack = MacVStackView(
        spacing: 0,
        alignment: .width,
        insets: NSEdgeInsets(top: 4, left: 14, bottom: 4, right: 6)
    )
    private let press: @MainActor (Act) -> Void
    private var rows: [Row] = []

    init(press: @escaping @MainActor (Act) -> Void) {
        self.press = press
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        layer?.cornerRadius = Radius.card
        layer?.cornerCurve = .continuous
        addPinnedSubview(stack)
        applyAppearance()
    }

    static func rows(queue: [QueuedView], underway: [UnderwayView], host: String) -> [Row] {
        queue.map { one in
            Row(
                words: ChatWords.line(of: one.row.text), state: ChatWords.queued(one.row),
                choices: shown([("Send Now", one.sendNow), ("Take Back", one.withdraw)]))
        }
            + underway.map { one in
                Row(
                    words: ChatWords.line(of: one.prompt.text),
                    state: ChatWords.underway(one.prompt.underway, host: host) ?? "queued",
                    lost: one.prompt.underway == .mayNotHaveArrived,
                    choices: shown([("Send Again", one.resend), ("Discard", one.discard)]))
            }
    }

    private static func shown(_ offers: [(String, Offer)]) -> [Choice] {
        offers.filter { $0.1.shown }.map { Choice(title: $0.0, offer: $0.1) }
    }

    /// Built again only for a change, or a choice would be taken from under
    /// the pointer with every word the agent writes.
    func update(_ next: [Row]) {
        isHidden = next.isEmpty
        guard next != rows else { return }
        rows = next
        for view in stack.arrangedSubviews {
            stack.removeArrangedSubview(view)
            view.removeFromSuperview()
        }
        for row in next { stack.addArrangedSubview(line(row)) }
    }

    private func line(_ row: Row) -> NSView {
        let icon = MacIconView(
            row.lost ? .circleAlert : .clock, size: 13, tint: row.lost ? Palette.nsFailure : Palette.nsTextTertiary)
        let words = MacLabel(row.words, size: .body, color: Palette.nsText, lines: 1)
        words.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        // Takes what is left, so the choices stand at the right edge.
        let spacer = NSView()
        spacer.translatesAutoresizingMaskIntoConstraints = false
        spacer.setContentHuggingPriority(.defaultLow, for: .horizontal)
        let state = MacLabel(row.state, size: .meta, color: Palette.nsTextTertiary, lines: 1)
        state.setContentCompressionResistancePriority(.required, for: .horizontal)

        let choices = MacHStackView(spacing: 0, alignment: .centerY, arrangedSubviews: row.choices.map(button))
        let line = MacHStackView(spacing: 8, alignment: .centerY, arrangedSubviews: [icon, words, spacer, state, choices])
        line.constrainSize(height: 28)
        return line
    }

    private func button(_ choice: Choice) -> NSView {
        let label = MacLabel(choice.title, size: .meta, color: Palette.nsTextSecondary, lines: 1)
        let button = MacButton(
            label: choice.title, help: choice.offer.why.map(ChatWords.why), cornerRadius: Radius.tag)
        button.addSubview(label)
        label.center(in: button)
        button.widthAnchor.constraint(equalTo: label.widthAnchor, constant: 16).isActive = true
        button.constrainSize(height: 22)
        button.disabledAlpha = 0.4
        button.isEnabled = choice.offer.ready != nil
        button.onHoverChanged = { [weak label] over in
            label?.textColor = over ? Palette.nsText : Palette.nsTextSecondary
        }
        button.onClick = { [press] in
            if let ready = choice.offer.ready { press(ready) }
        }
        return button
    }

    override func applyAppearance() {
        super.applyAppearance()
        layer?.backgroundColor = resolvedCGColor(Palette.nsWell)
    }
}
