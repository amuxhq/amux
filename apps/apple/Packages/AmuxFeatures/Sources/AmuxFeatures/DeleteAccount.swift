import AmuxAppCore
import AmuxDesign
import AmuxValues
import UIKit

/// Overlay presenting either `RemoveAccount` or `DeleteAccount` confirmation
/// card above a dimmed scrim.
public final class DeleteAccountOverlayView: AmuxView, UITextFieldDelegate {
    private let phone: PhoneDoing
    private var question: LeavingQuestion?
    private var emailRev: UInt64?

    private let scrim = UIControl()
    private let card: FrostedView
    private let contentStack = VStackView(spacing: 12)
    private let emailField = UITextField()
    private var bottomConstraint: NSLayoutConstraint?

    // Persistent delete-mode subviews so typing in `emailField` never detaches
    // the field or drops keyboard focus / IME composition.
    private enum Mode: Equatable {
        case none, remove, delete, renews
    }
    private var mode: Mode = .none
    private var deleteFailedBox: VStackView?
    private var deleteFailedBody: ExplainLabel?
    private var deleteCancelBtn: ActionButton?
    private var deleteConfirmBtn: ActionButton?
    private var deleteCancelOffer: AmuxAppCore.Offer = .hidden
    private var deleteConfirmOffer: AmuxAppCore.Offer = .hidden

    public init(phone: PhoneDoing, design: Design = .app) {
        self.phone = phone
        self.card = FrostedView(
            finish: .panel, wash: 0.9, cornerRadius: design.metrics.floatRadius, design: design)
        super.init(design: design)
        translatesAutoresizingMaskIntoConstraints = false
        isHidden = true

        scrim.translatesAutoresizingMaskIntoConstraints = false
        scrim.backgroundColor = UIColor.black.withAlphaComponent(Glass.scrim)
        scrim.isAccessibilityElement = false
        scrim.addAction(UIAction { [weak self] _ in
            guard let self, let question = self.question else { return }
            self.dismiss(question)
        }, for: .touchUpInside)
        addPinnedSubview(scrim)

        card.contentView.addPinnedSubview(contentStack, inset: 16)
        addSubview(card)
        // Above the keyboard, so the email field and Delete stay in sight while typing.
        let bottom = card.bottomAnchor.constraint(equalTo: keyboardLayoutGuide.topAnchor, constant: -10)
        bottomConstraint = bottom
        NSLayoutConstraint.activate([
            card.leadingAnchor.constraint(equalTo: leadingAnchor, constant: 12),
            card.trailingAnchor.constraint(equalTo: trailingAnchor, constant: -12),
            bottom,
        ])

        emailField.translatesAutoresizingMaskIntoConstraints = false
        emailField.autocapitalizationType = .none
        emailField.autocorrectionType = .no
        emailField.keyboardType = .emailAddress
        emailField.returnKeyType = .done
        emailField.delegate = self
        emailField.accessibilityIdentifier = "delete.email"
        emailField.accessibilityLabel = String(localized: "Your email")
        emailField.addAction(UIAction { [weak self] _ in
            self?.emailChanged()
        }, for: .editingChanged)
    }

    public func update(question: LeavingQuestion?) {
        let wasVisible = self.question != nil
        self.question = question
        guard let question else {
            emailRev = nil
            mode = .none
            emailField.resignFirstResponder()
            isHidden = true
            return
        }
        isHidden = false
        if !wasVisible {
            alpha = 0
            Motion.animateStandard { self.alpha = 1 }
        }
        applyCard(question)
    }

