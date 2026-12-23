import AmuxAppCore
import AmuxValues
import AmuxWords
import AppKit

/// Renaming an agent: its name as typed, kept by the core, and why the last
/// try was refused.
final class RenameSheetView: MacView {
    private let desk: DeskDoing
    private var renameOffer: Offer
    private var cancelOffer: Offer
    private var fieldId: FieldId

    private let titleLabel = MacLabel("", size: .title, weight: .semibold, color: Palette.nsText, lines: 0)
    private var nameField: GivenFieldView
    private let refusedLabel = MacLabel("", size: .body, color: Palette.nsFailure, lines: 0)
    private let cancelButton = MacPillButton("Cancel", style: .quiet)
    private let renameButton = MacPillButton("Rename", style: .prominent)
    private let root: MacVStackView

    static func words(_ refused: NotDone) -> String {
        switch refused {
        case .unreachable: "Its device can’t be reached."
        case .notCarried(let why), .unpaired(let why), .refused(let why): why
        case .mayHaveBeen: "No answer came, so it may have been renamed."
        }
    }

    init(
        profile: ByteKey,
        card: FleetCard,
        name: Given,
        refused: NotDone?,
        rename: Offer,
        cancel: Offer,
        desk: DeskDoing
    ) {
        self.desk = desk
        self.renameOffer = rename
        self.cancelOffer = cancel
        self.fieldId = .agentName(ChatId(profile: profile, agent: card.agent))
        self.nameField = GivenFieldView(field: fieldId, given: name, prompt: "Name", desk: desk)
        self.root = MacVStackView(
            spacing: 14,
            alignment: .leading,
            insets: NSEdgeInsets(top: 20, left: 20, bottom: 20, right: 20)
        )
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        widthAnchor.constraint(equalToConstant: 400).isActive = true

        nameField.onSubmit = { [weak self] in
            guard let self else { return }
            self.desk.press(self.renameOffer)
        }

        let spacer = NSView()
        spacer.translatesAutoresizingMaskIntoConstraints = false
        spacer.setContentHuggingPriority(.defaultLow, for: .horizontal)

        cancelButton.onClick = { [weak self] in
            guard let self else { return }
            self.desk.press(self.cancelOffer)
        }
        renameButton.onClick = { [weak self] in
            guard let self else { return }
            self.desk.press(self.renameOffer)
        }

        let buttonRow = MacHStackView(
            spacing: 8,
            alignment: .centerY,
            arrangedSubviews: [spacer, cancelButton, renameButton]
        )

        root.addArrangedSubview(titleLabel)
        root.addArrangedSubview(nameField)
        root.addArrangedSubview(refusedLabel)
        root.addArrangedSubview(buttonRow)
        addPinnedSubview(root)

        titleLabel.pinHorizontal(to: root, leading: 20, trailing: 20)
        nameField.pinHorizontal(to: root, leading: 20, trailing: 20)
        refusedLabel.pinHorizontal(to: root, leading: 20, trailing: 20)
        buttonRow.pinHorizontal(to: root, leading: 20, trailing: 20)

        update(profile: profile, card: card, name: name, refused: refused, rename: rename, cancel: cancel)
        applyAppearance()
    }

    func update(
        profile: ByteKey,
        card: FleetCard,
        name: Given,
        refused: NotDone?,
        rename: Offer,
        cancel: Offer
    ) {
        renameOffer = rename
        cancelOffer = cancel

        let nextFieldId: FieldId = .agentName(ChatId(profile: profile, agent: card.agent))
        if nextFieldId != fieldId {
            fieldId = nextFieldId
            let replacement = GivenFieldView(field: nextFieldId, given: name, prompt: "Name", desk: desk)
            replacement.onSubmit = { [weak self] in
                guard let self else { return }
                self.desk.press(self.renameOffer)
            }
            if let index = root.arrangedSubviews.firstIndex(of: nameField) {
                root.removeArrangedSubview(nameField)
                nameField.removeFromSuperview()
                root.insertArrangedSubview(replacement, at: index)
                replacement.pinHorizontal(to: root, leading: 20, trailing: 20)
            }
            nameField = replacement
        } else {
            nameField.update(given: name)
        }

        titleLabel.stringValue = "Rename \u{201C}\(card.name)\u{201D}"

        if let refused {
            refusedLabel.stringValue = Self.words(refused)
            refusedLabel.isHidden = false
        } else {
            refusedLabel.isHidden = true
        }

        cancelButton.isHidden = !cancel.shown
        cancelButton.isEnabled = cancel.ready != nil

        renameButton.isHidden = !rename.shown
        renameButton.isEnabled = rename.ready != nil
    }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if let window {
            DispatchQueue.main.async { [weak self, weak window] in
                guard let self, let window, self.window === window else { return }
                window.makeFirstResponder(self.nameField)
            }
        }
    }

    override func applyAppearance() {
        super.applyAppearance()
        layer?.backgroundColor = resolvedCGColor(Palette.nsRaised)
    }

    override func performKeyEquivalent(with event: NSEvent) -> Bool {
        let mods = event.modifierFlags.intersection(.deviceIndependentFlagsMask)
        if (event.keyCode == 53 && mods.isEmpty) || (mods == .command && event.charactersIgnoringModifiers == ".") {
            if cancelOffer.ready != nil {
                desk.press(cancelOffer)
                return true
            }
        }
        if (event.keyCode == 36 || event.keyCode == 76) && mods.isEmpty {
            if renameOffer.ready != nil {
                desk.press(renameOffer)
                return true
            }
        }
        return super.performKeyEquivalent(with: event)
    }

    override func cancelOperation(_ sender: Any?) {
        if cancelOffer.ready != nil {
            desk.press(cancelOffer)
        }
    }
}
