import AmuxValues
import AmuxWords
import AppKit

/// The commands a message matches as it is written.
@MainActor
final class CommandListView: MacView {
    struct Item {
        let command: CommandView
        let lit: Bool
        let pick: @MainActor () -> Void
    }

    private let stack = MacVStackView(
        spacing: 0,
        alignment: .width,
        insets: NSEdgeInsets(top: 6, left: 6, bottom: 0, right: 6)
    )

    init(commands: [Item] = []) {
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        addPinnedSubview(stack)
        update(commands: commands)
    }

    func update(commands: [Item]) {
        for view in stack.arrangedSubviews {
            stack.removeArrangedSubview(view)
            view.removeFromSuperview()
        }
        isHidden = commands.isEmpty
        for one in commands {
            let name = MacLabel(ChatWords.command(one.command), size: .callout, mono: true, color: Palette.nsText, lines: 1)
            name.setContentHuggingPriority(.required, for: .horizontal)
            name.setContentCompressionResistancePriority(.required, for: .horizontal)
            let desc = MacLabel(one.command.description, size: .meta, color: Palette.nsTextSecondary, lines: 1)
            desc.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
            let spacer = NSView()
            spacer.translatesAutoresizingMaskIntoConstraints = false
            spacer.setContentHuggingPriority(.defaultLow, for: .horizontal)
            let row = MacHStackView(
                spacing: 8,
                alignment: .centerY,
                insets: NSEdgeInsets(top: 0, left: 10, bottom: 0, right: 10),
                arrangedSubviews: [name, desc, spacer]
            )
            let button = MacButton(label: ChatWords.command(one.command), cornerRadius: Radius.row, content: row)
            button.normalFill = one.lit ? Palette.nsSelection : nil
            button.hoverFill = Palette.nsHover
            button.constrainSize(height: 26)
            button.onClick = one.pick
            stack.addArrangedSubview(button)
        }
    }
}

/// How a composer is drawn around its field, whoever keeps the message.
@MainActor
final class ComposerFrameView: MacView {
    let field: DraftFieldHandle
    var dropFolder: @MainActor (URL) -> Bool = { _ in false }

    let aboveContainer = MacVStackView(spacing: 0, alignment: .width)
    let wordsContainer = NSView()
    let controlsStack = MacHStackView(spacing: 2, alignment: .centerY)
    let actionContainer = NSView()

    var isFocused: Bool = false {
        didSet {
            if isFocused != oldValue { applyAppearance() }
        }
    }
    var isDroppingIn: Bool = false {
        didSet {
            if isDroppingIn != oldValue { applyAppearance() }
        }
    }
    private var isDroppingRound: Bool = false {
        didSet {
            if isDroppingRound != oldValue { applyAppearance() }
        }
    }

    private let cardLayerView = MacView()

    init(
        field: DraftFieldHandle,
        dropFolder: @escaping @MainActor (URL) -> Bool = { _ in false },
        wordsView: NSView? = nil,
        controls: [NSView] = [],
        actionView: NSView? = nil
    ) {
        self.field = field
        self.dropFolder = dropFolder
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false

        cardLayerView.translatesAutoresizingMaskIntoConstraints = false
        cardLayerView.layer?.cornerRadius = Radius.composer
        cardLayerView.layer?.cornerCurve = .continuous
        cardLayerView.layer?.borderWidth = 1
        cardLayerView.layer?.masksToBounds = false
        addPinnedSubview(cardLayerView)

        wordsContainer.translatesAutoresizingMaskIntoConstraints = false
        actionContainer.translatesAutoresizingMaskIntoConstraints = false

        let wordsWrapper = NSView()
        wordsWrapper.translatesAutoresizingMaskIntoConstraints = false
        wordsWrapper.addPinnedSubview(
            wordsContainer, insets: NSEdgeInsets(top: 14, left: 16, bottom: 4, right: 16))

        let controlsRow = MacHStackView(
            spacing: 6,
            alignment: .centerY,
            arrangedSubviews: [controlsStack, actionContainer]
        )
        // A stack centres its views on its whole height, so the space below
        // the row sits outside it rather than in unequal insets.
        let bottomRow = NSView()
        bottomRow.translatesAutoresizingMaskIntoConstraints = false
        bottomRow.addPinnedSubview(
            controlsRow, insets: NSEdgeInsets(top: 0, left: 8, bottom: 8, right: 8))
        controlsStack.setContentHuggingPriority(.defaultLow, for: .horizontal)
        actionContainer.setContentHuggingPriority(.required, for: .horizontal)
        actionContainer.setContentCompressionResistancePriority(.required, for: .horizontal)

        let bodyStack = MacVStackView(
            spacing: 0,
            alignment: .width,
            arrangedSubviews: [aboveContainer, wordsWrapper, bottomRow]
        )
        cardLayerView.addPinnedSubview(bodyStack)

        if let wordsView { setWordsView(wordsView) }
        for view in controls { controlsStack.addArrangedSubview(view) }
        if let actionView { setActionView(actionView) }

        registerForDraggedTypes([.fileURL])
        applyAppearance()
    }