    private func applyCard(_ question: LeavingQuestion) {
        switch question {
        case .remove(_, let email, let remove, let cancel):
            mode = .remove
            clearContentStack()
            card.accessibilityIdentifier = "remove"
            card.accessibilityValue = email
            let title = AmuxLabel(
                String(localized: "Remove \(email) from this phone?"),
                role: .screenTitle, ink: design.ink, design: design)
            let explain = ExplainLabel(
                String(localized: "Your amux.sh account, its subscription, and your agents and files on your devices stay as they are. This phone signs out and forgets the devices it paired for this account."),
                design: design)
            let cancelBtn = ActionButton(
                String(localized: "Cancel"), kind: .outline, fill: true,
                identifier: "remove.cancel", design: design
            ) { [weak self] in self?.phone.press(cancel) }
            let removeBtn = ActionButton(
                String(localized: "Remove"), kind: .destructive, fill: true,
                identifier: "remove.confirm", design: design
            ) { [weak self] in self?.phone.press(remove) }
            removeBtn.setEnabled(remove.ready != nil)
            contentStack.addArrangedSubview(title)
            contentStack.addArrangedSubview(explain)
            contentStack.addArrangedSubview(ButtonPairView([cancelBtn, removeBtn]))

        case .delete(_, let email, let typed, let failed, let delete, let cancel):
            card.accessibilityIdentifier = "delete"
            card.accessibilityValue = delete.working ? "deleting" : (failed != nil ? "failed" : "asking")
            if mode != .delete {
                mode = .delete
                clearContentStack()
                addDeleteHeader()

                let head = AmuxLabel(String(localized: "Nothing was deleted"), role: .bodyEmphasis, ink: design.ink, design: design)
                let body = ExplainLabel("", design: design)
                let box = VStackView(spacing: 4, arrangedSubviews: [head, body])
                box.isAccessibilityElement = true
                box.accessibilityIdentifier = "delete.failed"
                box.isHidden = true
                deleteFailedBox = box
                deleteFailedBody = body
                contentStack.addArrangedSubview(box)

                addEmailConfirmation()

                let cancelBtn = ActionButton(
                    String(localized: "Cancel"), kind: .outline, fill: true,
                    identifier: "delete.cancel", design: design
                ) { [weak self] in
                    guard let self else { return }
                    self.phone.press(self.deleteCancelOffer)
                }
                let deleteBtn = ActionButton(
                    String(localized: "Delete"), kind: .destructive, fill: true,
                    identifier: "delete.confirm", design: design
                ) { [weak self] in
                    guard let self else { return }
                    self.phone.press(self.deleteConfirmOffer)
                }
                deleteCancelBtn = cancelBtn
                deleteConfirmBtn = deleteBtn
                contentStack.addArrangedSubview(ButtonPairView([cancelBtn, deleteBtn]))
            }
            deleteCancelOffer = cancel
            deleteConfirmOffer = delete
            if let failed {
                let reason = PhoneNoticeWords.deletion(failed)
                deleteFailedBox?.isHidden = false
                deleteFailedBody?.text = reason
                deleteFailedBox?.accessibilityLabel = "\(String(localized: "Nothing was deleted")), \(reason)"
                deleteFailedBox?.accessibilityValue = reason
            } else {
                deleteFailedBox?.isHidden = true
            }
            updateEmailConfirmation(email: email, typed: typed, working: delete.working)
            deleteCancelBtn?.setEnabled(cancel.ready != nil)
            deleteConfirmBtn?.setTitle(delete.working ? String(localized: "Deleting…") : String(localized: "Delete"))
            deleteConfirmBtn?.setEnabled(delete.ready != nil)

        case .renews(_, _, let seller, let stop, let cancel):
            mode = .renews
            clearContentStack()
            card.accessibilityIdentifier = "delete"
            card.accessibilityValue = "blocked by \(PhoneNoticeWords.sellerName(seller))"
            addDeleteHeader()
            let place = PhoneNoticeWords.seller(seller)
            let head = AmuxLabel(String(localized: "Cancel renewal first"), role: .bodyEmphasis, ink: design.ink, design: design)
            let body = ExplainLabel(
                String(localized: "Cancel renewal through \(place), then return to delete this account."),
                design: design)
            let box = VStackView(spacing: 8, arrangedSubviews: [head, body])
            box.accessibilityIdentifier = "delete.blocked"
            box.accessibilityValue = PhoneNoticeWords.sellerName(seller)
            contentStack.addArrangedSubview(box)
            let cancelBtn = ActionButton(
                String(localized: "Not Now"), kind: .outline, fill: true,
                identifier: "delete.cancel", design: design
            ) { [weak self] in self?.phone.press(cancel) }
            let manageBtn = ActionButton(
                String(localized: "Cancel Renewal in \(place)"), kind: .primary, fill: true,
                identifier: "delete.manage", design: design
            ) { [weak self] in self?.phone.press(stop) }
            manageBtn.setEnabled(stop.ready != nil)
            contentStack.addArrangedSubview(ButtonPairView([cancelBtn, manageBtn]))
        }
    }

    private func clearContentStack() {
        for subview in contentStack.arrangedSubviews {
            contentStack.removeArrangedSubview(subview)
            subview.removeFromSuperview()
        }
        deleteFailedBox = nil
        deleteFailedBody = nil
        deleteCancelBtn = nil
        deleteConfirmBtn = nil
    }

    private func addDeleteHeader() {
        let title = AmuxLabel(String(localized: "Delete this account?"), role: .screenTitle, ink: design.ink, design: design)
        let c1 = ConsequenceView(.check, kept: true, String(localized: "Your agents and files stay on your devices."), design: design)
        let c2 = ConsequenceView(.x, kept: false, String(localized: "This phone can no longer reach them."), design: design)
        let list = VStackView(spacing: 9, arrangedSubviews: [c1, c2])
        contentStack.addArrangedSubview(title)
        contentStack.addArrangedSubview(list)
    }

    private func addEmailConfirmation() {
        let prompt = AmuxLabel(String(localized: "Type your email to confirm"), role: .caption, ink: design.inkFaint, design: design)
        let fieldBox = UIView()
        fieldBox.translatesAutoresizingMaskIntoConstraints = false
        fieldBox.backgroundColor = design.sunken.uiColor
        fieldBox.layer.cornerRadius = design.metrics.controlRadius
        fieldBox.layer.cornerCurve = .continuous
        fieldBox.constrainSize(height: 52)
        fieldBox.addPinnedSubview(emailField, insets: UIEdgeInsets(top: 0, left: 14, bottom: 0, right: 14))

        let group = VStackView(spacing: 8, arrangedSubviews: [prompt, fieldBox])
        contentStack.addArrangedSubview(group)
    }

    private func updateEmailConfirmation(email: String, typed: Given, working: Bool) {
        emailField.placeholder = email
        emailField.font = design.uiFont(.mono, traits: traitCollection)
        emailField.textColor = design.ink.uiColor
        emailField.isEnabled = !working
        if emailRev != typed.rev {
            emailRev = typed.rev
            emailField.text = typed.words.text
        }
        emailField.accessibilityValue = emailField.text
    }

    private func emailChanged() {
        guard case .delete(_, _, let typed, _, _, _)? = question,
              let rev = emailRev
        else { return }
        let now = emailField.text ?? ""
        emailField.accessibilityValue = now
        guard now != typed.words.text else { return }
        phone.act(fieldTyped(field: .accountEmail, words: AmuxAppCore.Words(text: now, files: []), rev: rev))
    }

    public func textFieldShouldReturn(_ textField: UITextField) -> Bool {
        if case .delete(_, _, _, _, let delete, _)? = question {
            phone.press(delete)
        }
        return true
    }

    private func dismiss(_ question: LeavingQuestion) {
        switch question {
        case .remove(_, _, _, let cancel),
             .delete(_, _, _, _, _, let cancel),
             .renews(_, _, _, _, let cancel):
            phone.press(cancel)
        }
    }
}
