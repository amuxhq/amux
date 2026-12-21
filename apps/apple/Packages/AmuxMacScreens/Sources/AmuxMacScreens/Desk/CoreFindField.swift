import AmuxAppCore
import AmuxMirror
import AmuxValues
import AmuxWords
import AppKit

/// A search field whose words the core keeps (`Given`), wired directly to
/// `MacEnvironment.current.keys` for programmatic focus and forwarding Up/Down,
/// Return (with modifiers), and Escape to the list beneath it.
final class CoreFindFieldView: MacView, FieldFocusDelegate {
    private let fieldId: FieldId
    private let desk: DeskDoing
    private var rev: UInt64?
    private var lastGivenText = ""

    var onMove: @MainActor (Int) -> Void = { _ in }
    var onEnter: @MainActor (NSEvent.ModifierFlags) -> Void = { _ in }
    var onEscape: @MainActor () -> Void = {}

    private let iconView = MacIconView(.search, size: 14, tint: Palette.nsTextTertiary)
    let textField = MacTextField()
    private let clearButton: MacButton
    private let hintLabel: MacLabel
    private var hintText: String
    private weak var registeredKeys: FocusFollower<KeysTarget>?

    init(
        field: FieldId,
        given: Given,
        prompt: String,
        hint: String = "",
        desk: DeskDoing,
        move: @escaping @MainActor (Int) -> Void = { _ in },
        enter: @escaping @MainActor (NSEvent.ModifierFlags) -> Void = { _ in },
        escape: @escaping @MainActor () -> Void = {}
    ) {
        self.fieldId = field
        self.desk = desk
        self.hintText = hint
        self.onMove = move
        self.onEnter = enter
        self.onEscape = escape

        let clearIcon = MacIconView(.x, size: 12, tint: Palette.nsTextSecondary, optical: false)
        let clearHolder = NSView()
        clearHolder.translatesAutoresizingMaskIntoConstraints = false
        clearHolder.addSubview(clearIcon)
        clearIcon.center(in: clearHolder)
        self.clearButton = MacButton(label: "Clear", help: "Clear", cornerRadius: Radius.tag, content: clearHolder)
        self.hintLabel = MacLabel(hint, size: .caption, color: Palette.nsTextTertiary, lines: 1)

        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        layer?.cornerRadius = Radius.control
        layer?.cornerCurve = .continuous
        constrainSize(height: 30)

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
        clearButton.onClick(owner: self) { view in
            view.clearText()
        }

        let row = MacHStackView(
            spacing: 8,
            alignment: .centerY,
            insets: NSEdgeInsets(top: 0, left: 10, bottom: 0, right: 10),
            arrangedSubviews: [iconView, textField, clearButton, hintLabel]
        )
        addPinnedSubview(row)

        update(given: given)
        applyAppearance()
    }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        syncActiveState()
    }

    override func didChangeSurfaceActive(_ active: Bool) {
        super.didChangeSurfaceActive(active)
        syncActiveState()
    }

    // Asked for while hidden, the keys come once the field shows.
    override func viewDidUnhide() {
        super.viewDidUnhide()
        syncActiveState()
    }

    private func syncActiveState() {
        let active = window != nil && isSurfaceActive
        textField.isEditable = active
        if active {
            let keys = MacEnvironment.current.keys
            registeredKeys = keys
            keys?.mount(.field(fieldId)) { [weak self] in
                guard let self, isSurfaceActive, !isHiddenOrHasHiddenAncestor, let window else { return false }
                return window.makeFirstResponder(self.textField)
            }
        } else {
            registeredKeys?.unmount(.field(fieldId))
            registeredKeys = nil
        }
    }

    override func applyAppearance() {
        super.applyAppearance()
        layer?.backgroundColor = resolvedCGColor(Palette.nsHover)
    }

    func update(given: Given, prompt: String? = nil, hint: String? = nil) {
        if let prompt { textField.placeholderString = prompt }
        if let hint {
            hintText = hint
            hintLabel.stringValue = hint
        }
        lastGivenText = given.words.text
        if given.rev != rev {
            rev = given.rev
            if textField.stringValue != given.words.text {
                textField.stringValue = given.words.text
            }
        }
        updateAccessories()
    }

    private func updateAccessories() {
        let empty = textField.stringValue.isEmpty
        clearButton.isHidden = empty
        hintLabel.isHidden = !empty || hintText.isEmpty
    }

    private func clearText() {
        textField.stringValue = ""
        updateAccessories()
        guard let rev, lastGivenText != "" else { return }
        lastGivenText = ""
        desk.act(fieldTyped(field: fieldId, words: AmuxAppCore.Words(text: "", files: []), rev: rev))
    }

    func fieldTookFocus() {
        (registeredKeys ?? MacEnvironment.current.keys)?.took(.field(fieldId))
    }

    func controlTextDidEndEditing(_ obj: Notification) {
        (registeredKeys ?? MacEnvironment.current.keys)?.lost(.field(fieldId))
    }

    func controlTextDidChange(_ obj: Notification) {
        updateAccessories()
        guard let rev else { return }
        let now = textField.stringValue
        guard now != lastGivenText else { return }
        lastGivenText = now
        desk.act(fieldTyped(field: fieldId, words: AmuxAppCore.Words(text: now, files: []), rev: rev))
    }

    func control(_ control: NSControl, textView: NSTextView, doCommandBy commandSelector: Selector) -> Bool {
        switch commandSelector {
        case #selector(NSResponder.moveDown(_:)):
            onMove(1)
            return true
        case #selector(NSResponder.moveUp(_:)):
            onMove(-1)
            return true
        case #selector(NSResponder.insertNewline(_:)):
            onEnter(NSApp.currentEvent?.modifierFlags ?? [])
            return true
        case .noCommand where NSApp.currentEvent?.isCommandReturn == true:
            onEnter(NSApp.currentEvent?.modifierFlags ?? [])
            return true
        case #selector(NSResponder.cancelOperation(_:)):
            onEscape()
            return true
        default:
            return false
        }
    }
}