    func setWordsView(_ view: NSView) {
        for existing in wordsContainer.subviews { existing.removeFromSuperview() }
        wordsContainer.addPinnedSubview(view)
    }

    func setActionView(_ view: NSView) {
        for existing in actionContainer.subviews { existing.removeFromSuperview() }
        actionContainer.addPinnedSubview(view)
    }

    override func mouseDown(with event: NSEvent) {
        field.focus()
    }

    override func draggingEntered(_ sender: any NSDraggingInfo) -> NSDragOperation {
        guard !Self.fileURLs(from: sender.draggingPasteboard).isEmpty else { return [] }
        isDroppingRound = true
        return .copy
    }

    override func draggingExited(_ sender: (any NSDraggingInfo)?) {
        isDroppingRound = false
    }

    override func draggingEnded(_ sender: any NSDraggingInfo) {
        isDroppingRound = false
    }

    override func performDragOperation(_ sender: any NSDraggingInfo) -> Bool {
        isDroppingRound = false
        let urls = Self.fileURLs(from: sender.draggingPasteboard)
        guard !urls.isEmpty else { return false }
        if let folder = urls.first(where: \.hasDirectoryPath) {
            return dropFolder(folder)
        }
        field.attach(urls)
        return true
    }

    private static func fileURLs(from board: NSPasteboard) -> [URL] {
        let options: [NSPasteboard.ReadingOptionKey: Any] = [.urlReadingFileURLsOnly: true]
        return (board.readObjects(forClasses: [NSURL.self], options: options) as? [URL])?.filter(\.isFileURL) ?? []
    }

    override func applyAppearance() {
        super.applyAppearance()
        let isDark = effectiveAppearance.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua
        cardLayerView.layer?.backgroundColor = resolvedCGColor(Palette.nsRaised)
        let border: NSColor =
            if isDroppingIn || isDroppingRound {
                Palette.nsAccent
            } else if isFocused {
                Palette.nsText.withAlphaComponent(0.16)
            } else {
                Palette.nsLine
            }
        cardLayerView.layer?.borderColor = resolvedCGColor(border)
        // On white a hairline alone leaves it flat; on black a shadow would not show.
        cardLayerView.layer?.shadowColor = NSColor.black.cgColor
        cardLayerView.layer?.shadowOpacity = isDark ? 0 : 0.06
        cardLayerView.layer?.shadowRadius = 10
        cardLayerView.layer?.shadowOffset = CGSize(width: 0, height: 3)
    }
}

/// Picks files to attach where the field's caret is.
@MainActor
final class AttachButtonView: MacView {
    let field: DraftFieldHandle
    var message: String
    private let button: MacButton

    init(field: DraftFieldHandle, message: String) {
        self.field = field
        self.message = message
        let icon = MacIconView(.paperclip, size: 16, tint: Palette.nsTextSecondary, optical: false)
        let holder = NSView()
        holder.translatesAutoresizingMaskIntoConstraints = false
        holder.addSubview(icon)
        icon.center(in: holder)
        self.button = MacButton(label: "Attach files", help: "Attach files", cornerRadius: Radius.row, content: holder)
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        button.onClick(owner: self) { view in view.pick() }
        addPinnedSubview(button)
        constrainSize(width: Metrics.control, height: Metrics.control)
    }

    private func pick() {
        let panel = NSOpenPanel()
        panel.allowsMultipleSelection = true
        panel.canChooseDirectories = false
        panel.message = message
        if panel.runModal() == .OK { field.attach(panel.urls) }
    }
}

/// The round button at the composer's end: send, stop, or a spinner while
/// an agent starts. Resuming an agent that exited is sending to it.
@MainActor
final class RoundButtonView: MacView {
    enum Face: Equatable {
        case send
        case stop
        case starting
    }

    private var face: Face
    private var enabled: Bool
    private var action: @MainActor () -> Void
    private var isPressed = false

    private let sendIcon = MacIconView(.send, size: 14, tint: Palette.nsOnPrimary, optical: false)
    private let stopSquare = NSView()
    private let spinner = NSProgressIndicator()

    init(
        face: Face = .send,
        enabled: Bool = false,
        help: String = "",
        action: @escaping @MainActor () -> Void = {}
    ) {
        self.face = face
        self.enabled = enabled
        self.action = action
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        constrainSize(width: Metrics.send, height: Metrics.send)
        layer?.cornerRadius = Metrics.send / 2
        layer?.cornerCurve = .continuous

        stopSquare.translatesAutoresizingMaskIntoConstraints = false
        stopSquare.wantsLayer = true
        stopSquare.layer?.cornerRadius = 2
        stopSquare.layer?.cornerCurve = .continuous
        stopSquare.constrainSize(width: 9, height: 9)

        spinner.translatesAutoresizingMaskIntoConstraints = false
        spinner.style = .spinning
        spinner.controlSize = .small
        spinner.isIndeterminate = true

        addSubview(sendIcon)
        addSubview(stopSquare)
        addSubview(spinner)
        sendIcon.center(in: self)
        stopSquare.center(in: self)
        spinner.center(in: self)

        setAccessibilityElement(true)
        setAccessibilityRole(.button)

        update(face: face, enabled: enabled, help: help, action: action)
    }

