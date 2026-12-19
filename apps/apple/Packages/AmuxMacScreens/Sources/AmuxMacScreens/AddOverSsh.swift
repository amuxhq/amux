import AmuxAppCore
import AmuxMirror
import AmuxValues
import AmuxWords
import AppKit

/// A titled group of rows on one surface, split by hairlines inset 14 pt on
/// the leading edge.
final class MacTitledGroupView: MacView {
    private let titleLabel: MacLabel
    private let card = MacSurfaceView(
        fill: Palette.nsCard,
        border: Palette.nsLine,
        borderWidth: 1,
        cornerRadius: Radius.card
    )
    private let rowsStack = MacVStackView(spacing: 0, alignment: .leading)

    init(_ title: String, rows: [NSView] = []) {
        self.titleLabel = MacLabel(title, size: .meta, weight: .medium, color: Palette.nsTextSecondary, lines: 1)
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false

        let titleHolder = NSView()
        titleHolder.translatesAutoresizingMaskIntoConstraints = false
        titleHolder.addSubview(titleLabel)
        NSLayoutConstraint.activate([
            titleLabel.topAnchor.constraint(equalTo: titleHolder.topAnchor),
            titleLabel.leadingAnchor.constraint(equalTo: titleHolder.leadingAnchor, constant: 2),
            titleLabel.trailingAnchor.constraint(lessThanOrEqualTo: titleHolder.trailingAnchor),
            titleLabel.bottomAnchor.constraint(equalTo: titleHolder.bottomAnchor),
        ])

        card.addPinnedSubview(rowsStack)

        let stack = MacVStackView(spacing: 8, alignment: .leading, arrangedSubviews: [titleHolder, card])
        addPinnedSubview(stack)
        titleHolder.pinHorizontal(to: stack)
        card.pinHorizontal(to: stack)

        setRows(rows)
    }

    func setTitle(_ title: String) {
        titleLabel.stringValue = title
    }

    func setRows(_ rows: [NSView]) {
        for existing in rowsStack.arrangedSubviews {
            rowsStack.removeArrangedSubview(existing)
            existing.removeFromSuperview()
        }
        for (index, row) in rows.enumerated() {
            if index > 0 {
                let dividerHolder = NSView()
                dividerHolder.translatesAutoresizingMaskIntoConstraints = false
                let hairline = MacHairlineView(axis: .horizontal)
                dividerHolder.addSubview(hairline)
                NSLayoutConstraint.activate([
                    hairline.topAnchor.constraint(equalTo: dividerHolder.topAnchor),
                    hairline.leadingAnchor.constraint(equalTo: dividerHolder.leadingAnchor, constant: 14),
                    hairline.trailingAnchor.constraint(equalTo: dividerHolder.trailingAnchor),
                    hairline.bottomAnchor.constraint(equalTo: dividerHolder.bottomAnchor),
                ])
                rowsStack.addArrangedSubview(dividerHolder)
                dividerHolder.pinHorizontal(to: rowsStack)
            }
            rowsStack.addArrangedSubview(row)
            row.pinHorizontal(to: rowsStack)
        }
    }
}

/// A command to run on another device, and a copy button beside it.
final class MacCommandView: MacView {
    private let pill = MacSurfaceView(fill: Palette.nsWell, cornerRadius: Radius.well)
    private let label: MacLabel
    private let copyButton: MacButton
    private let copyIcon = MacIconView(.copy, size: 14, tint: Palette.nsTextSecondary, optical: false)
    private var words: String
    private var resetTask: Task<Void, Never>?

    init(_ words: String) {
        self.words = words
        self.label = MacLabel(words, size: .callout, mono: true, color: Palette.nsText, lines: 0, selectable: true)
        let holder = NSView()
        holder.translatesAutoresizingMaskIntoConstraints = false
        holder.addSubview(copyIcon)
        copyIcon.center(in: holder)
        self.copyButton = MacButton(label: "Copy \(words)", help: "Copy command", cornerRadius: Radius.row, content: holder)
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false

        pill.addPinnedSubview(label, insets: NSEdgeInsets(top: 2, left: 6, bottom: 2, right: 6))
        copyButton.constrainSize(width: 24, height: 24)
        copyButton.onClick = { [weak self] in
            self?.copyWords()
        }

        let row = MacHStackView(spacing: 4, alignment: .centerY, arrangedSubviews: [pill, copyButton])
        addPinnedSubview(row)
    }

    isolated deinit {
        resetTask?.cancel()
    }

    func update(_ words: String) {
        self.words = words
        label.stringValue = words
        copyButton.setAccessibilityLabel("Copy \(words)")
    }

    private func copyWords() {
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(words, forType: .string)
        copyIcon.glyph = .icon(.check)
        copyButton.toolTip = "Copied"
        resetTask?.cancel()
        resetTask = Task { [weak self] in
            try? await Task.sleep(for: .seconds(1.5))
            guard !Task.isCancelled, let self else { return }
            self.copyIcon.glyph = .icon(.copy)
            self.copyButton.toolTip = "Copy command"
        }
    }
}

