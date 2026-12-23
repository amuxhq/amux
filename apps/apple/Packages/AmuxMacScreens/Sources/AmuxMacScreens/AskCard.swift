import AmuxAppCore
import AmuxMirror
import AmuxValues
import AmuxWords
import AppKit
import QuartzCore

/// What the agent waits on, over the composer: what it wants, in full,
/// and every answer the core offers to it. The card holds the keys when the
/// core puts them there, and Return and Escape then answer as the core says
/// they do.
@MainActor
public final class AskCardView: MacView {
    private var chat: ChatId
    private var asks: AsksView
    private var stop: Offer
    private let desk: DeskDoing
    private let highlighting: CodeHighlighting

    private let surfaceView: MacSurfaceView
    private let rootStack = MacVStackView(
        spacing: 16,
        alignment: .width,
        insets: NSEdgeInsets(top: 20, left: 20, bottom: 20, right: 20)
    )

    private let headerIcon = MacIconView(.shield, size: 14, tint: Palette.nsYou)
    private let headerTitle = MacLabel("", size: .meta, weight: .medium, color: Palette.nsTextSecondary, lines: 1)
    private let headerPosition = MacLabel("", size: .meta, weight: .medium, color: Palette.nsTextTertiary, lines: 1)

    /// In the head, where there is always room: an answer is there in a moment,
    /// and a line of its own would make the card jump for that long.
    private let headerSending = MacHStackView(spacing: 6, alignment: .centerY)

    private let contentStack = MacVStackView(spacing: 16, alignment: .width)
    private let switchCheckbox = NSButton(checkboxWithTitle: "", target: nil, action: nil)
    private let stateContainer = MacVStackView(spacing: 6, alignment: .width)
    private let buttonsContainer = MacVStackView(spacing: 8, alignment: .width)

    /// Preserved editable fields by `FieldId` so typing never loses focus across updates.
    private var keptFields: [FieldId: NSView] = [:]

    private var mountedTarget: KeysTarget?
    private weak var mountedKeys: FocusFollower<KeysTarget>?
    private var keyPressMonitor: Any?

    private var lastRenderedAsks: AsksView?
    private var lastRenderedStop: Offer?
    private var lastRenderedChat: ChatId?

    public var onHeightChanged: (@MainActor () -> Void)?

    public init(
        chat: ChatId,
        asks: AsksView,
        stop: Offer,
        desk: DeskDoing = DeskDoing(),
        highlighting: CodeHighlighting = .shared
    ) {
        self.chat = chat
        self.asks = asks
        self.stop = stop
        self.desk = desk
        self.highlighting = highlighting
        self.surfaceView = MacSurfaceView(
            fill: Palette.nsCard,
            border: Palette.nsEdge,
            borderWidth: 1,
            cornerRadius: Radius.panel,
            clipsToBounds: false
        )
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        layer?.masksToBounds = false
        surfaceView.elevation = .floating

        addPinnedSubview(surfaceView)
        surfaceView.addPinnedSubview(rootStack)

        let headerSpacer = NSView()
        headerSpacer.translatesAutoresizingMaskIntoConstraints = false
        headerSpacer.setContentHuggingPriority(.defaultLow, for: .horizontal)
        headerTitle.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        headerPosition.setContentHuggingPriority(.required, for: .horizontal)
        headerPosition.setContentCompressionResistancePriority(.required, for: .horizontal)

        let headerRow = MacHStackView(
            spacing: 8,
            alignment: .centerY,
            arrangedSubviews: [headerIcon, headerTitle, headerSpacer, headerSending, headerPosition]
        )

        switchCheckbox.translatesAutoresizingMaskIntoConstraints = false
        switchCheckbox.font = Faces.ui(.body)
        switchCheckbox.target = self
        switchCheckbox.action = #selector(switchToggled)

        rootStack.addArrangedSubview(headerRow)
        rootStack.addArrangedSubview(contentStack)
        rootStack.addArrangedSubview(switchCheckbox)
        rootStack.addArrangedSubview(stateContainer)
        rootStack.addArrangedSubview(buttonsContainer)

        render()
    }

    isolated deinit {
        removeKeyPressMonitor()
        unmountKeys()
    }

    public func update(chat nextChat: ChatId, asks nextAsks: AsksView, stop nextStop: Offer) {
        let sameCard = nextChat == lastRenderedChat
            && nextAsks == lastRenderedAsks
            && nextStop == lastRenderedStop
        let switchedAsk = nextChat != chat || nextAsks.card.key != asks.card.key
        self.chat = nextChat
        self.asks = nextAsks
        self.stop = nextStop
        if switchedAsk {
            keptFields.removeAll()
        }
        syncKeysMount()
        syncKeyPressMonitor()
        if !sameCard {
            render()
        }
    }

    // MARK: - Focus & Keyboard

    public override var acceptsFirstResponder: Bool { true }