    func update(
        face: Face,
        enabled: Bool,
        help: String,
        action: @escaping @MainActor () -> Void
    ) {
        self.face = face
        self.enabled = enabled
        self.action = action
        toolTip = help.isEmpty ? nil : help
        setAccessibilityLabel(spoken)
        setAccessibilityEnabled(enabled)

        sendIcon.isHidden = face != .send
        stopSquare.isHidden = face != .stop
        spinner.isHidden = face != .starting
        if face == .starting {
            spinner.startAnimation(nil)
        } else {
            spinner.stopAnimation(nil)
        }
        applyAppearance()
    }

    private var spoken: String {
        switch face {
        case .send: "Send"
        case .stop: "Stop"
        case .starting: "Starting"
        }
    }

    /// A press on it when it has nothing to do is a press on the composer,
    /// which takes the keys.
    override func hitTest(_ point: NSPoint) -> NSView? {
        enabled ? super.hitTest(point) : nil
    }

    override func mouseDown(with event: NSEvent) {
        isPressed = true
        applyAppearance()
    }

    override func mouseUp(with event: NSEvent) {
        let wasPressed = isPressed
        isPressed = false
        applyAppearance()
        let point = convert(event.locationInWindow, from: nil)
        if enabled && wasPressed && bounds.contains(point) {
            action()
        }
    }

    override func accessibilityPerformPress() -> Bool {
        guard enabled else { return false }
        action()
        return true
    }

    override func applyAppearance() {
        super.applyAppearance()
        let fill: NSColor =
            if !enabled {
                Palette.nsText.withAlphaComponent(0.12)
            } else if isPressed {
                Palette.nsPrimary.withAlphaComponent(0.8)
            } else {
                Palette.nsPrimary
            }
        let glyph: NSColor = enabled ? Palette.nsOnPrimary : Palette.nsTextSecondary
        layer?.backgroundColor = resolvedCGColor(fill)
        sendIcon.tint = glyph
        stopSquare.layer?.backgroundColor = resolvedCGColor(glyph)
    }
}

/// A control under the composer: what it is set to, perhaps an icon, and
/// a chevron where it opens a menu.
@MainActor
final class ChipLabelView: MacView {
    private let stack: MacHStackView
    private let iconView: MacIconView
    private let titleLabel: MacLabel
    private let detailLabel: MacLabel
    private let chevronView: MacIconView

    init(
        icon: Glyph? = nil,
        text: String? = nil,
        detail: String? = nil,
        tint: NSColor = Palette.nsTextSecondary,
        menu: Bool = true
    ) {
        self.iconView = MacIconView(icon ?? .icon(.agent), size: 13, tint: tint, brand: true)
        self.titleLabel = MacLabel(text ?? "", size: .body, color: tint, lines: 1)
        self.detailLabel = MacLabel(detail ?? "", size: .body, color: Palette.nsTextSecondary, lines: 1)
        self.chevronView = MacIconView(.chevronDown, size: 11, tint: Palette.nsTextTertiary)
        self.stack = MacHStackView(
            spacing: 5,
            alignment: .centerY,
            insets: NSEdgeInsets(top: 0, left: 8, bottom: 0, right: 8),
            arrangedSubviews: [iconView, titleLabel, detailLabel, chevronView]
        )
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        addPinnedSubview(stack)
        constrainSize(height: Metrics.control)
        update(icon: icon, text: text, detail: detail, tint: tint, menu: menu)
    }

    /// `warning` is the part of `detail` that is said in the colour of a
    /// caution.
    func update(
        icon: Glyph?,
        text: String?,
        detail: String? = nil,
        warning: String? = nil,
        tint: NSColor = Palette.nsTextSecondary,
        menu: Bool = true
    ) {
        if let icon {
            iconView.glyph = icon
            iconView.tint = tint
            iconView.isHidden = false
        } else {
            iconView.isHidden = true
        }
        if let text, !text.isEmpty {
            titleLabel.stringValue = text
            titleLabel.textColor = tint
            titleLabel.isHidden = false
        } else {
            titleLabel.isHidden = true
        }
        if let detail, !detail.isEmpty {
            detailLabel.stringValue = detail
            if let warning, let part = detail.range(of: warning, options: .backwards) {
                let said = NSMutableAttributedString(attributedString: detailLabel.attributedStringValue)
                said.addAttribute(
                    .foregroundColor, value: Palette.nsCaution, range: NSRange(part, in: detail))
                detailLabel.attributedStringValue = said
            }
            detailLabel.isHidden = false
        } else {
            detailLabel.isHidden = true
        }
        chevronView.isHidden = !menu
    }
}