/// The machines SSH reaches from this Mac that amux can be put on, and a
/// field for one that is not listed.
final class SshGroupView: MacView {
    private let desk: DeskDoing
    private var devices: DevicesView
    private var profile: ByteKey

    private let group = MacTitledGroupView("Add over SSH")
    private let manualRow: NSView
    private var manualField: SshFieldView
    private let manualAddButton = MacPillButton("Add…", style: .quiet)
    private var lastOfferKeys: [String] = []
    private var offerRows: [SshOfferRowView] = []

    init(devices: DevicesView, desk: DeskDoing) {
        self.devices = devices
        self.profile = devices.profile
        self.desk = desk
        self.manualField = SshFieldView(
            field: .sshTarget(devices.profile),
            given: devices.sshTyped,
            prompt: "user@host",
            font: Faces.ui(.row),
            desk: desk
        )
        self.manualRow = NSView()
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false

        manualRow.translatesAutoresizingMaskIntoConstraints = false
        manualField.setContentHuggingPriority(.defaultLow, for: .horizontal)
        manualField.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        manualField.onSubmit = { [weak self] in
            guard let self else { return }
            self.desk.press(self.devices.addTyped)
        }
        manualAddButton.onClick = { [weak self] in
            guard let self else { return }
            self.desk.press(self.devices.addTyped)
        }

        let manualStack = MacHStackView(
            spacing: 12,
            alignment: .centerY,
            insets: NSEdgeInsets(top: 10, left: 14, bottom: 10, right: 14),
            arrangedSubviews: [DeviceTileView(icon: .terminal), manualField, manualAddButton]
        )
        manualRow.addPinnedSubview(manualStack)

        let note = MacLabel(
            "Installs amux if it isn’t there, then pairs. From your SSH config and Tailscale; nothing is contacted until you press Add.",
            size: .meta,
            color: Palette.nsTextSecondary,
            lines: 0
        )
        let noteHolder = NSView()
        noteHolder.translatesAutoresizingMaskIntoConstraints = false
        noteHolder.addSubview(note)
        NSLayoutConstraint.activate([
            note.topAnchor.constraint(equalTo: noteHolder.topAnchor),
            note.leadingAnchor.constraint(equalTo: noteHolder.leadingAnchor, constant: 2),
            note.trailingAnchor.constraint(equalTo: noteHolder.trailingAnchor),
            note.bottomAnchor.constraint(equalTo: noteHolder.bottomAnchor),
        ])

        let root = MacVStackView(spacing: 10, alignment: .leading, arrangedSubviews: [group, noteHolder])
        addPinnedSubview(root)
        group.pinHorizontal(to: root)
        noteHolder.pinHorizontal(to: root)

        update(devices: devices)
    }

    func update(devices: DevicesView) {
        self.devices = devices
        let targets = devices.ssh.map(\.target)
        if targets != lastOfferKeys || devices.profile != profile {
            profile = devices.profile
            lastOfferKeys = targets
            offerRows = devices.ssh.map { SshOfferRowView(machine: $0, desk: desk) }
            group.setRows(offerRows + [manualRow])
        } else {
            for (row, machine) in zip(offerRows, devices.ssh) {
                row.update(machine: machine)
            }
        }

        manualField.update(field: .sshTarget(devices.profile), given: devices.sshTyped)
        manualAddButton.isHidden = !devices.addTyped.shown
        manualAddButton.isEnabled = devices.addTyped.ready != nil
        manualAddButton.toolTip = devices.addTyped.why.map(ChatWords.why)
    }

    /// "Linux · Tailscale", "SSH config".
    fileprivate static func words(_ machine: SshOffer) -> String {
        [machine.platform.name, machine.onTailnet ? "Tailscale" : "SSH config"].compactMap { $0 }
            .joined(separator: " · ")
    }
}

private final class SshOfferRowView: MacView {
    private let desk: DeskDoing
    private var machine: SshOffer

    private let nameLabel = MacLabel("", size: .row, weight: .medium, color: Palette.nsText, lines: 1)
    private let metaLabel = MacLabel("", size: .meta, color: Palette.nsTextSecondary, lines: 1)
    private let addButton = MacPillButton("Add…", style: .quiet)

    init(machine: SshOffer, desk: DeskDoing) {
        self.machine = machine
        self.desk = desk
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false

        let textStack = MacVStackView(spacing: 2, alignment: .leading, arrangedSubviews: [nameLabel, metaLabel])
        textStack.setContentHuggingPriority(.defaultLow, for: .horizontal)
        textStack.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)

        let spacer = NSView()
        spacer.translatesAutoresizingMaskIntoConstraints = false
        spacer.setContentHuggingPriority(.defaultLow, for: .horizontal)

        addButton.onClick = { [weak self] in
            guard let self else { return }
            self.desk.press(self.machine.add)
        }

        let row = MacHStackView(
            spacing: 12,
            alignment: .centerY,
            insets: NSEdgeInsets(top: 10, left: 14, bottom: 10, right: 14),
            arrangedSubviews: [DeviceTileView(icon: .server), textStack, spacer, addButton]
        )
        addPinnedSubview(row)
        update(machine: machine)
    }

    func update(machine: SshOffer) {
        self.machine = machine
        nameLabel.stringValue = machine.name
        metaLabel.stringValue = SshGroupView.words(machine)
        addButton.isHidden = !machine.add.shown
        addButton.isEnabled = machine.add.ready != nil
        addButton.toolTip = machine.add.why.map(ChatWords.why)
        addButton.setAccessibilityLabel("Add \(machine.name)")
    }
}