    public override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if window != nil {
            syncKeysMount()
            syncKeyPressMonitor()
        } else {
            removeKeyPressMonitor()
            unmountKeys()
        }
    }

    public override func becomeFirstResponder() -> Bool {
        let took = super.becomeFirstResponder()
        if took {
            let target = KeysTarget.ask(chat)
            DispatchQueue.main.async {
                MainActor.assumeIsolated {
                    MacEnvironment.current.keys?.took(target)
                }
            }
        }
        return took
    }

    public override func resignFirstResponder() -> Bool {
        let gave = super.resignFirstResponder()
        if gave {
            let target = KeysTarget.ask(chat)
            DispatchQueue.main.async {
                MainActor.assumeIsolated {
                    MacEnvironment.current.keys?.lost(target)
                }
            }
        }
        return gave
    }

    public override func keyDown(with event: NSEvent) {
        let mods = event.modifierFlags.intersection([.command, .control, .option, .shift])
        if (event.keyCode == 36 || event.keyCode == 76) && mods.isEmpty {
            if pressOfferIfReady(asks.byReturn) { return }
        } else if event.keyCode == 53 && mods.isEmpty {
            if pressOfferIfReady(asks.byEscape) { return }
        } else if event.keyCode == 125 || event.keyCode == 126, mods.isEmpty, asks.questions != nil {
            let back = event.keyCode == 126
            desk.act(.asks(chat, .arrow(ask: asks.card.key, question: nil, back: back)))
            return
        }
        super.keyDown(with: event)
    }

    public override func cancelOperation(_ sender: Any?) {
        if !pressOfferIfReady(asks.byEscape) {
            super.cancelOperation(sender)
        }
    }

    private func pressOfferIfReady(_ offer: Offer) -> Bool {
        guard offer.ready != nil else { return false }
        desk.press(offer)
        return true
    }

    private func syncKeysMount() {
        guard window != nil else {
            unmountKeys()
            return
        }
        let target = KeysTarget.ask(chat)
        let keys = MacEnvironment.current.keys
        if mountedTarget == target, mountedKeys === keys { return }
        unmountKeys()
        guard let keys else { return }
        mountedTarget = target
        mountedKeys = keys
        keys.mount(target) { [weak self] in
            guard let self, let window = self.window else { return false }
            return window.makeFirstResponder(self)
        }
    }

    private func unmountKeys() {
        if let mountedTarget {
            mountedKeys?.unmount(mountedTarget)
        }
        mountedTarget = nil
        mountedKeys = nil
    }

    /// Until the ask has been there long enough to read, every key pressed
    /// anywhere in the app restarts its wait timer without intercepting the key.
    private func syncKeyPressMonitor() {
        if window != nil && !asks.takesKeys {
            if keyPressMonitor == nil {
                keyPressMonitor = NSEvent.addLocalMonitorForEvents(matching: .keyDown) { [weak self] event in
                    MainActor.assumeIsolated {
                        guard let self else { return }
                        self.desk.act(.asks(self.chat, .keyPressed))
                    }
                    return event
                }
            }
        } else {
            removeKeyPressMonitor()
        }
    }

    private func removeKeyPressMonitor() {
        if let keyPressMonitor {
            NSEvent.removeMonitor(keyPressMonitor)
            self.keyPressMonitor = nil
        }
    }

    // MARK: - Rendering

    private var card: AskCard { asks.card }

    private var isQuestions: Bool {
        switch card.body {
        case .question, .form: true
        default: false
        }
    }

    private func choice(_ outcome: ChoiceOutcome) -> AmuxValues.Choice {
        card.choices.first { $0.outcome == outcome }
            ?? AmuxValues.Choice(outcome: outcome, primary: false, takesNote: false, refuses: false)
    }

    private func switchWords(_ turn: SwitchView) -> String {
        if case .approvePlan = turn.with { return ChatWords.planSwitch(choice(turn.with)) }
        return ChatWords.choice(choice(turn.with))
    }

    private func fieldId(_ field: AskField) -> FieldId { .ask(chat, card.key, field) }

    @objc private func switchToggled() {
        if let turn = asks.switch {
            desk.press(turn.turn)
        }
    }

    private func render() {
        let previousAsks = lastRenderedAsks
        lastRenderedChat = chat
        lastRenderedAsks = asks
        lastRenderedStop = stop

        // Preserve active field editor focus & selection across view updates.
        let activeEditor = window?.firstResponder as? NSTextView
        let activeField: NSView? = {
            guard let delegate = activeEditor?.delegate as? NSView,
                keptFields.values.contains(where: { $0 === delegate })
            else { return nil }
            return delegate
        }()
        let activeRanges = activeField != nil ? activeEditor?.selectedRanges : nil

        // Header
        headerIcon.glyph = .icon(isQuestions ? .messageCircleQuestion : .shield)
        headerIcon.tint = isQuestions ? Palette.nsQuestion : Palette.nsYou
        headerTitle.stringValue = ChatWords.headline(card)
        if let position = ChatWords.position(card) {
            headerPosition.stringValue = position
            headerPosition.isHidden = false
        } else {
            headerPosition.isHidden = true
        }

        // Content (skip rebuilding when body, questions, form, and link are unchanged)
        let contentUnchanged = previousAsks != nil
            && previousAsks?.card.body == card.body
            && previousAsks?.questions == asks.questions
            && previousAsks?.form == asks.form
            && previousAsks?.link == asks.link
        if !contentUnchanged {
            renderContent()
        }

        // Switch
        if let turn = asks.switch {
            switchCheckbox.title = switchWords(turn)
            switchCheckbox.state = turn.on ? .on : .off
            switchCheckbox.isEnabled = turn.turn.ready != nil
            switchCheckbox.isHidden = false
        } else {
            switchCheckbox.isHidden = true
        }

        // State
        renderState()

        // Buttons
        renderButtons()

        shutFields()

        if let activeField, let window, activeField.window === window, whyShut == nil {
            let currentDelegate = (window.firstResponder as? NSTextView)?.delegate as? NSView
            if currentDelegate !== activeField {
                window.makeFirstResponder(activeField)
                if let activeRanges, let restoredEditor = window.firstResponder as? NSTextView {
                    restoredEditor.selectedRanges = activeRanges
                }
            }
        }

        invalidateIntrinsicContentSize()
        onHeightChanged?()
    }

    /// Why no words are taken now. They would be in no answer: one is on its
    /// way without them, or is sent again as it was.
    private var whyShut: Why? {
        switch card.state {
        case .sending: .working
        case .notConfirmed: .notConfirmed
        case .open, .rejected, .dismissed: nil
        }
    }

    private func shutFields() {
        let why = whyShut
        for case let field as NSTextField in keptFields.values {
            if why != nil, field.currentEditor() != nil { window?.makeFirstResponder(nil) }
            field.isEnabled = why == nil
            field.alphaValue = why == nil ? 1 : 0.4
            field.toolTip = why.map(ChatWords.why)
        }
    }

    private func clearStack(_ stack: NSStackView, preserving fields: Set<FieldId> = []) {
        let preserved = Set(fields.compactMap { keptFields[$0] })
        for view in stack.arrangedSubviews {
            stack.removeArrangedSubview(view)
            if !preserved.contains(view) {
                view.removeFromSuperview()
            }
        }
    }

    private func reuseTextField(
        id: FieldId,
        given: Given,
        prompt: String,
        secret: Bool = false,
        onSubmit: (@MainActor () -> Void)? = nil
    ) -> NSView {
        if secret {
            if let existing = keptFields[id] as? AskSecureGivenFieldView {
                existing.update(given: given)
                existing.onSubmit = onSubmit
                existing.removeFromSuperview()
                return existing
            }
            let view = AskSecureGivenFieldView(field: id, given: given, prompt: prompt, desk: desk)
            view.onSubmit = onSubmit
            keptFields[id] = view
            return view
        } else {
            if let existing = keptFields[id] as? GivenFieldView {
                existing.update(given: given)
                existing.onSubmit = onSubmit
                existing.removeFromSuperview()
                return existing
            }
            let view = GivenFieldView(field: id, given: given, prompt: prompt, size: .prose, desk: desk)
            view.onSubmit = onSubmit
            keptFields[id] = view
            return view
        }
    }

    private func proseLabel(_ text: String, color: NSColor = Palette.nsProse) -> NSTextField {
        let label = MacLabel("", size: .prose, color: color, lines: 0, lineBreakMode: .byWordWrapping, selectable: true)
        let paragraph = NSMutableParagraphStyle()
        paragraph.lineSpacing = 6
        label.attributedStringValue = NSAttributedString(
            string: text,
            attributes: [
                .font: Faces.ui(.prose),
                .foregroundColor: color,
                .paragraphStyle: paragraph,
            ]
        )
        return label
    }

    private func renderContent() {
        clearStack(contentStack)
        switch card.body {
        case .command(let command, let cwd, let reason, let description):
            if !description.isEmpty || !reason.isEmpty {
                contentStack.addArrangedSubview(proseLabel(description.isEmpty ? reason : description))
            }
            contentStack.addArrangedSubview(
                AskMonoBoxView(text: command, folder: cwd.isEmpty ? nil : PlaceNames.path(cwd)))

        case .edit(let path, _, let added, let removed, let patch, _, let reason, _):
            if !reason.isEmpty {
                contentStack.addArrangedSubview(proseLabel(reason, color: Palette.nsTextSecondary))
            }
            let pathLabel = MacLabel(
                path, size: .meta, mono: true, color: Palette.nsProse, lines: 0,
                lineBreakMode: .byCharWrapping, selectable: true)
            pathLabel.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
            let addedLabel = MacLabel("+\(added)", size: .meta, digits: true, color: Palette.nsAdded, lines: 1)
            let removedLabel = MacLabel("−\(removed)", size: .meta, digits: true, color: Palette.nsRemoved, lines: 1)
            let spacer = NSView()
            spacer.translatesAutoresizingMaskIntoConstraints = false
            spacer.setContentHuggingPriority(.defaultLow, for: .horizontal)
            let statsRow = MacHStackView(
                spacing: 6, alignment: .centerY, arrangedSubviews: [pathLabel, addedLabel, removedLabel, spacer])
            contentStack.addArrangedSubview(statsRow)
            contentStack.addArrangedSubview(AskPatchView(path: path, patch: patch, highlighting: highlighting))

        case .tool(_, _, let arguments):
            if !arguments.isEmpty {
                contentStack.addArrangedSubview(AskMonoBoxView(text: arguments))
            }

        case .question(let all):
            if let offers = asks.questions {
                for (at, pair) in zip(all, offers.each).enumerated() {
                    let questionView = buildQuestionView(
                        at: UInt32(at),
                        question: pair.0,
                        offers: pair.1
                    )
                    contentStack.addArrangedSubview(questionView)
                }
            }

        case .plan(let title, let body):
            contentStack.addArrangedSubview(
                AskPlanView(
                    title: title,
                    markdown: body,
                    highlighting: highlighting,
                    openFile: { [desk, chat] link in
                        desk.act(.files(.agent(chat), .open(link: link, aside: false)))
                    }
                ))

        case .form(_, let message, let fields):
            if !message.isEmpty {
                contentStack.addArrangedSubview(proseLabel(message, color: Palette.nsTextSecondary))
            }
            let formStack = MacVStackView(spacing: 8, alignment: .width)
            for (at, pair) in zip(fields, asks.form).enumerated() {
                formStack.addArrangedSubview(buildFormFieldView(field: pair.0, view: pair.1, id: fieldId(.form(UInt32(at)))))
            }
            contentStack.addArrangedSubview(formStack)

        case .link(_, let message, let url, _):
            contentStack.addArrangedSubview(proseLabel(message, color: Palette.nsTextSecondary))
            if let link = asks.link {
                let urlLabel = MacLabel(
                    url, size: .meta, color: Palette.nsTextSecondary, lines: 0,
                    lineBreakMode: .byCharWrapping, selectable: true)
                urlLabel.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
                let openButton = MacPillButton(
                    link.opened ? "Open Again" : "Open Link",
                    style: .quiet,
                    small: true,
                    help: link.open.why.map(ChatWords.why)
                ) { [desk] in desk.press(link.open) }
                openButton.isHidden = !link.open.shown
                openButton.isEnabled = link.open.ready != nil
                let row = MacHStackView(spacing: 8, alignment: .centerY, arrangedSubviews: [urlLabel, openButton])
                contentStack.addArrangedSubview(row)
                if let device = link.onlyOn {
                    contentStack.addArrangedSubview(
                        MacLabel(
                            "It opens only in a browser on \(device).",
                            size: .meta, color: Palette.nsTextSecondary, lines: 0, selectable: true))
                }
            }

        case .access(let reason, let read, let write, let network, let hosts):
            if !reason.isEmpty {
                contentStack.addArrangedSubview(proseLabel(reason, color: Palette.nsTextSecondary))
            }
            let accessStack = MacVStackView(spacing: 2, alignment: .width)
            if !read.isEmpty {
                accessStack.addArrangedSubview(
                    MacLabel("Read \(read.joined(separator: ", "))", size: .meta, mono: true, color: Palette.nsProse, lines: 0, selectable: true))
            }
            if !write.isEmpty {
                accessStack.addArrangedSubview(
                    MacLabel("Write \(write.joined(separator: ", "))", size: .meta, mono: true, color: Palette.nsProse, lines: 0, selectable: true))
            }
            if network {
                let net = hosts.isEmpty ? "Network" : "Network to \(hosts.joined(separator: ", "))"
                accessStack.addArrangedSubview(
                    MacLabel(net, size: .meta, mono: true, color: Palette.nsProse, lines: 0, selectable: true))
            }
            contentStack.addArrangedSubview(accessStack)

        case .unknown:
            contentStack.addArrangedSubview(
                proseLabel(
                    "The agent is asking something this version of amux can’t read. Stop the turn to move on.",
                    color: Palette.nsTextSecondary
                ))
        }
        contentStack.isHidden = contentStack.arrangedSubviews.isEmpty
    }

    private func buildQuestionView(at index: UInt32, question: QuestionView, offers: QuestionOffers) -> NSView {
        let stack = MacVStackView(spacing: 14, alignment: .leading)
        let titleLabel = MacLabel("", size: .prose, color: Palette.nsProse, lines: 0, lineBreakMode: .byWordWrapping, selectable: true)
        titleLabel.attributedStringValue = Self.attributedInlineRuns(
            question.questionRuns, else: question.question, size: .prose, color: Palette.nsProse, lineSpacing: 6)
        stack.addArrangedSubview(titleLabel)
        titleLabel.widthAnchor.constraint(equalTo: stack.widthAnchor).isActive = true

        let optionsStack = MacVStackView(spacing: 10, alignment: .width)
        for (optIndex, pair) in zip(question.options, offers.options).enumerated() {
            let option = pair.0
            let offer = pair.1
            let preview = offers.preview == UInt32(optIndex)
            let markIcon: AmuxIcon = question.multiSelect
                ? (offer.picked ? .squareCheck : .square)
                : (offer.picked ? .circleDot : .circle)
            let icon = MacIconView(
                markIcon, size: 14, tint: offer.picked ? Palette.nsAccent : Palette.nsTextSecondary)
            let iconWrap = NSView()
            iconWrap.translatesAutoresizingMaskIntoConstraints = false
            iconWrap.addSubview(icon)
            NSLayoutConstraint.activate([
                icon.topAnchor.constraint(equalTo: iconWrap.topAnchor, constant: 1),
                icon.leadingAnchor.constraint(equalTo: iconWrap.leadingAnchor),
                icon.trailingAnchor.constraint(equalTo: iconWrap.trailingAnchor),
                icon.bottomAnchor.constraint(lessThanOrEqualTo: iconWrap.bottomAnchor),
            ])

            let textStack = MacVStackView(spacing: 3, alignment: .width)
            let optLabel = MacLabel("", size: .row, color: Palette.nsText, lines: 0, lineBreakMode: .byWordWrapping)
            optLabel.attributedStringValue = Self.attributedInlineRuns(
                option.labelRuns, else: option.label, size: .row, color: Palette.nsText, lineSpacing: 2)
            textStack.addArrangedSubview(optLabel)
            if !option.description.isEmpty {
                let descLabel = MacLabel("", size: .body, color: Palette.nsTextSecondary, lines: 0, lineBreakMode: .byWordWrapping)
                descLabel.attributedStringValue = Self.attributedInlineRuns(
                    option.descriptionRuns, else: option.description, size: .body, color: Palette.nsTextSecondary, lineSpacing: 2)
                textStack.addArrangedSubview(descLabel)
            }
            let rowContent = MacHStackView(
                spacing: 8, alignment: .top, arrangedSubviews: [iconWrap, textStack])
            let button = MacButton(
                label: option.label,
                help: offer.pick.why.map(ChatWords.why),
                cornerRadius: Radius.row,
                content: rowContent
            )
            button.hoverFill = Palette.nsHover
            button.disabledAlpha = 0.4
            button.isEnabled = offer.pick.ready != nil
            button.onClick = { [desk] in desk.press(offer.pick) }

            let optContainer = MacVStackView(spacing: 6, alignment: .width, arrangedSubviews: [button])
            if preview, !option.preview.isEmpty {
                optContainer.addArrangedSubview(AskMonoBoxView(text: option.preview, wraps: false))
            }
            optionsStack.addArrangedSubview(optContainer)
        }
        stack.addArrangedSubview(optionsStack)
        optionsStack.widthAnchor.constraint(equalTo: stack.widthAnchor).isActive = true

        if let other = offers.other {
            let field = reuseTextField(
                id: fieldId(.other(index)),
                given: other,
                prompt: "Something else",
                secret: question.secret
            )
            stack.addArrangedSubview(field)
            field.widthAnchor.constraint(equalTo: stack.widthAnchor).isActive = true
        } else if offers.somethingElse.shown {
            let button = makeOfferPill("Something else…", offer: offers.somethingElse, style: .quiet, small: true)
            stack.addArrangedSubview(button)
        }

        if let note = offers.note {
            let field = reuseTextField(
                id: fieldId(.questionNote(index)),
                given: note,
                prompt: "Add a note",
                secret: false
            )
            stack.addArrangedSubview(field)
            field.widthAnchor.constraint(equalTo: stack.widthAnchor).isActive = true
        } else if offers.addNote.shown {
            let button = makeOfferPill("Add a Note", offer: offers.addNote, style: .quiet, small: true)
            stack.addArrangedSubview(button)
        }
        return stack
    }

    private func buildFormFieldView(field: FormField, view: FormFieldView, id: FieldId) -> NSView {
        let labelText = field.required ? "\(field.title) *" : field.title
        let names: [String] = switch field.kind {
        case .choice(let options), .many(let options, _, _): options
        default: []
        }
        let stack = MacVStackView(spacing: 4, alignment: .width)
        switch view.entry {
        case .toggle(let on, let turn):
            let box = AskCheckboxView(title: field.title, isOn: on, enabled: turn.ready != nil) { [desk] in
                desk.press(turn)
            }
            stack.addArrangedSubview(box)
        case .oneOf(let options, let none):
            let row = MacHStackView(spacing: 8, alignment: .centerY)
            row.addArrangedSubview(MacLabel(labelText, size: .body, color: Palette.nsText, lines: 1))
            let popup = AskPopUpView(
                names: names,
                selectedIndex: options.firstIndex(where: \.picked),
                onSelect: { [desk] picked in
                    desk.press(picked.map { options[$0].pick } ?? none)
                }
            )
            row.addArrangedSubview(popup)
            stack.addArrangedSubview(row)
        case .anyOf(let options):
            stack.addArrangedSubview(MacLabel(labelText, size: .meta, color: Palette.nsTextSecondary, lines: 1))
            for (name, pickOffer) in zip(names, options) {
                let box = AskCheckboxView(
                    title: name, isOn: pickOffer.picked, enabled: pickOffer.pick.ready != nil
                ) { [desk] in desk.press(pickOffer.pick) }
                stack.addArrangedSubview(box)
            }
        case .text(let given):
            stack.addArrangedSubview(MacLabel(labelText, size: .meta, color: Palette.nsTextSecondary, lines: 1))
            let textField = reuseTextField(id: id, given: given, prompt: field.title)
            stack.addArrangedSubview(textField)
        }
        if let problem = view.problem {
            stack.addArrangedSubview(
                MacLabel(ChatWords.fieldProblem(problem), size: .caption, color: Palette.nsFailure, lines: 0))
        }
        return stack
    }

    private func renderState() {
        clearStack(stateContainer)
        clearStack(headerSending)
        headerSending.isHidden = card.state != .sending
        if card.state == .sending {
            let spinner = NSProgressIndicator()
            spinner.translatesAutoresizingMaskIntoConstraints = false
            spinner.style = .spinning
            spinner.controlSize = .mini
            spinner.isIndeterminate = true
            spinner.startAnimation(nil)
            headerSending.addArrangedSubview(spinner)
            headerSending.addArrangedSubview(
                MacLabel("Sending…", size: .meta, weight: .medium, color: Palette.nsTextSecondary, lines: 1))
        }
        switch card.state {
        case .rejected(let refusal):
            stateContainer.addArrangedSubview(
                MacLabel(
                    refusal.detail ?? "Your answer wasn’t accepted",
                    size: .meta, color: Palette.nsFailure, lines: 0))
        case .notConfirmed:
            let label = MacLabel("Your answer may not have arrived", size: .meta, color: Palette.nsCaution, lines: 0)
            label.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
            let spacer = NSView()
            spacer.translatesAutoresizingMaskIntoConstraints = false
            spacer.setContentHuggingPriority(.defaultLow, for: .horizontal)
            var items: [NSView] = [label, spacer]
            if asks.discard.shown {
                items.append(makeOfferPill("Discard", offer: asks.discard, style: .quiet, small: true))
            }
            if asks.resend.shown {
                items.append(makeOfferPill("Send Again", offer: asks.resend, style: .prominent, small: true))
            }
            stateContainer.addArrangedSubview(MacHStackView(spacing: 8, alignment: .centerY, arrangedSubviews: items))
        case .open, .dismissed, .sending:
            break
        }
        stateContainer.isHidden = stateContainer.arrangedSubviews.isEmpty
    }

    private func renderButtons() {
        clearStack(buttonsContainer)
        switch asks.mode {
        case .replyInstead:
            if let reply = asks.replying {
                let field = reuseTextField(
                    id: fieldId(.reply),
                    given: reply.field,
                    prompt: "Reply in your own words",
                    onSubmit: { [desk] in desk.press(reply.send) }
                )
                field.setContentHuggingPriority(.defaultLow, for: .horizontal)
                var items: [NSView] = [field]
                if asks.back.shown {
                    items.append(makeOfferPill("Cancel", offer: asks.back, style: .quiet))
                }
                if reply.send.shown {
                    items.append(
                        makeHintedPill(
                            "Reply",
                            key: "⏎",
                            works: asks.byReturn.shown,
                            offer: reply.send,
                            prominent: true
                        ))
                }
                buttonsContainer.addArrangedSubview(MacHStackView(spacing: 8, alignment: .centerY, arrangedSubviews: items))
            }

        case .denyNote:
            if let note = asks.note {
                var items: [NSView] = []
                if let given = note.field {
                    let field = reuseTextField(
                        id: fieldId(.note),
                        given: given,
                        prompt: note.required ? "What should change" : "Say why (optional)",
                        onSubmit: { [desk] in desk.press(note.send.press) }
                    )
                    field.setContentHuggingPriority(.defaultLow, for: .horizontal)
                    items.append(field)
                } else {
                    items.append(flexibleSpacer())
                }
                if asks.back.shown {
                    items.append(makeOfferPill("Cancel", offer: asks.back, style: .quiet))
                }
                for other in note.others where other.press.shown {
                    items.append(makeOfferPill(noteTitle(other), offer: other.press, style: .quiet))
                }
                if note.send.press.shown {
                    items.append(
                        makeHintedPill(
                            noteTitle(note.send),
                            key: "⏎",
                            works: asks.byReturn.shown,
                            offer: note.send.press,
                            prominent: true
                        ))
                }
                buttonsContainer.addArrangedSubview(MacHStackView(spacing: 8, alignment: .centerY, arrangedSubviews: items))
            }

        case .normal:
            if case .unknown = card.body {
                var items: [NSView] = [flexibleSpacer()]
                if stop.shown {
                    items.append(makeOfferPill("Stop", offer: stop, style: .prominent))
                }
                buttonsContainer.addArrangedSubview(MacHStackView(spacing: 8, alignment: .centerY, arrangedSubviews: items))
            } else if let all = asks.questions {
                var items: [NSView] = []
                if asks.reply.shown {
                    items.append(makeOfferPill("Reply Instead", offer: asks.reply, style: .quiet))
                }
                items.append(flexibleSpacer())
                if all.skipAll.shown {
                    items.append(makeOfferPill("Skip", offer: all.skipAll, style: .quiet))
                }
                if all.send.shown {
                    items.append(
                        makeHintedPill(
                            "Answer",
                            key: "⏎",
                            works: asks.byReturn.shown,
                            offer: all.send,
                            prominent: true
                        ))
                }
                buttonsContainer.addArrangedSubview(MacHStackView(spacing: 8, alignment: .centerY, arrangedSubviews: items))
            } else {
                var items: [NSView] = []
                if asks.reply.shown {
                    items.append(makeOfferPill("Reply Instead", offer: asks.reply, style: .quiet))
                }
                items.append(flexibleSpacer())
                for (at, refusal) in asks.refusals.enumerated() where refusal.press.shown {
                    items.append(
                        makeHintedPill(
                            ChatWords.button(choice(refusal.outcome)),
                            key: at == 0 ? "Esc" : nil,
                            works: asks.byEscape.shown,
                            offer: refusal.press,
                            prominent: false
                        ))
                }
                if let main = asks.main {
                    let hasOthers = !asks.others.isEmpty
                    if hasOthers {
                        let mainButton = makeHintedPill(
                            ChatWords.button(choice(main.outcome)),
                            key: "⏎",
                            works: asks.byReturn.shown,
                            offer: main.press,
                            prominent: true,
                            joined: true
                        )
                        let moreMenu = makeSplitMoreButton()
                        let split = MacHStackView(
                            spacing: 1, alignment: .centerY, arrangedSubviews: [mainButton, moreMenu])
                        items.append(split)
                    } else if main.press.shown {
                        items.append(
                            makeHintedPill(
                                ChatWords.button(choice(main.outcome)),
                                key: "⏎",
                                works: asks.byReturn.shown,
                                offer: main.press,
                                prominent: true
                            ))
                    }
                } else {
                    for other in asks.others where other.press.shown {
                        items.append(
                            makeHintedPill(
                                ChatWords.button(choice(other.outcome)),
                                key: nil,
                                offer: other.press,
                                prominent: false
                            ))
                    }
                }
                buttonsContainer.addArrangedSubview(MacHStackView(spacing: 8, alignment: .centerY, arrangedSubviews: items))
            }
        }
    }

    private func makeOfferPill(
        _ title: String,
        offer: Offer,
        style: MacPillButton.Style,
        small: Bool = false
    ) -> NSView {
        let button = MacPillButton(
            title,
            style: style,
            small: small,
            help: offer.why.map(ChatWords.why)
        ) { [desk] in desk.press(offer) }
        button.isHidden = !offer.shown
        button.isEnabled = offer.ready != nil
        return button
    }

    /// A key's room is there before the key works, which is a moment after the
    /// ask came: no button moves away from under the pointer.
    private func makeHintedPill(
        _ title: String,
        key: String?,
        works: Bool = false,
        offer: Offer,
        prominent: Bool,
        joined: Bool = false
    ) -> NSView {
        let button = AskHintedPillButton(
            title: title,
            keyHint: key,
            keyWorks: works,
            prominent: prominent,
            joined: joined,
            help: offer.why.map(ChatWords.why)
        ) { [desk] in desk.press(offer) }
        button.isHidden = !offer.shown
        button.isEnabled = offer.ready != nil
        return button
    }

    private func makeSplitMoreButton() -> NSView {
        let chevron = MacIconView(.chevronDown, size: 12, tint: Palette.nsOnPrimary)
        let holder = NSView()
        holder.translatesAutoresizingMaskIntoConstraints = false
        holder.addSubview(chevron)
        chevron.center(in: holder)
        holder.constrainSize(width: 26, height: 28)

        let menuButton = MacMenuButton(
            label: "More options",
            help: "More options",
            cornerRadius: Radius.control,
            content: holder
        ) { [weak self] in
            guard let self else { return nil }
            let menu = NSMenu()
            for other in self.asks.others {
                let title = ChatWords.button(self.choice(other.outcome))
                if let item = self.desk.menuItem(title, offer: other.press) {
                    menu.addItem(item)
                }
            }
            return menu.items.isEmpty ? nil : menu
        }
        menuButton.button.normalFill = Palette.nsPrimary
        menuButton.button.hoverFill = Palette.nsPrimary.withAlphaComponent(0.85)
        menuButton.button.pressedFill = nil
        menuButton.button.pressedAlpha = 0.75
        menuButton.button.disabledAlpha = 0.45
        menuButton.button.layer?.maskedCorners = [.layerMaxXMinYCorner, .layerMaxXMaxYCorner]
        menuButton.isEnabled = card.state != .sending
        return menuButton
    }

    private func noteTitle(_ answer: AnswerOffer) -> String {
        ChatWords.button(choice(answer.outcome)).replacingOccurrences(of: "…", with: "")
    }

    private func flexibleSpacer() -> NSView {
        let view = NSView()
        view.translatesAutoresizingMaskIntoConstraints = false
        view.setContentHuggingPriority(.defaultLow, for: .horizontal)
        return view
    }

    /// Renders `[InlineRun]` into `NSAttributedString` with bundled `Faces` and
    /// inline code styling.
    private static func attributedInlineRuns(
        _ runs: [InlineRun],
        else plain: String,
        size: TextSize,
        color: NSColor,
        lineSpacing: CGFloat
    ) -> NSAttributedString {
        let paragraph = NSMutableParagraphStyle()
        paragraph.lineSpacing = lineSpacing
        guard !runs.isEmpty else {
            return NSAttributedString(
                string: plain,
                attributes: [
                    .font: Faces.ui(size),
                    .foregroundColor: color,
                    .paragraphStyle: paragraph,
                ]
            )
        }
        let out = NSMutableAttributedString()
        for run in runs {
            var attrs: [NSAttributedString.Key: Any] = [
                .paragraphStyle: paragraph,
                .foregroundColor: run.code ? Palette.nsTextSecondary : color,
            ]
            if run.code {
                attrs[.font] = Faces.mono(.callout, weight: run.strong ? .semibold : .regular, italic: run.emphasis)
            } else {
                attrs[.font] = Faces.ui(size, weight: run.strong ? .semibold : .regular, italic: run.emphasis)
            }
            if run.strikethrough {
                attrs[.strikethroughStyle] = NSUnderlineStyle.single.rawValue
            }
            if let url = run.link.flatMap({ OpenableLink(string: $0)?.url }) {
                attrs[.link] = url
                attrs[.underlineStyle] = NSUnderlineStyle.single.rawValue
            }
            out.append(NSAttributedString(string: run.text, attributes: attrs))
        }
        return out
    }
}

