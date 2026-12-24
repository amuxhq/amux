import AmuxAppCore
import AmuxCore
import AmuxDesign
import AmuxMirror
import AmuxValues
import AmuxWords
import UIKit

/// Presents, updates in place, and dismisses the core's `AgentsView.question`
/// (rename, settle, or delete confirmation) over whichever view controller
/// carries it.
@MainActor
public final class AgentQuestionCoordinator {
    private weak var presentedSheet: AgentQuestionSheetController?

    public init() {}

    public func reconcile(
        agents: AgentsView?,
        presenter: UIViewController?,
        phone: PhoneDoing,
        design: Design = .app
    ) {
        if let sheet = presentedSheet, sheet.presentingViewController == nil {
            presentedSheet = nil
        }

        guard let agents, let question = agents.question else {
            if let sheet = presentedSheet {
                presentedSheet = nil
                // The rename field lets go first: taken off screen while it
                // holds the keyboard, it leaves the keyboard up with nothing
                // to type into.
                sheet.view.endEditing(true)
                sheet.dismiss(animated: false)
            }
            return
        }

        if let sheet = presentedSheet {
            sheet.update(profile: agents.profile, question: question, phone: phone)
            return
        }

        guard let presenter else { return }
        var top = presenter
        while let next = top.presentedViewController, !next.isBeingDismissed {
            top = next
        }
        guard top.viewIfLoaded?.window != nil else { return }

        let sheet = AgentQuestionSheetController(
            profile: agents.profile,
            question: question,
            phone: phone,
            design: design
        )
        sheet.modalPresentationStyle = .overFullScreen
        sheet.modalTransitionStyle = .crossDissolve
        presentedSheet = sheet
        top.present(sheet, animated: false)
    }
}

/// Transparent full-screen modal presenting the frosted Rename, Settle, or
/// Delete confirmation card above a dimmed scrim.
private final class AgentQuestionSheetController: AmuxViewController, UITextFieldDelegate {
    private var profile: ByteKey
    private var question: AgentQuestion
    private var phone: PhoneDoing

    private let scrim = UIControl()
    private let card: FrostedView
    private let contentStack = VStackView(spacing: 12, alignment: .fill)

    // Rename persistent controls (kept alive across live validation updates so
    // keyboard focus, caret, and IME composition stay intact)
    private var activeKind: QuestionKind?
    private var renameHeld: Given?
    private var renameTitleLabel: AmuxLabel?
    private var renameField: UITextField?
    private var renameProblemLabel: AmuxLabel?
    private var renameCancelButton: ActionButton?
    private var renameConfirmButton: ActionButton?
    private var didFocusRename = false

    private enum QuestionKind: Equatable {
        case rename(AgentKey)
        case settle(AgentKey)
        case delete(AgentKey)
    }

    init(
        profile: ByteKey,
        question: AgentQuestion,
        phone: PhoneDoing,
        design: Design = .app
    ) {
        self.profile = profile
        self.question = question
        self.phone = phone
        self.card = FrostedView(
            finish: .panel,
            cornerRadius: design.metrics.floatRadius,
            design: design
        )
        super.init(design: design)
    }

    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = .clear

        scrim.translatesAutoresizingMaskIntoConstraints = false
        scrim.backgroundColor = UIColor.black.withAlphaComponent(0.28)
        scrim.isAccessibilityElement = false
        scrim.addAction(UIAction { [weak self] _ in
            guard let self else { return }
            self.cancelActive()
        }, for: .touchUpInside)
        view.addPinnedSubview(scrim)

        card.contentView.addPinnedSubview(contentStack, inset: 16)
        view.addSubview(card)
        NSLayoutConstraint.activate([
            card.leadingAnchor.constraint(equalTo: view.leadingAnchor, constant: 12),
            card.trailingAnchor.constraint(equalTo: view.trailingAnchor, constant: -12),
            card.bottomAnchor.constraint(equalTo: view.keyboardLayoutGuide.topAnchor, constant: -12),
        ])