/// How a machine is to be added, asked before anything is contacted: what
/// ssh is given, what it is called, and what is done once it is paired.
final class AddMachineSheetView: MacView {
    private let desk: DeskDoing
    private var choices: AddChoices
    private var profile: ByteKey

    private let iconBadge = MacSurfaceView(
        fill: Palette.nsText.withAlphaComponent(0.065),
        cornerRadius: Radius.well
    )
    private let iconView: MacIconView
    private let titleLabel = MacLabel("", size: .title, weight: .semibold, color: Palette.nsText, lines: 2)
    private let connectsAsField: SshFieldView
    private let nameField: SshFieldView
    private let signInCheckbox = MacCheckboxView(title: "Sign it in to your account", detail: "")
    private let introduceTick = OthersTickView(what: .pair)
    private let startAtBootCheckbox = MacCheckboxView(title: "Start amux when it restarts")
    private let cancelButton = MacPillButton("Cancel", style: .quiet)
    private let addButton = MacPillButton("Add", style: .prominent)

    init(choices: AddChoices, profile: ByteKey, desk: DeskDoing) {
        self.choices = choices
        self.profile = profile
        self.desk = desk
        self.iconView = MacIconView(
            HostWords.symbol(choices.platform),
            size: 18,
            tint: Palette.nsTextSecondary,
            optical: false
        )
        self.connectsAsField = SshFieldView(
            field: .sshConnectsAs(profile),
            given: choices.connectsAs,
            prompt: "",
            desk: desk
        )
        self.nameField = SshFieldView(
            field: .sshName(profile),
            given: choices.name,
            prompt: "Its own",
            desk: desk
        )
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        widthAnchor.constraint(equalToConstant: 440).isActive = true

        iconBadge.constrainSize(width: 36, height: 36)
        iconBadge.addSubview(iconView)
        iconView.center(in: iconBadge)

        let subtitle = MacLabel(
            "Connects over SSH, installs amux if it isn’t there, and pairs with this Mac.",
            size: .body,
            color: Palette.nsTextSecondary,
            lines: 0
        )
        let headerText = MacVStackView(spacing: 6, alignment: .leading, arrangedSubviews: [titleLabel, subtitle])
        headerText.setContentHuggingPriority(.defaultLow, for: .horizontal)
        headerText.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        titleLabel.pinHorizontal(to: headerText)
        subtitle.pinHorizontal(to: headerText)
        let headerRow = MacHStackView(spacing: 14, alignment: .top, arrangedSubviews: [iconBadge, headerText])

        let fieldsCard = MacSurfaceView(
            fill: Palette.nsCard,
            border: Palette.nsLine,
            borderWidth: 1,
            cornerRadius: Radius.card
        )
        let connectsRow = Self.fieldRow(label: "Connects as", field: connectsAsField)
        let nameRow = Self.fieldRow(label: "Name", field: nameField)
        let hairlineHolder = NSView()
        hairlineHolder.translatesAutoresizingMaskIntoConstraints = false
        let hairline = MacHairlineView(axis: .horizontal)
        hairlineHolder.addSubview(hairline)
        NSLayoutConstraint.activate([
            hairline.topAnchor.constraint(equalTo: hairlineHolder.topAnchor),
            hairline.leadingAnchor.constraint(equalTo: hairlineHolder.leadingAnchor, constant: 14),
            hairline.trailingAnchor.constraint(equalTo: hairlineHolder.trailingAnchor),
            hairline.bottomAnchor.constraint(equalTo: hairlineHolder.bottomAnchor),
        ])
        let fieldsStack = MacVStackView(spacing: 0, alignment: .leading, arrangedSubviews: [connectsRow, hairlineHolder, nameRow])
        fieldsCard.addPinnedSubview(fieldsStack)
        connectsRow.pinHorizontal(to: fieldsStack)
        hairlineHolder.pinHorizontal(to: fieldsStack)
        nameRow.pinHorizontal(to: fieldsStack)

        connectsAsField.onSubmit = { [weak self] in self?.submitAdd() }
        nameField.onSubmit = { [weak self] in self?.submitAdd() }

        let fieldsNote = MacLabel(
            "What your devices call it. If amux is already there, it keeps the name it has.",
            size: .meta,
            color: Palette.nsTextSecondary,
            lines: 0
        )
        let fieldsNoteHolder = NSView()
        fieldsNoteHolder.translatesAutoresizingMaskIntoConstraints = false
        fieldsNoteHolder.addSubview(fieldsNote)
        NSLayoutConstraint.activate([
            fieldsNote.topAnchor.constraint(equalTo: fieldsNoteHolder.topAnchor),
            fieldsNote.leadingAnchor.constraint(equalTo: fieldsNoteHolder.leadingAnchor, constant: 2),
            fieldsNote.trailingAnchor.constraint(equalTo: fieldsNoteHolder.trailingAnchor),
            fieldsNote.bottomAnchor.constraint(equalTo: fieldsNoteHolder.bottomAnchor),
        ])
        let fieldsSection = MacVStackView(spacing: 8, alignment: .leading, arrangedSubviews: [fieldsCard, fieldsNoteHolder])
        fieldsCard.pinHorizontal(to: fieldsSection)
        fieldsNoteHolder.pinHorizontal(to: fieldsSection)

        signInCheckbox.onToggle = { [weak self] _ in
            guard let self, let signIn = self.choices.signIn else { return }
            self.desk.press(signIn.turn)
        }
        introduceTick.onToggle = { [weak self] _ in
            guard let self, let introduce = self.choices.introduce else { return }
            self.desk.press(introduce.turn)
        }
        startAtBootCheckbox.onToggle = { [weak self] _ in
            guard let self else { return }
            self.desk.press(self.choices.startAtBoot.turn)
        }

        let togglesStack = MacVStackView(
            spacing: 12,
            alignment: .leading,
            arrangedSubviews: [signInCheckbox, introduceTick, startAtBootCheckbox]
        )
        signInCheckbox.pinHorizontal(to: togglesStack)
        introduceTick.pinHorizontal(to: togglesStack)
        startAtBootCheckbox.pinHorizontal(to: togglesStack)

        let spacer = NSView()
        spacer.translatesAutoresizingMaskIntoConstraints = false
        spacer.setContentHuggingPriority(.defaultLow, for: .horizontal)

        cancelButton.onClick = { [weak self] in
            guard let self else { return }
            self.desk.press(self.choices.cancel)
        }
        addButton.onClick = { [weak self] in
            self?.submitAdd()
        }

        let buttonsRow = MacHStackView(spacing: 8, alignment: .centerY, arrangedSubviews: [spacer, cancelButton, addButton])

        let root = MacVStackView(
            spacing: 18,
            alignment: .leading,
            insets: NSEdgeInsets(top: 20, left: 20, bottom: 20, right: 20),
            arrangedSubviews: [headerRow, fieldsSection, togglesStack, buttonsRow]
        )
        addPinnedSubview(root)
        headerRow.pinHorizontal(to: root, leading: 20, trailing: 20)
        fieldsSection.pinHorizontal(to: root, leading: 20, trailing: 20)
        togglesStack.pinHorizontal(to: root, leading: 20, trailing: 20)
        buttonsRow.pinHorizontal(to: root, leading: 20, trailing: 20)

        update(choices: choices, profile: profile)
        applyAppearance()
    }