// MARK: - AskCard Helper Views

/// Pill button with optional muted keyboard shortcut hint (`⏎` / `Esc`),
/// supporting trailing-joined split menu style.
@MainActor
private final class AskHintedPillButton: MacView {
    private let button: MacButton
    private let titleLabel: MacLabel
    private let hintLabel: MacLabel?
    private let prominent: Bool

    var isEnabled: Bool {
        get { button.isEnabled }
        set { button.isEnabled = newValue }
    }

    init(
        title: String,
        keyHint: String?,
        keyWorks: Bool,
        prominent: Bool,
        joined: Bool = false,
        help: String? = nil,
        action: @escaping @MainActor () -> Void
    ) {
        self.prominent = prominent
        self.titleLabel = MacLabel(
            title, size: .body, weight: prominent ? .medium : .regular,
            color: prominent ? Palette.nsOnPrimary : Palette.nsText, lines: 1)
        let hint: MacLabel?
        if let keyHint {
            let label = MacLabel(
                keyHint, size: .caption,
                color: (prominent ? Palette.nsOnPrimary : Palette.nsText).withAlphaComponent(keyWorks ? 0.6 : 0), lines: 1)
            hint = label
        } else {
            hint = nil
        }
        self.hintLabel = hint

        var items: [NSView] = [titleLabel]
        if let hint { items.append(hint) }
        let row = MacHStackView(
            spacing: 6,
            alignment: .firstBaseline,
            insets: NSEdgeInsets(top: 0, left: 12, bottom: 0, right: 12),
            arrangedSubviews: items
        )
        // A stack lined up on baselines keeps to its top when it is given
        // more height than its words, so it sits centred in a holder.
        let holder = NSView()
        holder.translatesAutoresizingMaskIntoConstraints = false
        holder.addSubview(row)
        row.pinHorizontal(to: holder)
        row.centerYAnchor.constraint(equalTo: holder.centerYAnchor).isActive = true
        self.button = MacButton(label: title, help: help, cornerRadius: Radius.control, content: holder)
        button.pressedFill = nil
        button.pressedAlpha = 0.75
        button.disabledAlpha = 0.45
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        button.onClick = action
        addPinnedSubview(button)
        constrainSize(height: 28)
        if joined {
            button.layer?.maskedCorners = [.layerMinXMinYCorner, .layerMinXMaxYCorner]
        }
        applyStyle()
    }