        render()
    }

    override func viewDidAppear(_ animated: Bool) {
        super.viewDidAppear(animated)
        if case .rename = question, !didFocusRename {
            didFocusRename = true
            renameField?.becomeFirstResponder()
        }
    }

    override func applyAppearance() {
        super.applyAppearance()
        renameField?.font = design.uiFont(.mono, traits: traitCollection)
    }

    func update(profile: ByteKey, question: AgentQuestion, phone: PhoneDoing) {
        self.profile = profile
        self.question = question
        self.phone = phone
        if isViewLoaded {
            render()
        }
    }

    private func render() {
        let nextKind: QuestionKind
        switch question {
        case .rename(let card, _, _, _, _): nextKind = .rename(card.agent)
        case .settle(let card, _, _, _): nextKind = .settle(card.agent)
        case .delete(let card, _, _, _): nextKind = .delete(card.agent)
        }

        if case .rename(let fleetCard, let name, let refused, let rename, let cancelOffer) = question {
            if activeKind != nextKind {
                activeKind = nextKind
                didFocusRename = false
                renameHeld = nil
                buildRenameCard(
                    fleetCard: fleetCard,
                    name: name,
                    refused: refused,
                    rename: rename,
                    cancelOffer: cancelOffer
                )
                if view.window != nil, !didFocusRename {
                    didFocusRename = true
                    renameField?.becomeFirstResponder()
                }
            } else {
                updateRenameCard(
                    fleetCard: fleetCard,
                    name: name,
                    refused: refused,
                    rename: rename,
                    cancelOffer: cancelOffer
                )
            }
            return
        }

        activeKind = nextKind
        renameField?.resignFirstResponder()
        renameField = nil
        renameTitleLabel = nil
        renameProblemLabel = nil
        renameCancelButton = nil
        renameConfirmButton = nil
        renameHeld = nil
        didFocusRename = false

        clearContentStack()

        switch question {
        case .rename:
            break

        case .settle(let fleetCard, let warning, let settle, let cancelOffer):
            let name = cardName(fleetCard)
            let cuts = ChatWords.closeCuts(name: name, warning)
            let endsForGood = ChatWords.settleEndsForGood(provider: fleetCard.providerName, warning)
            let said = [cuts, endsForGood].compactMap { $0 }.joined(separator: " ")

            card.isAccessibilityElement = false
            card.accessibilityIdentifier = "chat.settle.card"
            card.accessibilityLabel = said
            card.setAmuxReport("chat.settle.card", label: said)

            let title = AmuxLabel(
                String(localized: "Settle \(name)?"),
                role: .screenTitle,
                ink: design.ink,
                design: design
            )
            contentStack.addArrangedSubview(title)

            if let cuts {
                let cutsLabel = AmuxLabel(cuts, role: .detail, ink: design.ink, design: design)
                cutsLabel.isAccessibilityElement = true
                cutsLabel.accessibilityIdentifier = "chat.settle.cuts"
                cutsLabel.accessibilityLabel = cuts
                contentStack.addArrangedSubview(cutsLabel)
            }

            contentStack.addArrangedSubview(
                makeConsequenceRow(.x, kept: false, String(localized: "Settling stops it now."))
            )
            if let endsForGood {
                contentStack.addArrangedSubview(makeConsequenceRow(.x, kept: false, endsForGood))
                contentStack.addArrangedSubview(
                    makeConsequenceRow(.check, kept: true, String(localized: "Its chat and edits stay."))
                )
            } else {
                contentStack.addArrangedSubview(
                    makeConsequenceRow(
                        .check,
                        kept: true,
                        String(localized: "Its chat and edits stay. A message resumes it.")
                    )
                )
            }

            let cancelBtn = ActionButton(
                String(localized: "Cancel"),
                kind: .outline,
                fill: true,
                identifier: "chat.settle.cancel",
                accessibilityLabel: String(localized: "Cancel"),
                design: design
            ) { [weak self] in
                self?.phone.press(cancelOffer)
            }
            let confirmBtn = ActionButton(
                String(localized: "Settle"),
                kind: .destructive,
                fill: true,
                identifier: "chat.settle.confirm",
                accessibilityLabel: String(localized: "Settle"),
                design: design
            ) { [weak self] in
                self?.phone.press(settle)
            }
            confirmBtn.setEnabled(settle.ready != nil)
            contentStack.addArrangedSubview(ButtonPairView([cancelBtn, confirmBtn]))

        case .delete(let fleetCard, let warning, let delete, let cancelOffer):
            let name = cardName(fleetCard)
            let message = DeleteWords.message(descendants: fleetCard.descendants, warning: warning)

            card.isAccessibilityElement = false
            card.accessibilityIdentifier = "chat.delete.card"
            card.accessibilityLabel = message
            card.setAmuxReport("chat.delete.card", label: message)

            let title = AmuxLabel(
                String(localized: "Delete \(name)?"),
                role: .screenTitle,
                ink: design.ink,
                design: design
            )
            let body = AmuxLabel(message, role: .detail, ink: design.inkMuted, design: design)

            let cancelBtn = ActionButton(
                String(localized: "Cancel"),
                kind: .outline,
                fill: true,
                identifier: "chat.delete.cancel",
                accessibilityLabel: String(localized: "Cancel"),
                design: design
            ) { [weak self] in
                self?.phone.press(cancelOffer)
            }
            let confirmBtn = ActionButton(
                String(localized: "Delete"),
                kind: .destructive,
                fill: true,
                identifier: "chat.delete.confirm",
                accessibilityLabel: String(localized: "Delete"),
                design: design
            ) { [weak self] in
                self?.phone.press(delete)
            }
            confirmBtn.setEnabled(delete.ready != nil)

            contentStack.addArrangedSubview(title)
            contentStack.addArrangedSubview(body)
            contentStack.addArrangedSubview(ButtonPairView([cancelBtn, confirmBtn]))
        }
    }

    private func buildRenameCard(
        fleetCard: FleetCard,
        name: Given,
        refused: NotDone?,
        rename: AmuxAppCore.Offer,
        cancelOffer: AmuxAppCore.Offer
    ) {
        clearContentStack()
        card.isAccessibilityElement = false
        card.accessibilityIdentifier = nil
        card.accessibilityLabel = nil
        card.amuxReport = nil

        let current = cardName(fleetCard)
        let title = AmuxLabel(
            String(localized: "Rename \(current)"),
            role: .bodyEmphasis,
            ink: design.ink,
            design: design
        )

        let field = UITextField()
        field.translatesAutoresizingMaskIntoConstraints = false
        field.placeholder = String(localized: "Name")
        field.font = design.uiFont(.mono, traits: traitCollection)
        field.textColor = design.ink.uiColor
        field.autocorrectionType = .no
        field.autocapitalizationType = .none
        field.returnKeyType = .done
        field.delegate = self
        field.accessibilityIdentifier = "chat.rename.field"
        field.accessibilityLabel = String(localized: "Name")
        field.addAction(UIAction { [weak self] _ in
            self?.renameTextChanged()
        }, for: .editingChanged)

        let fieldBox = UIView()
        fieldBox.translatesAutoresizingMaskIntoConstraints = false
        fieldBox.backgroundColor = design.sunken.uiColor
        fieldBox.layer.cornerRadius = design.metrics.controlRadius
        fieldBox.layer.cornerCurve = .continuous
        fieldBox.constrainMinSize(height: 44)
        fieldBox.addPinnedSubview(field, inset: 10)

        let problemLabel = AmuxLabel("", role: .detail, ink: design.accent, design: design)
        problemLabel.isHidden = true

        let cancelBtn = ActionButton(
            String(localized: "Cancel"),
            kind: .outline,
            fill: true,
            identifier: "chat.rename.cancel",
            accessibilityLabel: String(localized: "Cancel"),
            design: design
        )
        let confirmBtn = ActionButton(
            String(localized: "Rename"),
            kind: .primary,
            fill: true,
            identifier: "chat.rename.confirm",
            accessibilityLabel: String(localized: "Rename"),
            design: design
        )

        renameTitleLabel = title
        renameField = field
        renameProblemLabel = problemLabel
        renameCancelButton = cancelBtn
        renameConfirmButton = confirmBtn

        contentStack.addArrangedSubview(title)
        contentStack.addArrangedSubview(fieldBox)
        contentStack.addArrangedSubview(problemLabel)
        contentStack.addArrangedSubview(ButtonPairView([cancelBtn, confirmBtn]))

        updateRenameCard(
            fleetCard: fleetCard,
            name: name,
            refused: refused,
            rename: rename,
            cancelOffer: cancelOffer
        )
    }

    private func updateRenameCard(
        fleetCard: FleetCard,
        name: Given,
        refused: NotDone?,
        rename: AmuxAppCore.Offer,
        cancelOffer: AmuxAppCore.Offer
    ) {
        let current = cardName(fleetCard)
        renameTitleLabel?.text = String(localized: "Rename \(current)")

        if name.rev != renameHeld?.rev, renameField?.markedTextRange == nil {
            renameHeld = name
            renameField?.text = name.words.text
        }
        let textNow = renameField?.text ?? ""
        renameField?.accessibilityValue = textNow

        let trimmed = textNow.trimmingCharacters(in: .whitespacesAndNewlines)
        let problem: AgentNameProblem? = if case .disabled(.notAName(let p)) = rename { p } else { nil }

        if let problem, !trimmed.isEmpty {
            renameProblemLabel?.isHidden = false
            renameProblemLabel?.text = ChatWords.nameProblem(problem)
            renameProblemLabel?.isAccessibilityElement = true
            renameProblemLabel?.accessibilityIdentifier = "chat.rename.problem"
            renameProblemLabel?.accessibilityValue = "\(problem)"
        } else if let refused {
            renameProblemLabel?.isHidden = false
            renameProblemLabel?.text = PhoneNoticeWords.notDone(refused)
            renameProblemLabel?.accessibilityIdentifier = nil
            renameProblemLabel?.accessibilityValue = nil
        } else {
            renameProblemLabel?.isHidden = true
            renameProblemLabel?.text = nil
            renameProblemLabel?.accessibilityIdentifier = nil
            renameProblemLabel?.accessibilityValue = nil
        }

        renameCancelButton?.button.onTap = { [weak self] in
            self?.phone.press(cancelOffer)
        }
        renameConfirmButton?.setEnabled(rename.ready != nil)
        renameConfirmButton?.button.onTap = { [weak self] in
            self?.phone.press(rename)
        }
    }

    private func renameTextChanged() {
        guard case .rename(let card, _, _, _, _) = question else { return }
        let now = renameField?.text ?? ""
        renameField?.accessibilityValue = now
        let chat = ChatId(profile: profile, agent: card.agent)
        if let act = renameHeld?.typed(now, in: .agentName(chat)) { phone.act(act) }
    }

    func textFieldShouldReturn(_ textField: UITextField) -> Bool {
        if case .rename(_, _, _, let rename, _) = question, rename.ready != nil {
            phone.press(rename)
        }
        return true
    }

    private func makeConsequenceRow(_ glyph: AmuxIcon, kept: Bool, _ text: String) -> UIView {
        let icon = AmuxIconView(
            glyph,
            size: 15,
            tint: kept ? design.inkMuted.uiColor : design.accent.uiColor
        )
        let label = AmuxLabel(text, role: .detail, ink: design.ink, design: design)
        return HStackView(spacing: 8, alignment: .firstBaseline, arrangedSubviews: [icon, label])
    }

    private func clearContentStack() {
        for view in contentStack.arrangedSubviews {
            contentStack.removeArrangedSubview(view)
            view.removeFromSuperview()
        }
    }

    private func cancelActive() {
        switch question {
        case .settle(_, _, _, let cancel),
             .rename(_, _, _, _, let cancel),
             .delete(_, _, _, let cancel):
            phone.press(cancel)
        }
    }

    private func cardName(_ card: FleetCard) -> String {
        card.name.isEmpty ? String(localized: "New agent") : card.name
    }
}