    private static func fieldRow(label: String, field: NSView) -> NSView {
        let lbl = MacLabel(label, size: .body, color: Palette.nsTextSecondary, lines: 1)
        lbl.constrainSize(width: 90)
        field.setContentHuggingPriority(.defaultLow, for: .horizontal)
        field.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        let row = MacHStackView(
            spacing: 12,
            alignment: .centerY,
            insets: NSEdgeInsets(top: 0, left: 14, bottom: 0, right: 14),
            arrangedSubviews: [lbl, field]
        )
        row.constrainMinSize(height: 36)
        return row
    }

    func update(choices: AddChoices, profile: ByteKey) {
        self.choices = choices
        self.profile = profile

        iconView.glyph = .icon(HostWords.symbol(choices.platform))
        titleLabel.stringValue = "Add \(choices.target)"
        connectsAsField.update(field: .sshConnectsAs(profile), given: choices.connectsAs)
        nameField.update(field: .sshName(profile), given: choices.name)

        if let signIn = choices.signIn {
            signInCheckbox.isHidden = false
            signInCheckbox.update(
                title: "Sign it in to your account",
                detail: choices.account ?? "",
                isOn: signIn.on,
                enabled: signIn.turn.ready != nil
            )
            signInCheckbox.toolTip = signIn.turn.why.map(ChatWords.why)
        } else {
            signInCheckbox.isHidden = true
        }

        if let introduce = choices.introduce {
            introduceTick.update(
                what: .pair,
                names: choices.others,
                on: introduce.on,
                enabled: introduce.turn.ready != nil,
                help: introduce.turn.why.map(ChatWords.why)
            )
        } else {
            introduceTick.isHidden = true
        }

        startAtBootCheckbox.update(
            title: "Start amux when it restarts",
            isOn: choices.startAtBoot.on,
            enabled: choices.startAtBoot.turn.ready != nil
        )
        startAtBootCheckbox.toolTip = choices.startAtBoot.turn.why.map(ChatWords.why)

        cancelButton.isHidden = !choices.cancel.shown
        cancelButton.isEnabled = choices.cancel.ready != nil
        cancelButton.toolTip = choices.cancel.why.map(ChatWords.why)

        addButton.isHidden = !choices.add.shown
        addButton.isEnabled = choices.add.ready != nil
        addButton.toolTip = choices.add.why.map(ChatWords.why)
    }

    private func submitAdd() {
        guard choices.add.ready != nil else { return }
        desk.press(choices.add)
    }