    override func applyAppearance() {
        super.applyAppearance()
        applyStyle()
    }

    private func applyStyle() {
        if prominent {
            titleLabel.textColor = Palette.nsOnPrimary
            hintLabel?.textColor = Palette.nsOnPrimary.withAlphaComponent(0.6)
            button.normalFill = Palette.nsPrimary
            button.hoverFill = Palette.nsPrimary.withAlphaComponent(0.85)
        } else {
            titleLabel.textColor = Palette.nsText
            hintLabel?.textColor = Palette.nsText.withAlphaComponent(0.6)
            button.normalFill = Palette.nsText.withAlphaComponent(0.065)
            button.hoverFill = Palette.nsText.withAlphaComponent(0.10)
        }
    }
}

/// Secure one-line `Given` field for secret ask questions.
@MainActor
private final class AskSecureGivenFieldView: NSSecureTextField, NSTextFieldDelegate {
    private let fieldId: FieldId
    private let desk: DeskDoing
    private var held: Given?
    var onSubmit: (@MainActor () -> Void)?

    init(field: FieldId, given: Given, prompt: String, desk: DeskDoing) {
        self.fieldId = field
        self.desk = desk
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        placeholderString = prompt
        font = Faces.ui(.prose)
        textColor = Palette.nsText
        isBezeled = true
        bezelStyle = .roundedBezel
        delegate = self
        update(given: given)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("init(coder:) is not supported") }

    func update(given: Given) {
        guard given.rev != held?.rev else { return }
        held = given
        if stringValue != given.words.text {
            stringValue = given.words.text
        }
    }

    func controlTextDidChange(_ obj: Notification) {
        if let act = held?.typed(stringValue, in: fieldId) { desk.act(act) }
    }

    func control(_ control: NSControl, textView: NSTextView, doCommandBy commandSelector: Selector) -> Bool {
        if commandSelector == #selector(NSResponder.insertNewline(_:)), let onSubmit {
            onSubmit()
            return true
        }
        return false
    }
}

/// Closure-backed checkbox for ask forms.
@MainActor
private final class AskCheckboxView: NSButton {
    private let onToggle: @MainActor () -> Void

    init(title: String, isOn: Bool, enabled: Bool, onToggle: @escaping @MainActor () -> Void) {
        self.onToggle = onToggle
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        setButtonType(.switch)
        self.title = title
        font = Faces.ui(.body)
        state = isOn ? .on : .off
        isEnabled = enabled
        target = self
        action = #selector(toggled)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("init(coder:) is not supported") }

    @objc private func toggled() { onToggle() }
}

/// Closure-backed popup button for `.oneOf` ask form fields.
@MainActor
private final class AskPopUpView: NSPopUpButton {
    private let onSelect: @MainActor (Int?) -> Void