    override func applyAppearance() {
        super.applyAppearance()
        layer?.backgroundColor = resolvedCGColor(Palette.nsRaised)
    }

    override func performKeyEquivalent(with event: NSEvent) -> Bool {
        let mods = event.modifierFlags.intersection(.deviceIndependentFlagsMask)
        if (event.keyCode == 53 && mods.isEmpty) || (mods == .command && event.charactersIgnoringModifiers == ".") {
            if choices.cancel.ready != nil {
                desk.press(choices.cancel)
                return true
            }
        }
        if (event.keyCode == 36 || event.keyCode == 76) && mods.isEmpty {
            if choices.add.ready != nil {
                desk.press(choices.add)
                return true
            }
        }
        return super.performKeyEquivalent(with: event)
    }

    override func cancelOperation(_ sender: Any?) {
        if choices.cancel.ready != nil {
            desk.press(choices.cancel)
        }
    }
}

/// A machine being added: each step as it is done, what ssh asks on the way
/// and how it ended.
final class AddingPageView: MacView {
    private let desk: DeskDoing
    private var adding: AddingView
    private var profile: ByteKey

    private let scrollView = NSScrollView()
    private let documentView = MacView()
    private let titleLabel = MacLabel("", size: .heading, weight: .semibold, color: Palette.nsText, lines: 0)
    private let stepsCard = MacSurfaceView(
        fill: Palette.nsCard,
        border: Palette.nsLine,
        borderWidth: 1,
        cornerRadius: Radius.card
    )
    private let stepsStack = MacVStackView(spacing: 0, alignment: .leading)
    private var stepRows: [StepRowView] = []
    private let questionDivider = MacHairlineView(axis: .horizontal)
    private let questionDividerHolder = NSView()
    private var questionView: SshQuestionFieldView?
    private var shownQuestionText: String?
    private var shownQuestionSecret: Bool?
    private let endStack = MacVStackView(spacing: 12, alignment: .leading)

    init(adding: AddingView, profile: ByteKey, desk: DeskDoing) {
        self.adding = adding
        self.profile = profile
        self.desk = desk
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false

        scrollView.translatesAutoresizingMaskIntoConstraints = false
        scrollView.drawsBackground = false
        scrollView.borderType = .noBorder
        scrollView.hasVerticalScroller = true
        scrollView.autohidesScrollers = true
        scrollView.scrollerStyle = .overlay
        addPinnedSubview(scrollView)

        documentView.translatesAutoresizingMaskIntoConstraints = false
        scrollView.documentView = documentView

        questionDividerHolder.translatesAutoresizingMaskIntoConstraints = false
        questionDividerHolder.addSubview(questionDivider)
        NSLayoutConstraint.activate([
            questionDivider.topAnchor.constraint(equalTo: questionDividerHolder.topAnchor, constant: 8),
            questionDivider.leadingAnchor.constraint(equalTo: questionDividerHolder.leadingAnchor),
            questionDivider.trailingAnchor.constraint(equalTo: questionDividerHolder.trailingAnchor),
            questionDivider.bottomAnchor.constraint(equalTo: questionDividerHolder.bottomAnchor, constant: -8),
        ])

        stepsCard.addPinnedSubview(stepsStack, insets: NSEdgeInsets(top: 8, left: 0, bottom: 8, right: 0))

        let column = MacVStackView(
            spacing: 20,
            alignment: .leading,
            insets: NSEdgeInsets(top: 24, left: Metrics.gutter, bottom: 24, right: Metrics.gutter),
            arrangedSubviews: [titleLabel, stepsCard, endStack]
        )
        documentView.addSubview(column)

        let maxWidth = column.widthAnchor.constraint(lessThanOrEqualToConstant: 620 + 2 * Metrics.gutter)
        let preferredWidth = column.widthAnchor.constraint(equalTo: documentView.widthAnchor)
        preferredWidth.priority = .defaultHigh

        NSLayoutConstraint.activate([
            documentView.widthAnchor.constraint(equalTo: scrollView.contentView.widthAnchor),
            column.topAnchor.constraint(equalTo: documentView.topAnchor),
            column.bottomAnchor.constraint(equalTo: documentView.bottomAnchor),
            column.centerXAnchor.constraint(equalTo: documentView.centerXAnchor),
            column.leadingAnchor.constraint(greaterThanOrEqualTo: documentView.leadingAnchor),
            column.trailingAnchor.constraint(lessThanOrEqualTo: documentView.trailingAnchor),
            maxWidth,
            preferredWidth,
        ])

        titleLabel.pinHorizontal(to: column, leading: Metrics.gutter, trailing: Metrics.gutter)
        stepsCard.pinHorizontal(to: column, leading: Metrics.gutter, trailing: Metrics.gutter)
        endStack.pinHorizontal(to: column, leading: Metrics.gutter, trailing: Metrics.gutter)

        update(adding: adding, profile: profile)
    }