    init(names: [String], selectedIndex: Int?, onSelect: @escaping @MainActor (Int?) -> Void) {
        self.onSelect = onSelect
        super.init(frame: .zero, pullsDown: false)
        translatesAutoresizingMaskIntoConstraints = false
        font = Faces.ui(.body)
        addItem(withTitle: "Choose")
        for name in names { addItem(withTitle: name) }
        if let selectedIndex, selectedIndex >= 0, selectedIndex < names.count {
            selectItem(at: selectedIndex + 1)
        } else {
            selectItem(at: 0)
        }
        target = self
        action = #selector(changed)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("init(coder:) is not supported") }

    @objc private func changed() {
        let index = indexOfSelectedItem
        onSelect(index > 0 ? index - 1 : nil)
    }
}

/// A command or arguments in mono, which go on under themselves so that no
/// part of what is to be allowed is out of sight to the side. An option's
/// preview keeps its lines, which may be a drawing: it scrolls sideways, with
/// a trailing fade while there is more.
@MainActor
private final class AskMonoBoxView: MacView {
    private let scrollView = NSScrollView()
    private let textView = NSTextView()
    private let fadeLayer = CAGradientLayer()
    private let fadeOverlay = NSView()
    private var boundsObserver: NSObjectProtocol?
    private let wraps: Bool
    private var heightConstraint: NSLayoutConstraint?

    /// The tallest it is before it scrolls: all of what is to be allowed can
    /// be read. It ends in the middle of a line, a sign that there is more.
    private static let tallest: CGFloat = 236

    init(text: String, folder: String? = nil, wraps: Bool = true) {
        self.wraps = wraps
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        layer?.cornerRadius = Radius.well
        layer?.cornerCurve = .continuous
        layer?.borderWidth = 1
        layer?.masksToBounds = true

        scrollView.translatesAutoresizingMaskIntoConstraints = false
        scrollView.drawsBackground = false
        scrollView.borderType = .noBorder
        scrollView.hasHorizontalScroller = false
        scrollView.hasVerticalScroller = true
        scrollView.autohidesScrollers = true
        scrollView.contentView.postsBoundsChangedNotifications = true

        textView.isEditable = false
        textView.isSelectable = true
        textView.drawsBackground = false
        textView.isRichText = true
        textView.isHorizontallyResizable = !wraps
        textView.isVerticallyResizable = false
        textView.textContainerInset = NSSize(width: 12, height: 10)
        textView.textContainer?.lineFragmentPadding = 0
        textView.textContainer?.widthTracksTextView = wraps
        textView.textContainer?.containerSize = NSSize(
            width: CGFloat.greatestFiniteMagnitude, height: CGFloat.greatestFiniteMagnitude)
        textView.maxSize = NSSize(width: CGFloat.greatestFiniteMagnitude, height: CGFloat.greatestFiniteMagnitude)

        let paragraph = NSMutableParagraphStyle()
        paragraph.lineSpacing = 3
        let font = Faces.mono(.callout)
        let attr = NSMutableAttributedString()
        if let folder {
            attr.append(
                NSAttributedString(
                    string: "\(folder) ❯ ",
                    attributes: [
                        .font: font,
                        .foregroundColor: Palette.nsTextTertiary,
                        .paragraphStyle: paragraph,
                    ]))
        }
        attr.append(
            NSAttributedString(
                string: text,
                attributes: [
                    .font: font,
                    .foregroundColor: Palette.nsProse,
                    .paragraphStyle: paragraph,
                ]))
        textView.textStorage?.setAttributedString(attr)
        textView.layoutManager?.ensureLayout(for: textView.textContainer!)
        let used = textView.layoutManager?.usedRect(for: textView.textContainer!) ?? .zero
        let width = ceil(used.width + 24)
        let height = max(ceil(font.ascender - font.descender + font.leading + 20), ceil(used.height + 20))
        textView.frame = NSRect(x: 0, y: 0, width: width, height: height)

        scrollView.documentView = textView
        addPinnedSubview(scrollView)
        let heightConstraint = heightAnchor.constraint(equalToConstant: min(height, Self.tallest))
        heightConstraint.isActive = true
        self.heightConstraint = heightConstraint

        fadeOverlay.translatesAutoresizingMaskIntoConstraints = false
        fadeOverlay.wantsLayer = true
        fadeLayer.startPoint = CGPoint(x: 0, y: 0.5)
        fadeLayer.endPoint = CGPoint(x: 1, y: 0.5)
        fadeOverlay.layer?.addSublayer(fadeLayer)
        addSubview(fadeOverlay)
        NSLayoutConstraint.activate([
            fadeOverlay.topAnchor.constraint(equalTo: topAnchor, constant: 1),
            fadeOverlay.bottomAnchor.constraint(equalTo: bottomAnchor, constant: -1),
            fadeOverlay.trailingAnchor.constraint(equalTo: trailingAnchor, constant: -1),
            fadeOverlay.widthAnchor.constraint(equalToConstant: 32),
        ])

        boundsObserver = NotificationCenter.default.addObserver(
            forName: NSView.boundsDidChangeNotification,
            object: scrollView.contentView,
            queue: .main
        ) { [weak self] _ in
            MainActor.assumeIsolated { self?.updateFade() }
        }
        applyAppearance()
    }

    isolated deinit {
        if let boundsObserver {
            NotificationCenter.default.removeObserver(boundsObserver)
        }
    }

    override func layout() {
        super.layout()
        fadeLayer.frame = fadeOverlay.bounds
        wrap()
        updateFade()
    }

    /// Lays the lines out in the width there is, and is as tall as they make
    /// it.
    private func wrap() {
        let width = scrollView.contentSize.width
        guard wraps, width > 24, let container = textView.textContainer, let layout = textView.layoutManager
        else { return }
        textView.setFrameSize(NSSize(width: width, height: textView.frame.height))
        layout.ensureLayout(for: container)
        let height = ceil(layout.usedRect(for: container).height + 20)
        textView.setFrameSize(NSSize(width: width, height: height))
        let shown = min(height, Self.tallest)
        if let heightConstraint, abs(heightConstraint.constant - shown) > 0.5 {
            heightConstraint.constant = shown
        }
    }

    override func applyAppearance() {
        super.applyAppearance()
        layer?.backgroundColor = resolvedCGColor(Palette.nsInset)
        layer?.borderColor = resolvedCGColor(Palette.nsLine)
        fadeLayer.colors = [
            resolvedCGColor(Palette.nsInset.withAlphaComponent(0)),
            resolvedCGColor(Palette.nsInset),
        ]
    }

    private func updateFade() {
        let clip = scrollView.contentView.bounds
        let docWidth = wraps ? 0 : textView.frame.width
        fadeOverlay.isHidden = (clip.origin.x + clip.width >= docWidth - 1)
    }
}

/// Plan markdown rendered natively with `MacProseBlockListView` inside a
/// scrollable container (max height 280).
@MainActor
private final class AskPlanView: MacView, MacFileOpening {
    private let scrollView = NSScrollView()
    private let documentView = FlippedPlanDoc()
    private let titleLabel: MacLabel?
    private let proseList = MacProseBlockListView()
    private let openFileAction: @MainActor (FileLink) -> Void
    private var heightConstraint: NSLayoutConstraint?

    func open(file: FileLink) { openFileAction(file) }
    func open(web url: URL) { Outside.current.open(url) }
    var previewDevice: String? { nil }
    func openAsPreview(_ url: URL) {}

    init(
        title: String?,
        markdown: Markdown,
        highlighting: CodeHighlighting,
        openFile: @escaping @MainActor (FileLink) -> Void
    ) {
        self.openFileAction = openFile
        if let title {
            let label = MacLabel(title, size: .title, weight: .semibold, color: Palette.nsText, lines: 0, selectable: true)
            self.titleLabel = label
        } else {
            self.titleLabel = nil
        }
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false

        scrollView.translatesAutoresizingMaskIntoConstraints = false
        scrollView.drawsBackground = false
        scrollView.borderType = .noBorder
        scrollView.hasVerticalScroller = true
        scrollView.autohidesScrollers = true
        scrollView.scrollerStyle = .overlay

        if let titleLabel { documentView.addSubview(titleLabel) }
        documentView.addSubview(proseList)
        proseList.configure(blocks: markdown.blocks, streaming: false, quiet: false, highlighting: highlighting)
        scrollView.documentView = documentView
        addPinnedSubview(scrollView)

        let constraint = heightAnchor.constraint(equalToConstant: 120)
        constraint.isActive = true
        heightConstraint = constraint
    }

    override func layout() {
        super.layout()
        let width = max(1, bounds.width - 8)
        var y: CGFloat = 0
        if let titleLabel {
            let h = ceil(titleLabel.cell?.cellSize(forBounds: NSRect(x: 0, y: 0, width: width, height: 1000)).height ?? 20)
            titleLabel.frame = NSRect(x: 0, y: y, width: width, height: h)
            y += h + 8
        }
        let proseHeight = ceil(proseList.preferredHeight(forWidth: width))
        proseList.frame = NSRect(x: 0, y: y, width: width, height: proseHeight)
        y += proseHeight
        documentView.frame = NSRect(x: 0, y: 0, width: bounds.width, height: y)
        let targetHeight = min(280, max(24, y))
        if let heightConstraint, abs(heightConstraint.constant - targetHeight) > 0.5 {
            heightConstraint.constant = targetHeight
            invalidateIntrinsicContentSize()
        }
    }

    private final class FlippedPlanDoc: NSView {
        override var isFlipped: Bool { true }
    }
}

/// An edit's patch, file by file: each file's lines added and removed in
/// their colours, syntax-highlighted via `CodeHighlighting`.
@MainActor
private final class AskPatchView: MacView {
    private let scrollView = NSScrollView()
    private let documentView = FlippedPatchDoc()
    private let stack = MacVStackView(spacing: 0, alignment: .width)
    private let path: String
    private let patch: [FilePatch]
    private let highlighting: CodeHighlighting
    private var fileViews: [FilePatchLinesView] = []
    private var heightConstraint: NSLayoutConstraint?

    init(path: String, patch: [FilePatch], highlighting: CodeHighlighting) {
        self.path = path
        self.patch = patch
        self.highlighting = highlighting
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        layer?.cornerRadius = Radius.well
        layer?.cornerCurve = .continuous
        layer?.masksToBounds = true

        scrollView.translatesAutoresizingMaskIntoConstraints = false
        scrollView.drawsBackground = false
        scrollView.borderType = .noBorder
        scrollView.hasVerticalScroller = true
        scrollView.autohidesScrollers = true
        scrollView.scrollerStyle = .overlay
        scrollView.documentView = documentView

        documentView.translatesAutoresizingMaskIntoConstraints = false
        documentView.addPinnedSubview(stack)
        addPinnedSubview(scrollView)
        NSLayoutConstraint.activate([
            documentView.topAnchor.constraint(equalTo: scrollView.contentView.topAnchor),
            documentView.leadingAnchor.constraint(equalTo: scrollView.contentView.leadingAnchor),
            documentView.trailingAnchor.constraint(equalTo: scrollView.contentView.trailingAnchor),
        ])

        for file in patch {
            let view = FilePatchLinesView(
                path: file.file?.path ?? path,
                file: file,
                highlighting: highlighting
            )
            fileViews.append(view)
            stack.addArrangedSubview(view)
        }

        let constraint = heightAnchor.constraint(equalToConstant: 80)
        constraint.priority = .defaultHigh
        constraint.isActive = true
        heightConstraint = constraint
        heightAnchor.constraint(lessThanOrEqualToConstant: 220).isActive = true

        applyAppearance()
    }

    override func layout() {
        super.layout()
        stack.layoutSubtreeIfNeeded()
        let contentHeight = max(24, ceil(stack.fittingSize.height))
        let target = min(220, contentHeight)
        if let heightConstraint, abs(heightConstraint.constant - target) > 0.5 {
            heightConstraint.constant = target
            invalidateIntrinsicContentSize()
        }
    }