    func update(adding: AddingView, profile: ByteKey) {
        self.adding = adding
        self.profile = profile
        titleLabel.stringValue = "Adding \(adding.name)"

        if stepRows.count != adding.steps.count {
            for row in stepRows {
                stepsStack.removeArrangedSubview(row)
                row.removeFromSuperview()
            }
            stepRows.removeAll()
            for (index, step) in adding.steps.enumerated() {
                let row = StepRowView(words: AddWords.step(step, of: adding), state: step.state)
                stepsStack.insertArrangedSubview(row, at: min(index, stepsStack.arrangedSubviews.count))
                row.pinHorizontal(to: stepsStack)
                stepRows.append(row)
            }
        } else {
            for (row, step) in zip(stepRows, adding.steps) {
                row.update(words: AddWords.step(step, of: adding), state: step.state)
            }
        }

        if let question = adding.question {
            if questionDividerHolder.superview == nil {
                stepsStack.addArrangedSubview(questionDividerHolder)
                questionDividerHolder.pinHorizontal(to: stepsStack)
            }
            questionDividerHolder.isHidden = false

            if let existing = questionView,
               shownQuestionText == question.text,
               shownQuestionSecret == question.secret
            {
                existing.isHidden = false
                existing.update(question: question, profile: profile)
            } else {
                if let existing = questionView {
                    stepsStack.removeArrangedSubview(existing)
                    existing.removeFromSuperview()
                }
                let created = SshQuestionFieldView(question: question, profile: profile, desk: desk)
                questionView = created
                shownQuestionText = question.text
                shownQuestionSecret = question.secret
                stepsStack.addArrangedSubview(created)
                created.pinHorizontal(to: stepsStack, leading: 14, trailing: 14)
            }
        } else {
            questionDividerHolder.isHidden = true
            if let existing = questionView {
                stepsStack.removeArrangedSubview(existing)
                existing.removeFromSuperview()
                questionView = nil
                shownQuestionText = nil
                shownQuestionSecret = nil
            }
        }

        rebuildEnd(adding)
    }

    private func rebuildEnd(_ adding: AddingView) {
        for subview in endStack.arrangedSubviews {
            endStack.removeArrangedSubview(subview)
            subview.removeFromSuperview()
        }
        switch adding.end {
        case .added(let runThere, let others)?:
            let pairedLabel = MacLabel(
                PairingWords.paired(PlaceNames.host(adding.name), will: others),
                size: .body,
                color: Palette.nsText,
                lines: 0
            )
            endStack.addArrangedSubview(pairedLabel)
            pairedLabel.pinHorizontal(to: endStack)

            if !runThere.isEmpty {
                let note = MacLabel(
                    "amux is running, but won’t start by itself until you run this there:",
                    size: .body,
                    color: Palette.nsTextSecondary,
                    lines: 0
                )
                endStack.addArrangedSubview(note)
                note.pinHorizontal(to: endStack)
                let cmd = MacCommandView(runThere)
                endStack.addArrangedSubview(cmd)
            }
            if adding.putAway.shown {
                let done = MacPillButton("Done", style: .prominent) { [weak self] in
                    guard let self else { return }
                    self.desk.press(self.adding.putAway)
                }
                done.isEnabled = adding.putAway.ready != nil
                done.toolTip = adding.putAway.why.map(ChatWords.why)
                endStack.addArrangedSubview(done)
            }

        case .failed(let step, let why)?:
            let failedLabel = MacLabel(
                AddWords.failed(why, at: step, name: adding.name),
                size: .body,
                color: Palette.nsFailure,
                lines: 0,
                selectable: true
            )
            endStack.addArrangedSubview(failedLabel)
            failedLabel.pinHorizontal(to: endStack)

            let buttons = MacHStackView(spacing: 8, alignment: .centerY)
            if adding.again.shown {
                let again = MacPillButton("Try Again", style: .prominent) { [weak self] in
                    guard let self else { return }
                    self.desk.press(self.adding.again)
                }
                again.isEnabled = adding.again.ready != nil
                again.toolTip = adding.again.why.map(ChatWords.why)
                buttons.addArrangedSubview(again)
            }
            if adding.putAway.shown {
                let back = MacPillButton("Back", style: .quiet) { [weak self] in
                    guard let self else { return }
                    self.desk.press(self.adding.putAway)
                }
                back.isEnabled = adding.putAway.ready != nil
                back.toolTip = adding.putAway.why.map(ChatWords.why)
                buttons.addArrangedSubview(back)
            }
            endStack.addArrangedSubview(buttons)

        case nil:
            if adding.stop.shown {
                let stop = MacPillButton("Stop", style: .quiet) { [weak self] in
                    guard let self else { return }
                    self.desk.press(self.adding.stop)
                }
                stop.isEnabled = adding.stop.ready != nil
                stop.toolTip = adding.stop.why.map(ChatWords.why)
                endStack.addArrangedSubview(stop)
            }
        }
    }

    override func performKeyEquivalent(with event: NSEvent) -> Bool {
        let mods = event.modifierFlags.intersection(.deviceIndependentFlagsMask)
        if (event.keyCode == 53 && mods.isEmpty) || (mods == .command && event.charactersIgnoringModifiers == ".") {
            if case .failed? = adding.end, adding.putAway.ready != nil {
                desk.press(adding.putAway)
                return true
            }
        }
        return super.performKeyEquivalent(with: event)
    }
}

/// How adding a machine says each step, and why it stopped.
enum AddWords {
    static func step(_ step: AddStepView, of adding: AddingView) -> String {
        let done = step.state == .done
        return switch step.step {
        case .connect:
            !done ? "Connecting over SSH"
                : adding.user.isEmpty ? "Connected over SSH" : "Connected over SSH as \(adding.user)"
        case .install:
            !done ? "Installing amux"
                : adding.found.map { $0.installed ? "Installed amux \($0.version)" : "amux \($0.version) was there already" }
                    ?? "Installed amux"
        case .start: done ? "amux is running" : "Starting amux"
        case .pair: done ? "Paired" : "Pairing"
        case .signIn:
            if let own = adding.ownAccount {
                done ? "Already signed in as \(own)" : "Signing in"
            } else if let account = adding.account {
                done ? "Signed in as \(account)" : "Signing in as \(account)"
            } else {
                done ? "Signed in" : "Signing in"
            }
        }
    }

    static func failed(_ why: AmuxAppCore.AddFailed, at step: AmuxAppCore.AddStep, name: String) -> String {
        switch why {
        case .tooOld: "The amux on \(name) is too old to be added. Run `amux update` there, then try again."
        case .thisDevice: "\(name) is this device."
        case .said(let words): "\(doing(step)) didn’t work: \(words)."
        }
    }

    private static func doing(_ step: AmuxAppCore.AddStep) -> String {
        switch step {
        case .connect: "Connecting over SSH"
        case .install: "Installing amux"
        case .start: "Starting amux"
        case .pair: "Pairing"
        case .signIn: "Signing in"
        }
    }
}

private final class StepRowView: MacView {
    private let markBox = NSView()
    private let doneIcon = MacIconView(.check, size: 14, tint: Palette.nsTextSecondary, optical: false)
    private let failedIcon = MacIconView(.triangleAlert, size: 14, tint: Palette.nsFailure, optical: false)
    private let spinner = NSProgressIndicator()
    private let nextRing = MacSurfaceView(border: Palette.nsTextQuaternary, borderWidth: 1, cornerRadius: 6)
    private let label = MacLabel("", size: .body, color: Palette.nsText, lines: 0, selectable: true)

    init(words: String, state: AddStepState) {
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        constrainMinSize(height: 32)

        markBox.translatesAutoresizingMaskIntoConstraints = false
        markBox.constrainSize(width: 18, height: 18)

        spinner.translatesAutoresizingMaskIntoConstraints = false
        spinner.style = .spinning
        spinner.controlSize = .small

        nextRing.constrainSize(width: 12, height: 12)

        for view in [doneIcon, failedIcon, spinner, nextRing] as [NSView] {
            markBox.addSubview(view)
            view.center(in: markBox)
        }

        let row = MacHStackView(
            spacing: 10,
            alignment: .centerY,
            insets: NSEdgeInsets(top: 4, left: 14, bottom: 4, right: 14),
            arrangedSubviews: [markBox, label]
        )
        addPinnedSubview(row)

        setAccessibilityElement(true)
        update(words: words, state: state)
    }

    func update(words: String, state: AddStepState) {
        label.stringValue = words
        label.textColor = state == .next ? Palette.nsTextTertiary : Palette.nsText

        doneIcon.isHidden = state != .done
        failedIcon.isHidden = state != .failed
        nextRing.isHidden = state != .next
        spinner.isHidden = state != .now
        if state == .now {
            spinner.startAnimation(nil)
        } else {
            spinner.stopAnimation(nil)
        }

        setAccessibilityLabel(words)
        let said: String = switch state {
        case .done: "Done"
        case .now: "Under way"
        case .next: "Not started"
        case .failed: "Didn’t work"
        }
        setAccessibilityValue(said)
    }
}

/// What ssh asks, in its own words, and where to answer it. The core keeps
/// the answer until it goes to ssh, and keeps it nowhere after.
private final class SshQuestionFieldView: MacView, NSTextFieldDelegate {
    private let desk: DeskDoing
    private var profile: ByteKey
    private var question: SshQuestionView
    private var rev: UInt64?
    private var lastGivenText = ""
    private weak var registeredKeys: FocusFollower<KeysTarget>?

    private let promptLabel = MacLabel("", size: .callout, mono: true, color: Palette.nsText, lines: 0, selectable: true)
    private let textField: NSTextField
    private let answerButton = MacPillButton("Answer", style: .quiet)

    init(question: SshQuestionView, profile: ByteKey, desk: DeskDoing) {
        self.question = question
        self.profile = profile
        self.desk = desk
        self.textField = question.secret ? NSSecureTextField() : NSTextField()
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false

        textField.translatesAutoresizingMaskIntoConstraints = false
        textField.placeholderString = "Answer"
        textField.font = Faces.ui(.body)
        textField.textColor = Palette.nsText
        textField.isBezeled = true
        textField.bezelStyle = .roundedBezel
        textField.delegate = self
        textField.widthAnchor.constraint(lessThanOrEqualToConstant: 260).isActive = true
        textField.widthAnchor.constraint(greaterThanOrEqualToConstant: 180).isActive = true

        answerButton.onClick = { [weak self] in
            guard let self else { return }
            self.desk.press(self.question.send)
        }

        let inputRow = MacHStackView(spacing: 8, alignment: .centerY, arrangedSubviews: [textField, answerButton])
        let stack = MacVStackView(
            spacing: 10,
            alignment: .leading,
            insets: NSEdgeInsets(top: 0, left: 0, bottom: 8, right: 0),
            arrangedSubviews: [promptLabel, inputRow]
        )
        addPinnedSubview(stack)
        promptLabel.pinHorizontal(to: stack)

        update(question: question, profile: profile)
    }