    override func applyAppearance() {
        super.applyAppearance()
        layer?.backgroundColor = resolvedCGColor(Palette.nsInset)
    }

    private final class FlippedPatchDoc: NSView {
        override var isFlipped: Bool { true }
    }
}

/// One file's part of an `AskPatchView`, asynchronously highlighting via
/// `CodeHighlighting.follow`.
@MainActor
private final class FilePatchLinesView: MacView {
    private let path: String
    private let file: FilePatch
    private let highlighting: CodeHighlighting
    private let stack = MacVStackView(spacing: 0, alignment: .width)
    private var lineViews: [PatchLineView] = []
    private var highlightTask: Task<Void, Never>?
    private var highlighted: HighlightedCode?

    init(path: String, file: FilePatch, highlighting: CodeHighlighting) {
        self.path = path
        self.file = file
        self.highlighting = highlighting
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        addPinnedSubview(stack)

        let request = CodeHighlighting.Request.patch(path: path, hunks: file.hunks)
        let texts = file.hunks.flatMap { $0.lines.map(\.text) }
        let kept = highlighting.kept(request)
        self.highlighted = kept
        let runs = kept?.runs(texts) ?? HighlightedCode.plain(texts)
        let firsts = Self.firsts(file.hunks)

        if let header = file.file {
            let headerLabel = MacLabel(header.path, size: .caption, weight: .semibold, color: Palette.nsText, lines: 1)
            let wrap = NSView()
            wrap.translatesAutoresizingMaskIntoConstraints = false
            wrap.addPinnedSubview(headerLabel, insets: NSEdgeInsets(top: 4, left: 6, bottom: 4, right: 6))
            stack.addArrangedSubview(wrap)
        }
        for (number, hunk) in file.hunks.enumerated() {
            if number > 0 {
                let dividerWrap = NSView()
                dividerWrap.translatesAutoresizingMaskIntoConstraints = false
                dividerWrap.addPinnedSubview(
                    MacHairlineView(axis: .horizontal, color: Palette.nsLine),
                    insets: NSEdgeInsets(top: 4, left: 0, bottom: 4, right: 0))
                stack.addArrangedSubview(dividerWrap)
            }
            for (index, line) in hunk.lines.enumerated() {
                let lineView = PatchLineView(
                    kind: line.kind,
                    text: line.text,
                    runs: runs[firsts[number] + index]
                )
                lineViews.append(lineView)
                stack.addArrangedSubview(lineView)
            }
        }

        if kept == nil {
            highlightTask = Task { @MainActor [weak self] in
                await highlighting.follow(request) { [weak self] answer in
                    guard let self, let answer else { return }
                    self.highlighted = answer
                    self.applyHighlight(answer)
                }
            }
        }
    }

    isolated deinit {
        highlightTask?.cancel()
        highlightTask = nil
    }

    private func applyHighlight(_ code: HighlightedCode) {
        let texts = file.hunks.flatMap { $0.lines.map(\.text) }
        let runs = code.runs(texts)
        for (view, lineRuns) in zip(lineViews, runs) {
            view.update(runs: lineRuns)
        }
    }

    private static func firsts(_ hunks: [PatchHunk]) -> [Int] {
        var at = 0
        return hunks.map { hunk in
            defer { at += hunk.lines.count }
            return at
        }
    }
}

/// One line of a diff: its sign, hanging indent, syntax-coloured code, and
/// added/removed background wash.
@MainActor
private final class PatchLineView: MacView {
    private let kind: LineKind
    private let text: String
    private let code: String
    private var runs: [CodeRun]?
    private let codeLabel: MacLabel

    init(kind: LineKind, text: String, runs: [CodeRun]?) {
        self.kind = kind
        self.text = text
        let (indent, code) = PatchText.split(text)
        self.code = code
        self.runs = runs
        self.codeLabel = MacLabel(
            "", size: .small, mono: true, color: Palette.nsProse, lines: 0, lineBreakMode: .byWordWrapping, selectable: true)
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false

        let signText: String = switch kind {
        case .added: "+"
        case .removed: "−"
        case .context: " "
        }
        let signColor: NSColor = switch kind {
        case .added: Palette.nsAdded
        case .removed: Palette.nsRemoved
        case .context: Palette.nsTextSecondary
        }
        let signLabel = MacLabel(signText, size: .small, mono: true, color: signColor, lines: 1, alignment: .center)
        signLabel.constrainSize(width: 16)
        signLabel.setContentHuggingPriority(.required, for: .horizontal)
        signLabel.setContentCompressionResistancePriority(.required, for: .horizontal)

        var items: [NSView] = [signLabel]
        if !indent.isEmpty {
            let indentLabel = MacLabel(indent, size: .small, mono: true, color: Palette.nsProse, lines: 1)
            indentLabel.setContentHuggingPriority(.required, for: .horizontal)
            indentLabel.setContentCompressionResistancePriority(.required, for: .horizontal)
            items.append(indentLabel)
        }
        codeLabel.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        items.append(codeLabel)

        let row = MacHStackView(
            spacing: 0,
            alignment: .firstBaseline,
            insets: NSEdgeInsets(top: 1, left: 0, bottom: 1, right: 0),
            arrangedSubviews: items
        )
        addPinnedSubview(row)
        refreshCodeText()
        applyAppearance()
    }

    func update(runs: [CodeRun]?) {
        self.runs = runs
        refreshCodeText()
    }

    override func applyAppearance() {
        super.applyAppearance()
        switch kind {
        case .added:
            layer?.backgroundColor = resolvedCGColor(Palette.nsAdded.withAlphaComponent(PatchText.wash))
        case .removed:
            layer?.backgroundColor = resolvedCGColor(Palette.nsRemoved.withAlphaComponent(PatchText.wash))
        case .context:
            layer?.backgroundColor = nil
        }
        refreshCodeText()
    }

    private func refreshCodeText() {
        let font = Faces.mono(.small)
        guard let runs else {
            codeLabel.attributedStringValue = NSAttributedString(
                string: code, attributes: [.font: font, .foregroundColor: Palette.nsProse])
            return
        }
        let trimmed = PatchText.dropping(text.count - code.count, from: runs)
        let out = NSMutableAttributedString()
        for run in trimmed {
            let color = Palette.nsSyntax(run.kind) ?? Palette.nsProse
            out.append(NSAttributedString(string: run.text, attributes: [.font: font, .foregroundColor: color]))
        }
        codeLabel.attributedStringValue = out
    }
}

/// Shared diff-line text helpers and wash constant (referenced by unit and
/// contrast tests).
enum PatchText {
    /// How strongly a changed line's green or red lies under it: enough to
    /// read as a change, light enough that its code's colours still read.
    static let wash = 0.1

    /// The line's indent, as no-break spaces with tabs four wide, and the code
    /// after it.
    static func split(_ text: String) -> (indent: String, code: String) {
        let indent = text.prefix { $0 == " " || $0 == "\t" }
        let width = indent.reduce(0) { $0 + ($1 == "\t" ? 4 : 1) }
        return (String(repeating: "\u{00A0}", count: width), String(text.dropFirst(indent.count)))
    }

    /// `runs` without their first `count` characters: the coloured code after
    /// an indent drawn as a column of its own.
    static func dropping(_ count: Int, from runs: [CodeRun]) -> [CodeRun] {
        var left = count
        return runs.compactMap { run in
            guard left > 0 else { return run }
            let cut = min(left, run.text.count)
            left -= cut
            let rest = String(run.text.dropFirst(cut))
            return rest.isEmpty ? nil : CodeRun(text: rest, kind: run.kind)
        }
    }
}