    func update(question: SshQuestionView, profile: ByteKey) {
        self.question = question
        self.profile = profile
        promptLabel.stringValue = question.text

        lastGivenText = question.reply.words.text
        if question.reply.rev != rev {
            rev = question.reply.rev
            if textField.stringValue != question.reply.words.text {
                textField.stringValue = question.reply.words.text
            }
        }

        answerButton.isHidden = !question.send.shown
        answerButton.isEnabled = question.send.ready != nil
        answerButton.toolTip = question.send.why.map(ChatWords.why)
    }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        let target: KeysTarget = .field(.sshReply(profile))
        if window != nil {
            let keys = MacEnvironment.current.keys
            registeredKeys = keys
            keys?.mount(target) { [weak self] in
                guard let self, let window = self.window else { return false }
                return window.makeFirstResponder(self.textField)
            }
        } else {
            registeredKeys?.unmount(target)
            registeredKeys = nil
        }
    }

    func controlTextDidBeginEditing(_ obj: Notification) {
        (registeredKeys ?? MacEnvironment.current.keys)?.took(.field(.sshReply(profile)))
    }

    func controlTextDidEndEditing(_ obj: Notification) {
        (registeredKeys ?? MacEnvironment.current.keys)?.lost(.field(.sshReply(profile)))
    }

    func controlTextDidChange(_ obj: Notification) {
        guard let rev else { return }
        let now = textField.stringValue
        guard now != lastGivenText else { return }
        lastGivenText = now
        desk.act(fieldTyped(field: .sshReply(profile), words: AmuxAppCore.Words(text: now, files: []), rev: rev))
    }

    func control(_ control: NSControl, textView: NSTextView, doCommandBy commandSelector: Selector) -> Bool {
        if commandSelector == #selector(NSResponder.insertNewline(_:)) {
            desk.press(question.send)
            return true
        }
        return false
    }
}

/// A plain borderless SSH field whose words the core keeps, wired to
/// `MacEnvironment.current.keys`.
private final class SshFieldView: NSTextField, NSTextFieldDelegate {
    private var fieldId: FieldId
    private let desk: DeskDoing
    private var rev: UInt64?
    private var lastGivenText = ""
    private weak var registeredKeys: FocusFollower<KeysTarget>?
    var onSubmit: (@MainActor () -> Void)?

    init(
        field: FieldId,
        given: Given,
        prompt: String,
        font: NSFont = Faces.ui(.body),
        desk: DeskDoing
    ) {
        self.fieldId = field
        self.desk = desk
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        placeholderString = prompt
        self.font = font
        textColor = Palette.nsText
        isBordered = false
        drawsBackground = false
        focusRingType = .none
        cell?.usesSingleLineMode = true
        cell?.isScrollable = true
        delegate = self
        update(field: field, given: given)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("init(coder:) is not supported")
    }

    func update(field: FieldId, given: Given) {
        if field != fieldId {
            let oldTarget: KeysTarget = .field(fieldId)
            registeredKeys?.unmount(oldTarget)
            fieldId = field
            if window != nil {
                mountKeys()
            }
        }
        lastGivenText = given.words.text
        guard given.rev != rev else { return }
        rev = given.rev
        if stringValue != given.words.text {
            stringValue = given.words.text
        }
    }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if window != nil {
            mountKeys()
        } else {
            registeredKeys?.unmount(.field(fieldId))
            registeredKeys = nil
        }
    }

    private func mountKeys() {
        let keys = MacEnvironment.current.keys
        registeredKeys = keys
        let target: KeysTarget = .field(fieldId)
        keys?.mount(target) { [weak self] in
            guard let self, let window = self.window else { return false }
            return window.makeFirstResponder(self)
        }
    }

    func controlTextDidBeginEditing(_ obj: Notification) {
        (registeredKeys ?? MacEnvironment.current.keys)?.took(.field(fieldId))
    }

    func controlTextDidEndEditing(_ obj: Notification) {
        (registeredKeys ?? MacEnvironment.current.keys)?.lost(.field(fieldId))
    }

    func controlTextDidChange(_ obj: Notification) {
        guard let rev else { return }
        let now = stringValue
        guard now != lastGivenText else { return }
        lastGivenText = now
        desk.act(fieldTyped(field: fieldId, words: AmuxAppCore.Words(text: now, files: []), rev: rev))
    }

    func control(_ control: NSControl, textView: NSTextView, doCommandBy commandSelector: Selector) -> Bool {
        if commandSelector == #selector(NSResponder.insertNewline(_:)), let onSubmit {
            onSubmit()
            return true
        }
        return false
    }
}
