import AmuxAppCore
import AmuxDesign
import AmuxValues
import AmuxWords
import UIKit

/// The head ask, docked where the composer was. Every kind fills one
/// anatomy: the head (an accent mark with the kind's glyph, what it wants,
/// "1 of 3", and the ⋯ menu that always carries Interrupt), the subject
/// verbatim in a sunken box, why it asks, the choices it offers as rows
/// stated as outcomes, and a pair of buttons with the likely one filled.
public final class AskCardUIView: AmuxView {
    private var chat: ChatId
    private var asks: AsksView
    private var stop: AmuxAppCore.Offer
    private let phone: PhoneDoing
    private var maxHeight: CGFloat?
    private var wholeDiff = false

    private let frosted: FrostedView
    private let sendingRow = UIView()
    private let sendingLabel: AmuxLabel
    private let mainStack = VStackView(spacing: 12)
    private let headHolder = UIView()
    private let stateHolder = UIView()
    private let scrollView = UIScrollView()
    private let scrollContentStack = VStackView(spacing: 12)
    private let footerHolder = UIView()
    private var scrollHeightConstraint: NSLayoutConstraint!
    private var lastLayoutWidth: CGFloat = 0

    /// Cached text inputs keyed by `FieldId` so typing into a field never loses
    /// focus or caret position when core echoes an updated `AsksView`.
    private var textFields: [FieldId: SyncedTextField] = [:]
    private var textViews: [FieldId: SyncedTextView] = [:]
    private var formProblemLabels: [String: AmuxLabel] = [:]
    private var questionOptionRows: [(button: AmuxButton, row: OptionRowView)] = []
    private var lastCardKey: String?
    private var lastScrollStructure: ScrollStructure?

    private struct ScrollStructure: Equatable {
        let chat: ChatId
        let cardKey: String
        let cardState: CardState
        let cardBody: AskBody
        let mode: AskMode
        let wholeDiff: Bool
        let hasNote: Bool
        let hasNoteField: Bool
        let noteRequired: Bool?
        let hasReply: Bool
        let replyOffer: AmuxAppCore.Offer
        let backOffer: AmuxAppCore.Offer
        let othersOutcomes: [ChoiceOutcome]
        let othersOffers: [AmuxAppCore.Offer]
        let switchOn: Bool?
        let switchWith: ChoiceOutcome?
        let switchTurn: AmuxAppCore.Offer?
        let mainOutcome: ChoiceOutcome?
        let linkOnlyOn: String?
        let questionStep: UInt32?
        let questionReviewing: Bool?
        let questionReviewOffer: AmuxAppCore.Offer?
        let questionStepChips: [String]
        let questionReviewEntries: [String]
        let questionHasOther: Bool?
        let questionSomethingElse: AmuxAppCore.Offer?
        let questionHasNote: Bool?
        let questionAddNote: AmuxAppCore.Offer?
        let questionPreview: Int?
        let formNonTextSignature: [String]
    }

    private var card: AskCard { asks.card }

    public init(
        chat: ChatId,
        asks: AsksView,
        stop: AmuxAppCore.Offer,
        phone: PhoneDoing,
        maxHeight: CGFloat? = nil,
        design: Design = .app
    ) {
        self.chat = chat
        self.asks = asks
        self.stop = stop
        self.phone = phone
        self.maxHeight = maxHeight
        self.frosted = FrostedView(finish: .panel, cornerRadius: design.metrics.floatRadius, design: design)
        self.sendingLabel = AmuxLabel("", role: .detail, ink: design.ink, lines: 1, design: design)
        super.init(design: design)
        translatesAutoresizingMaskIntoConstraints = false
        backgroundColor = .clear

        addPinnedSubview(frosted)

        // Sending compact row
        sendingRow.translatesAutoresizingMaskIntoConstraints = false
        let sendingIcon = AmuxIconView(.circleArrowUp, size: 20, tint: design.inkMuted.uiColor)
        let sendingH = HStackView(
            spacing: 10,
            alignment: .center,
            insets: UIEdgeInsets(top: 13, left: 16, bottom: 13, right: 16),
            arrangedSubviews: [sendingIcon, sendingLabel, UIView()]
        )
        sendingRow.addPinnedSubview(sendingH)
        sendingRow.isAccessibilityElement = true
        frosted.contentView.addPinnedSubview(sendingRow)

        // Main card stack: head, state, scrolling body, pinned footer
        headHolder.translatesAutoresizingMaskIntoConstraints = false
        stateHolder.translatesAutoresizingMaskIntoConstraints = false
        footerHolder.translatesAutoresizingMaskIntoConstraints = false

        scrollView.translatesAutoresizingMaskIntoConstraints = false
        scrollView.showsVerticalScrollIndicator = true
        scrollView.showsHorizontalScrollIndicator = false
        scrollView.alwaysBounceVertical = false
        scrollView.clipsToBounds = true
        scrollView.addSubview(scrollContentStack)
        // Small horizontal inset overhang so system UISwitch tracks are not clipped.
        scrollContentStack.isLayoutMarginsRelativeArrangement = true
        scrollContentStack.directionalLayoutMargins = NSDirectionalEdgeInsets(top: 0, leading: 6, bottom: 0, trailing: 6)
        NSLayoutConstraint.activate([
            scrollContentStack.topAnchor.constraint(equalTo: scrollView.contentLayoutGuide.topAnchor),
            scrollContentStack.bottomAnchor.constraint(equalTo: scrollView.contentLayoutGuide.bottomAnchor),
            scrollContentStack.leadingAnchor.constraint(equalTo: scrollView.contentLayoutGuide.leadingAnchor),
            scrollContentStack.trailingAnchor.constraint(equalTo: scrollView.contentLayoutGuide.trailingAnchor),
            scrollContentStack.widthAnchor.constraint(equalTo: scrollView.frameLayoutGuide.widthAnchor),
        ])
        scrollHeightConstraint = scrollView.heightAnchor.constraint(equalToConstant: 0)
        scrollHeightConstraint.priority = .defaultHigh
        scrollHeightConstraint.isActive = true

        let scrollWrap = UIView()
        scrollWrap.translatesAutoresizingMaskIntoConstraints = false
        scrollWrap.addSubview(scrollView)
        NSLayoutConstraint.activate([
            scrollView.topAnchor.constraint(equalTo: scrollWrap.topAnchor),
            scrollView.bottomAnchor.constraint(equalTo: scrollWrap.bottomAnchor),
            scrollView.leadingAnchor.constraint(equalTo: scrollWrap.leadingAnchor, constant: -6),
            scrollView.trailingAnchor.constraint(equalTo: scrollWrap.trailingAnchor, constant: 6),
        ])

        mainStack.isLayoutMarginsRelativeArrangement = true
        mainStack.directionalLayoutMargins = NSDirectionalEdgeInsets(top: 16, leading: 16, bottom: 16, trailing: 16)
        mainStack.addArrangedSubview(headHolder)
        mainStack.addArrangedSubview(stateHolder)
        mainStack.addArrangedSubview(scrollWrap)
        mainStack.addArrangedSubview(footerHolder)
        frosted.contentView.addPinnedSubview(mainStack)

        rebuild()
    }

    public func update(
        chat: ChatId,
        asks: AsksView,
        stop: AmuxAppCore.Offer,
        maxHeight: CGFloat? = nil
    ) {
        let keyChanged = lastCardKey != asks.card.key
        let capChanged = self.maxHeight != maxHeight
        let dataChanged = self.chat != chat || self.asks != asks || self.stop != stop
        self.chat = chat
        self.asks = asks
        self.stop = stop
        self.maxHeight = maxHeight
        if keyChanged {
            wholeDiff = false
            lastScrollStructure = nil
            textFields.removeAll()
            textViews.removeAll()
            formProblemLabels.removeAll()
            questionOptionRows.removeAll()
        }
        if dataChanged || keyChanged {
            rebuild()
        } else if capChanged {
            updateScrollHeight(forWidth: bounds.width)
        }
    }

    public override func applyAppearance() {
        super.applyAppearance()
        lastScrollStructure = nil
        rebuild()
    }

    public override func layoutSubviews() {
        super.layoutSubviews()
        if bounds.width > 0, abs(bounds.width - lastLayoutWidth) > 0.5 {
            lastLayoutWidth = bounds.width
            updateScrollHeight(forWidth: bounds.width)
        }
    }

    private func updateScrollHeight(forWidth totalWidth: CGFloat) {
        guard !scrollView.isHidden else {
            if scrollHeightConstraint.constant != 0 { scrollHeightConstraint.constant = 0 }
            return
        }
        let width = totalWidth > 0 ? totalWidth : 360
        let innerW = max(1, width - 32)
        let scrollW = innerW + 12

        let contentSize = scrollContentStack.systemLayoutSizeFitting(
            CGSize(width: scrollW, height: UIView.layoutFittingCompressedSize.height),
            withHorizontalFittingPriority: .required,
            verticalFittingPriority: .fittingSizeLevel
        )
        let contentH = ceil(contentSize.height)

        var fixedH: CGFloat = 32
        var visibleSections = 1 // scrollWrap itself
        if !headHolder.isHidden {
            fixedH += ceil(headHolder.systemLayoutSizeFitting(
                CGSize(width: innerW, height: UIView.layoutFittingCompressedSize.height),
                withHorizontalFittingPriority: .required,
                verticalFittingPriority: .fittingSizeLevel
            ).height)
            visibleSections += 1
        }
        if !stateHolder.isHidden {
            fixedH += ceil(stateHolder.systemLayoutSizeFitting(
                CGSize(width: innerW, height: UIView.layoutFittingCompressedSize.height),
                withHorizontalFittingPriority: .required,
                verticalFittingPriority: .fittingSizeLevel
            ).height)
            visibleSections += 1
        }
        if !footerHolder.isHidden {
            fixedH += ceil(footerHolder.systemLayoutSizeFitting(
                CGSize(width: innerW, height: UIView.layoutFittingCompressedSize.height),
                withHorizontalFittingPriority: .required,
                verticalFittingPriority: .fittingSizeLevel
            ).height)
            visibleSections += 1
        }
        fixedH += CGFloat(max(0, visibleSections - 1)) * 12

        let availableScroll = maxHeight.map { max(44, $0 - fixedH) } ?? .greatestFiniteMagnitude
        let targetH = min(contentH, availableScroll)
        if abs(scrollHeightConstraint.constant - targetH) > 0.5 {
            scrollHeightConstraint.constant = targetH
        }
        scrollView.alwaysBounceVertical = contentH > availableScroll + 1
    }

    // MARK: - Rebuild

    private var stateName: String {
        switch card.state {
        case .open: "open"
        case .sending: "sending"
        case .rejected: "rejected"
        case .notConfirmed: "not-confirmed"
        case .dismissed: "dismissed"
        }
    }

    private var showsBody: Bool {
        switch card.state {
        case .open, .rejected: true
        case .sending, .notConfirmed, .dismissed: false
        }
    }

    private func field(_ askField: AskField) -> FieldId { .ask(chat, card.key, askField) }

    private func choice(_ outcome: ChoiceOutcome) -> AmuxValues.Choice {
        card.choices.first { $0.outcome == outcome }
            ?? AmuxValues.Choice(outcome: outcome, primary: false, takesNote: false, refuses: false)
    }

    private func choiceIndex(_ outcome: ChoiceOutcome) -> Int {
        card.choices.firstIndex { $0.outcome == outcome } ?? 0
    }

    private func currentScrollStructure() -> ScrollStructure {
        let qOffers: QuestionOffers?
        let qPreview: Int?
        var stepChipsSig: [String] = []
        var reviewEntriesSig: [String] = []
        if case .question(let questions) = card.body, let offers = asks.questions {
            let step = Int(offers.step)
            stepChipsSig = offers.each.enumerated().map { idx, item in
                let state = (!offers.reviewing && idx == step) ? "current" : stepState(offers, index: idx)
                return "\(idx):\(state):\(item.go)"
            }
            if offers.reviewing {
                reviewEntriesSig = zip(questions, offers.each).map { question, item in
                    "\(summaryWords(item.summary, question: question, item: item))|\(item.note?.words.text ?? "")|\(item.go)"
                }
                qOffers = nil
                qPreview = nil
            } else if questions.indices.contains(step), offers.each.indices.contains(step) {
                qOffers = offers.each[step]
                qPreview = previewed(questions[step], offers: offers.each[step])
            } else {
                qOffers = nil
                qPreview = nil
            }
        } else {
            qOffers = nil
            qPreview = nil
        }
        let formSig: [String] = asks.form.enumerated().map { index, f in
            switch f.entry {
            case .text: return "text:\(index)"
            case .toggle(let on, _): return "toggle:\(index):\(on)"
            case .oneOf(let opts, _): return "oneOf:\(index):\(opts.map(\.picked))"
            case .anyOf(let opts): return "anyOf:\(index):\(opts.map(\.picked))"
            }
        }
        return ScrollStructure(
            chat: chat,
            cardKey: card.key,
            cardState: card.state,
            cardBody: card.body,
            mode: asks.mode,
            wholeDiff: wholeDiff,
            hasNote: asks.note != nil,
            hasNoteField: asks.note?.field != nil,
            noteRequired: asks.note?.required,
            hasReply: asks.replying != nil,
            replyOffer: asks.reply,
            backOffer: asks.back,
            othersOutcomes: asks.others.map(\.outcome),
            othersOffers: asks.others.map(\.press),
            switchOn: asks.switch?.on,
            switchWith: asks.switch?.with,
            switchTurn: asks.switch?.turn,
            mainOutcome: asks.main?.outcome,
            linkOnlyOn: asks.link?.onlyOn,
            questionStep: asks.questions?.step,
            questionReviewing: asks.questions?.reviewing,
            questionReviewOffer: asks.questions?.review,
            questionStepChips: stepChipsSig,
            questionReviewEntries: reviewEntriesSig,
            questionHasOther: qOffers.map { $0.other != nil },
            questionSomethingElse: qOffers?.somethingElse,
            questionHasNote: qOffers.map { $0.note != nil },
            questionAddNote: qOffers?.addNote,
            questionPreview: qPreview,
            formNonTextSignature: formSig
        )
    }

    private func rebuild() {
        rebuildContent()
    }

    private func rebuildContent() {
        lastCardKey = card.key
        accessibilityIdentifier = "ask"
        setAmuxReport("ask", label: ChatWords.headline(card), value: stateName)

        if case .sending = card.state {
            lastScrollStructure = nil
            sendingRow.isHidden = false
            mainStack.isHidden = true
            sendingLabel.text = String(localized: "Sending your answer · \(ChatWords.headline(card))")
            sendingRow.accessibilityIdentifier = "ask.sending"
            sendingRow.accessibilityLabel = ChatWords.headline(card)
            return
        }

        sendingRow.isHidden = true
        mainStack.isHidden = false

        replaceChildren(of: headHolder, with: makeHead())

        if let stateView = makeStateLine() {
            stateHolder.isHidden = false
            replaceChildren(of: stateHolder, with: stateView)
        } else {
            stateHolder.isHidden = true
            clearChildren(of: stateHolder)
        }

        clearChildren(of: footerHolder)

        guard showsBody else {
            lastScrollStructure = nil
            for subview in scrollContentStack.arrangedSubviews {
                scrollContentStack.removeArrangedSubview(subview)
                subview.removeFromSuperview()
            }
            formProblemLabels.removeAll()
            questionOptionRows.removeAll()
            scrollView.isHidden = true
            scrollView.superview?.isHidden = true
            footerHolder.isHidden = true
            updateScrollHeight(forWidth: bounds.width)
            return
        }

        scrollView.isHidden = false
        scrollView.superview?.isHidden = false

        let structure = currentScrollStructure()
        let structureChanged = structure != lastScrollStructure

        if structureChanged {
            lastScrollStructure = structure
            formProblemLabels.removeAll()
            questionOptionRows.removeAll()
            for subview in scrollContentStack.arrangedSubviews {
                scrollContentStack.removeArrangedSubview(subview)
                subview.removeFromSuperview()
            }
            if case .question(let asked) = card.body, let questions = asks.questions {
                buildQuestionContent(questions: asked, offers: questions)
            } else {
                buildStandardContent()
            }
        } else {
            syncLiveInputsInPlace()
        }

        if case .question(let asked) = card.body, let questions = asks.questions {
            if let footer = buildQuestionFooter(questions: asked, offers: questions) {
                footerHolder.isHidden = false
                replaceChildren(of: footerHolder, with: footer)
            } else {
                footerHolder.isHidden = true
            }
        } else {
            if let footer = buildStandardFooter() {
                footerHolder.isHidden = false
                replaceChildren(of: footerHolder, with: footer)
            } else {
                footerHolder.isHidden = true
            }
        }

        scrollView.isHidden = scrollContentStack.arrangedSubviews.isEmpty
        scrollView.superview?.isHidden = scrollContentStack.arrangedSubviews.isEmpty
        updateScrollHeight(forWidth: bounds.width)
        setNeedsLayout()
    }

    private func syncLiveInputsInPlace() {
        if let note = asks.note, let given = note.field {
            textViews[field(.note)]?.sync(given: given)
        }
        if let reply = asks.replying {
            textViews[field(.reply)]?.sync(given: reply.field)
        }
        if case .form(_, _, let asked) = card.body {
            for (index, pair) in zip(asked, asks.form).enumerated() {
                let (askedField, view) = pair
                if case .text(let given) = view.entry {
                    textFields[field(.form(UInt32(index)))]?.sync(given: given)
                }
                if let errLabel = formProblemLabels[askedField.name] {
                    if let problem = view.problem, problem != .required {
                        errLabel.text = ChatWords.fieldProblem(problem)
                        errLabel.isHidden = false
                    } else {
                        errLabel.isHidden = true
                    }
                }
            }
        }
        if case .question(let questions) = card.body, let offers = asks.questions, !offers.reviewing {
            let step = Int(offers.step)
            if questions.indices.contains(step), offers.each.indices.contains(step) {
                let item = offers.each[step]
                if let given = item.other {
                    textFields[field(.other(UInt32(step)))]?.sync(given: given)
                }
                if let given = item.note {
                    textViews[field(.questionNote(UInt32(step)))]?.sync(given: given)
                }
                for (pair, pick) in zip(questionOptionRows, item.options) {
                    pair.row.setSelected(pick.picked)
                    pair.button.isEnabled = pick.pick.ready != nil
                    pair.button.accessibilityValue = pick.picked ? "selected" : nil
                    let pickOffer = pick.pick
                    pair.button.onTap = { [weak self] in self?.phone.press(pickOffer) }
                }
            }
        }
    }

    private func replaceChildren(of container: UIView, with child: UIView) {
        clearChildren(of: container)
        container.addPinnedSubview(child)
    }

    private func clearChildren(of container: UIView) {
        for subview in container.subviews { subview.removeFromSuperview() }
    }

    // MARK: - Head & State Line

    private func makeHead() -> UIView {
        let mark = AskMarkView(glyph: AskMarkView.glyph(card.body), design: design)
        let title = AmuxLabel(ChatWords.headline(card), role: .bodyEmphasis, ink: design.ink, lines: 0, design: design)
        title.setContentHuggingPriority(.defaultLow, for: .horizontal)

        var items: [UIView] = [mark, title]
        if let position = ChatWords.position(card) {
            let posLabel = AmuxLabel(position, role: .monoSmall, ink: design.inkMuted, lines: 1, design: design)
            posLabel.setContentHuggingPriority(.required, for: .horizontal)
            posLabel.setContentCompressionResistancePriority(.required, for: .horizontal)
            items.append(posLabel)
        }

        let ellipsis = AmuxIconView(.ellipsis, size: 17, tint: design.inkMuted.uiColor)
        let circle = UIView()
        circle.translatesAutoresizingMaskIntoConstraints = false
        circle.constrainSize(width: 28, height: 28)
        circle.layer.cornerRadius = 14
        circle.layer.borderWidth = 1
        circle.layer.borderColor = design.hairline.uiColor.resolvedColor(with: traitCollection).cgColor
        circle.addSubview(ellipsis)
        ellipsis.center(in: circle)

        let moreButton = AmuxMenuButton(
            identifier: "ask.more",
            label: String(localized: "More"),
            design: design,
            content: circle
        )
        moreButton.constrainSize(width: 28, height: 28)
        let stopOffer = stop
        let chatId = chat
        moreButton.setItems([
            AmuxMenuItem(
                title: String(localized: "Interrupt"),
                image: AmuxIcon.circleStop.uiImage(size: 18),
                destructive: true
            ) { [weak self] in
                guard let self else { return }
                if stopOffer.ready != nil {
                    self.phone.press(stopOffer)
                } else {
                    self.phone.act(.composer(chatId, .stop))
                }
            },
        ])
        items.append(moreButton)

        return HStackView(spacing: 10, alignment: .center, arrangedSubviews: items)
    }

    private func makeStateLine() -> UIView? {
        switch card.state {
        case .rejected(let reason):
            let why = ChatWords.refusal(reason)
            let label = AmuxLabel(
                String(localized: "Not sent · \(why)"), role: .detail, ink: design.accent, lines: 0, design: design)
            label.isAccessibilityElement = true
            label.accessibilityIdentifier = "ask.rejected"
            label.accessibilityLabel = why
            return label

        case .notConfirmed:
            let detail = AmuxLabel(
                String(localized: "Your answer was not confirmed. The connection dropped before the agent replied."),
                role: .detail, ink: design.inkMuted, lines: 0, design: design)
            let resendBtn = makeChoiceButton(
                String(localized: "Resend"), kind: .primary, id: "ask.resend",
                enabled: asks.resend.ready != nil
            ) { [weak self] in
                guard let self else { return }
                self.phone.press(self.asks.resend)
            }
            let discardBtn = makeChoiceButton(
                String(localized: "Discard"), kind: .outline, id: "ask.discard",
                enabled: asks.discard.ready != nil
            ) { [weak self] in
                guard let self else { return }
                self.phone.press(self.asks.discard)
            }
            return VStackView(spacing: 12, arrangedSubviews: [detail, ButtonPairView([resendBtn, discardBtn])])

        case .dismissed:
            return AmuxLabel(
                String(localized: "The agent exited with this open. Resume it to carry on."),
                role: .detail, ink: design.inkMuted, lines: 0, design: design)

        case .open, .sending:
            return nil
        }
    }

    // MARK: - Standard (non-question) Body & Footer

    private func buildStandardContent() {
        appendSubject()
        if asks.mode == .replyInstead, let replying = asks.replying {
            scrollContentStack.addArrangedSubview(makeReplyStep(given: replying.field))
        } else if asks.mode == .denyNote, let note = asks.note {
            scrollContentStack.addArrangedSubview(makeNoteStep(note))
        } else {
            appendChoiceRows()
            if asks.reply.shown {
                let replyOffer = asks.reply
                scrollContentStack.addArrangedSubview(makeLinkButton(
                    String(localized: "Reply instead"), id: "ask.reply", value: ""
                ) { [weak self] in
                    self?.phone.press(replyOffer)
                })
            }
        }
    }

    private func buildStandardFooter() -> UIView? {
        if asks.mode == .replyInstead, let replying = asks.replying {
            let sendOffer = replying.send
            return makeChoiceButton(
                String(localized: "Send reply"), kind: .primary, id: "ask.reply.send",
                enabled: sendOffer.ready != nil
            ) { [weak self] in
                self?.phone.press(sendOffer)
            }
        } else if asks.mode == .denyNote, let note = asks.note {
            return makeNoteButtons(note)
        } else {
            return makeChoiceButtons()
        }
    }

    private func appendSubject() {
        switch card.body {
        case .command(let command, let cwd, let reason, let description):
            scrollContentStack.addArrangedSubview(SubjectBoxView(text: command, lines: 0, design: design))
            let purpose = [
                description.isEmpty ? reason : description,
                cwd.isEmpty ? "" : String(localized: "in \(cwd)"),
            ].filter { !$0.isEmpty }.joined(separator: " · ")
            if !purpose.isEmpty { scrollContentStack.addArrangedSubview(makeWhy(purpose)) }

        case .edit(let path, _, let added, let removed, let patch, _, let reason, _):
            scrollContentStack.addArrangedSubview(SubjectBoxView(
                text: path, lines: 2, counts: (added, removed), truncation: .byTruncatingMiddle, design: design))
            let rows = DiffPreview.count(patch)
            if rows > 0 {
                scrollContentStack.addArrangedSubview(
                    DiffPreview(path: path, patch: patch, whole: wholeDiff, design: design))
            }
            if rows > DiffPreview.lines {
                scrollContentStack.addArrangedSubview(makeLinkButton(
                    wholeDiff ? String(localized: "Show less") : String(localized: "Show the whole diff"),
                    id: "ask.diff",
                    value: wholeDiff ? "open" : "folded"
                ) { [weak self] in
                    guard let self else { return }
                    self.wholeDiff.toggle()
                    self.rebuild()
                })
            }
            if !reason.isEmpty { scrollContentStack.addArrangedSubview(makeWhy(reason)) }

        case .tool(_, _, let arguments):
            if !arguments.isEmpty {
                scrollContentStack.addArrangedSubview(SubjectBoxView(text: arguments, lines: 8, design: design))
            }

        case .question, .plan:
            break

        case .form(_, let message, _):
            if !message.isEmpty { scrollContentStack.addArrangedSubview(makeWhy(message)) }

        case .link(_, let message, let url, let localPage):
            if !message.isEmpty { scrollContentStack.addArrangedSubview(makeWhy(message)) }
            scrollContentStack.addArrangedSubview(SubjectBoxView(text: url, lines: 2, design: design))
            if let device = asks.link?.onlyOn {
                scrollContentStack.addArrangedSubview(makeWhy(
                    String(localized: "This page is on \(device). Open the link in a browser there.")))
            } else if localPage {
                scrollContentStack.addArrangedSubview(makeWhy(
                    String(localized: "This page is on the agent’s device. Open the link in a browser there.")))
            }

        case .access(let reason, let read, let write, let network, let hosts):
            if !reason.isEmpty { scrollContentStack.addArrangedSubview(makeWhy(reason)) }
            let box = UIView()
            box.translatesAutoresizingMaskIntoConstraints = false
            box.backgroundColor = design.sunken.uiColor
            box.layer.cornerRadius = design.metrics.controlRadius
            box.layer.cornerCurve = .continuous
            let factsStack = VStackView(spacing: 0)
            for path in write { factsStack.addArrangedSubview(makeFact(String(localized: "Write to"), path)) }
            for path in read { factsStack.addArrangedSubview(makeFact(String(localized: "Read"), path)) }
            if network {
                factsStack.addArrangedSubview(makeFact(
                    String(localized: "Network access"),
                    hosts.isEmpty ? String(localized: "Any host") : hosts.joined(separator: ", ")))
            }
            box.addPinnedSubview(factsStack, insets: UIEdgeInsets(top: 0, left: 14, bottom: 0, right: 14))
            scrollContentStack.addArrangedSubview(box)

        case .unknown:
            scrollContentStack.addArrangedSubview(makeWhy(
                String(localized: "The agent is asking something this version of amux can’t read. Interrupt the turn to move on.")))
        }
    }

    private func makeWhy(_ text: String) -> UIView {
        let tv = UITextView()
        tv.translatesAutoresizingMaskIntoConstraints = false
        tv.isEditable = false
        tv.isSelectable = true
        tv.isScrollEnabled = false
        tv.backgroundColor = .clear
        tv.textContainerInset = .zero
        tv.textContainer.lineFragmentPadding = 0
        tv.font = design.uiFont(.detail, traits: traitCollection)
        tv.textColor = design.inkMuted.uiColor
        tv.text = text
        return tv
    }

    private func makeFact(_ label: String, _ value: String) -> UIView {
        let lhs = AmuxLabel(label, role: .body, ink: design.ink, design: design)
        lhs.setContentCompressionResistancePriority(.required, for: .horizontal)
        let rhs = AmuxLabel(value, role: .monoSmall, ink: design.inkMuted, lines: 2, alignment: .right, design: design)
        return HStackView(
            spacing: 8,
            alignment: .firstBaseline,
            insets: UIEdgeInsets(top: 11, left: 0, bottom: 11, right: 0),
            arrangedSubviews: [lhs, UIView(), rhs]
        )
    }

    private func makeLinkButton(
        _ title: String, id: String, value: String? = nil, action: @escaping @MainActor () -> Void
    ) -> UIView {
        let label = AmuxLabel(title, role: .bodyEmphasis, ink: design.ink, design: design)
        let chev = AmuxIconView(.chevronRight, size: 14, tint: design.inkMuted.uiColor)
        let row = HStackView(spacing: 5, alignment: .center, arrangedSubviews: [label, chev])
        let btn = AmuxButton(identifier: id, label: title, style: .control, design: design, content: row)
        btn.accessibilityValue = value
        btn.onTap = action
        let holder = HStackView(spacing: 0, alignment: .center, arrangedSubviews: [btn, UIView()])
        return holder
    }

    private func appendChoiceRows() {
        switch card.body {
        case .plan:
            appendPlanRows()
        case .access:
            appendAccessRows()
        case .form(_, _, let asked):
            for (index, pair) in zip(asked, asks.form).enumerated() {
                scrollContentStack.addArrangedSubview(
                    makeFormFieldRow(field: pair.0, view: pair.1, fieldId: field(.form(UInt32(index)))))
            }
        case .command, .edit, .tool:
            if !asks.others.isEmpty {
                let rows = VStackView(spacing: 8)
                for other in asks.others {
                    let idx = choiceIndex(other.outcome)
                    let rowInfo = ChatWords.scopeRow(choice(other.outcome))
                    let pressOffer = other.press
                    rows.addArrangedSubview(ChoiceRowView(
                        title: rowInfo.title,
                        detail: rowInfo.detail,
                        id: "ask.choice.\(idx)",
                        enabled: pressOffer.ready != nil,
                        design: design
                    ) { [weak self] in
                        self?.phone.press(pressOffer)
                    })
                }
                scrollContentStack.addArrangedSubview(rows)
            }
        case .question, .link, .unknown:
            break
        }
    }

    private func appendPlanRows() {
        if let sw = asks.switch {
            let title = ChatWords.planSwitch(choice(sw.with))
            let titleLabel = AmuxLabel(title, role: .body, ink: design.ink, lines: 0, design: design)
            let subLabel = AmuxLabel(
                String(localized: "As the work starts"), role: .monoSmall, ink: design.inkMuted, lines: 0, design: design)
            let textStack = VStackView(spacing: 1, alignment: .leading, arrangedSubviews: [titleLabel, subLabel])
            let toggle = UISwitch()
            toggle.isOn = sw.on
            toggle.onTintColor = design.accent.uiColor
            toggle.isEnabled = sw.turn.ready != nil
            toggle.accessibilityIdentifier = "ask.plan.auto"
            toggle.accessibilityLabel = String(localized: "\(title), As the work starts")
            toggle.accessibilityValue = sw.on ? "on" : "off"
            let turnOffer = sw.turn
            toggle.addAction(UIAction { [weak self] _ in
                self?.phone.press(turnOffer)
            }, for: .valueChanged)
            let row = HStackView(spacing: 10, alignment: .center, arrangedSubviews: [textStack, toggle])
            scrollContentStack.addArrangedSubview(row)
        } else if let main = asks.main, case .approvePlan(let mode, let name) = main.outcome,
                  !mode.isEmpty || !name.isEmpty
        {
            let caption = ChatWords.planSwitches(choice(main.outcome))
            let label = AmuxLabel(caption, role: .detail, ink: design.inkMuted, lines: 1, design: design)
            label.isAccessibilityElement = true
            label.accessibilityIdentifier = "ask.plan.switches"
            label.accessibilityLabel = caption
            scrollContentStack.addArrangedSubview(label)
        }
    }

    private func appendAccessRows() {
        if let sw = asks.switch {
            let segmented = UISegmentedControl(items: [
                String(localized: "This turn"),
                String(localized: "This session"),
            ])
            segmented.selectedSegmentIndex = sw.on ? 1 : 0
            segmented.isEnabled = sw.turn.ready != nil
            segmented.accessibilityIdentifier = "ask.grant.length"
            segmented.accessibilityLabel = String(localized: "How long")
            segmented.accessibilityValue = sw.on ? "session" : "turn"
            let turnOffer = sw.turn
            let wasOn = sw.on
            segmented.addAction(UIAction { [weak self, weak segmented] _ in
                guard let self, let segmented else { return }
                let nowOn = segmented.selectedSegmentIndex == 1
                if nowOn != wasOn {
                    self.phone.press(turnOffer)
                }
            }, for: .valueChanged)
            scrollContentStack.addArrangedSubview(segmented)
        }
    }

    private func makeFormFieldRow(field: FormField, view: FormFieldView, fieldId: FieldId) -> UIView {
        let labelText = field.required ? "\(field.title) *" : field.title
        let optionNames: [String] = switch field.kind {
        case .choice(let options), .many(let options, _, _): options
        case .text, .number, .toggle: []
        }

        let stack = VStackView(spacing: 4)
        switch view.entry {
        case .toggle(let on, let turn):
            let lbl = AmuxLabel(field.title, role: .body, ink: design.ink, design: design)
            let toggle = UISwitch()
            toggle.isOn = on
            toggle.onTintColor = design.accent.uiColor
            toggle.isEnabled = turn.ready != nil
            toggle.accessibilityIdentifier = "ask.field.\(field.name)"
            toggle.accessibilityLabel = field.title
            toggle.accessibilityValue = on ? "true" : "false"
            toggle.addAction(UIAction { [weak self] _ in
                self?.phone.press(turn)
            }, for: .valueChanged)
            stack.addArrangedSubview(HStackView(spacing: 10, alignment: .center, arrangedSubviews: [lbl, toggle]))

        case .oneOf(let options, let none):
            let chosen = options.firstIndex(where: \.picked)
            let reading = chosen.flatMap { optionNames.indices.contains($0) ? optionNames[$0] : nil } ?? ""
            let lbl = AmuxLabel(labelText, role: .body, ink: design.ink, design: design)
            let menuLabel = AmuxLabel(
                reading.isEmpty ? String(localized: "Choose") : reading,
                role: .body, ink: design.ink, lines: 1, design: design)
            let chev = AmuxIconView(.chevronDown, size: 13, tint: design.inkMuted.uiColor)
            let triggerContent = HStackView(spacing: 4, alignment: .center, arrangedSubviews: [menuLabel, chev])
            let menuBtn = AmuxMenuButton(
                identifier: "ask.field.\(field.name)",
                label: field.title,
                design: design,
                content: triggerContent
            )
            menuBtn.accessibilityValue = reading
            var items: [AmuxMenuItem] = [
                AmuxMenuItem(title: String(localized: "Choose"), selected: chosen == nil) { [weak self] in
                    self?.phone.press(none)
                },
            ]
            for (idx, name) in optionNames.enumerated() where options.indices.contains(idx) {
                let pickOffer = options[idx].pick
                items.append(AmuxMenuItem(title: name, selected: chosen == idx) { [weak self] in
                    self?.phone.press(pickOffer)
                })
            }
            menuBtn.setItems(items)
            stack.addArrangedSubview(HStackView(spacing: 8, alignment: .center, arrangedSubviews: [lbl, UIView(), menuBtn]))

        case .anyOf(let options):
            let reading = zip(optionNames, options).compactMap { $1.picked ? $0 : nil }.joined(separator: "\n")
            let group = VStackView(spacing: 4)
            group.addArrangedSubview(AmuxLabel(labelText, role: .detail, ink: design.inkMuted, design: design))
            for (name, opt) in zip(optionNames, options) {
                let lbl = AmuxLabel(name, role: .body, ink: design.ink, design: design)
                let toggle = UISwitch()
                toggle.isOn = opt.picked
                toggle.onTintColor = design.accent.uiColor
                toggle.isEnabled = opt.pick.ready != nil
                toggle.accessibilityLabel = name
                let pickOffer = opt.pick
                toggle.addAction(UIAction { [weak self] _ in
                    self?.phone.press(pickOffer)
                }, for: .valueChanged)
                group.addArrangedSubview(HStackView(spacing: 10, alignment: .center, arrangedSubviews: [lbl, toggle]))
            }
            group.setAmuxReport("ask.field.\(field.name)", value: reading)
            stack.addArrangedSubview(group)

        case .text(let given):
            stack.addArrangedSubview(AmuxLabel(labelText, role: .detail, ink: design.inkMuted, design: design))
            let tf = cachedTextField(
                for: fieldId,
                placeholder: field.title,
                identifier: "ask.field.\(field.name)",
                secure: false,
                keyboard: field.kind.isNumber ? .numbersAndPunctuation : .default,
                borderColor: design.hairline.uiColor
            )
            tf.sync(given: given)
            stack.addArrangedSubview(tf)
        }

        let errLabel = AmuxLabel("", role: .detail, ink: design.accent, lines: 0, design: design)
        errLabel.isAccessibilityElement = true
        errLabel.accessibilityIdentifier = "ask.field.\(field.name).problem"
        if let problem = view.problem, problem != .required {
            errLabel.text = ChatWords.fieldProblem(problem)
            errLabel.isHidden = false
        } else {
            errLabel.isHidden = true
        }
        formProblemLabels[field.name] = errLabel
        stack.addArrangedSubview(errLabel)
        return stack
    }

    private func makeChoiceButtons() -> UIView? {
        switch card.body {
        case .question:
            return nil
        case .plan:
            var buttons: [UIView] = []
            if let main = asks.main {
                let offer = main.press
                buttons.append(makeChoiceButton(
                    String(localized: "Approve"), kind: .primary, id: "ask.approve",
                    enabled: offer.ready != nil
                ) { [weak self] in self?.phone.press(offer) })
            }
            if asks.refuse.shown {
                let offer = asks.refuse
                buttons.append(makeChoiceButton(
                    String(localized: "Send back…"), kind: .outline, id: "ask.deny",
                    enabled: offer.ready != nil
                ) { [weak self] in self?.phone.press(offer) })
            } else {
                for refusal in asks.refusals {
                    let idx = choiceIndex(refusal.outcome)
                    let offer = refusal.press
                    buttons.append(makeChoiceButton(
                        ChatWords.choice(choice(refusal.outcome)), kind: .outline, id: "ask.choice.\(idx)",
                        enabled: offer.ready != nil
                    ) { [weak self] in self?.phone.press(offer) })
                }
            }
            return buttons.isEmpty ? nil : ButtonPairView(buttons)

        case .access:
            var buttons: [UIView] = []
            if let main = asks.main {
                let offer = main.press
                buttons.append(makeChoiceButton(
                    String(localized: "Grant"), kind: .primary, id: "ask.grant",
                    enabled: offer.ready != nil
                ) { [weak self] in self?.phone.press(offer) })
            }
            if asks.refuse.shown {
                let offer = asks.refuse
                buttons.append(makeChoiceButton(
                    String(localized: "Deny…"), kind: .outline, id: "ask.deny",
                    enabled: offer.ready != nil
                ) { [weak self] in self?.phone.press(offer) })
            } else {
                for refusal in asks.refusals {
                    let idx = choiceIndex(refusal.outcome)
                    let offer = refusal.press
                    buttons.append(makeChoiceButton(
                        ChatWords.choice(choice(refusal.outcome)), kind: .outline, id: "ask.choice.\(idx)",
                        enabled: offer.ready != nil
                    ) { [weak self] in self?.phone.press(offer) })
                }
            }
            return buttons.isEmpty ? nil : ButtonPairView(buttons)

        case .form:
            var buttons: [UIView] = []
            if let main = asks.main {
                let offer = main.press
                buttons.append(makeChoiceButton(
                    String(localized: "Submit"), kind: .primary, id: "ask.submit",
                    enabled: offer.ready != nil
                ) { [weak self] in self?.phone.press(offer) })
            }
            for refusal in asks.refusals {
                let idx = choiceIndex(refusal.outcome)
                let offer = refusal.press
                buttons.append(makeChoiceButton(
                    ChatWords.choice(choice(refusal.outcome)), kind: .outline, id: "ask.choice.\(idx)",
                    enabled: offer.ready != nil
                ) { [weak self] in self?.phone.press(offer) })
            }
            return buttons.isEmpty ? nil : ButtonPairView(buttons)

        case .link:
            guard let linkState = asks.link else { return nil }
            let stack = VStackView(spacing: 8)
            if linkState.open.shown, !linkState.opened {
                let openOffer = linkState.open
                stack.addArrangedSubview(makeChoiceButton(
                    String(localized: "Open link"), kind: .primary, id: "ask.open",
                    enabled: openOffer.ready != nil
                ) { [weak self] in self?.phone.press(openOffer) })
            }
            var pair: [UIView] = []
            if let main = asks.main {
                let idx = choiceIndex(main.outcome)
                let offer = main.press
                pair.append(makeChoiceButton(
                    ChatWords.choice(choice(main.outcome)),
                    kind: linkState.opened ? .primary : .outline,
                    id: "ask.choice.\(idx)",
                    enabled: offer.ready != nil
                ) { [weak self] in self?.phone.press(offer) })
            }
            for refusal in asks.refusals {
                let idx = choiceIndex(refusal.outcome)
                let offer = refusal.press
                pair.append(makeChoiceButton(
                    ChatWords.choice(choice(refusal.outcome)), kind: .outline, id: "ask.choice.\(idx)",
                    enabled: offer.ready != nil
                ) { [weak self] in self?.phone.press(offer) })
            }
            if !pair.isEmpty { stack.addArrangedSubview(ButtonPairView(pair)) }
            return stack

        case .unknown:
            let stopOffer = stop
            return makeChoiceButton(
                String(localized: "Interrupt"), kind: .outline, id: "ask.stop",
                enabled: stopOffer.ready != nil
            ) { [weak self] in self?.phone.press(stopOffer) }

        case .command, .edit, .tool:
            var buttons: [UIView] = []
            if let main = asks.main {
                let idx = choiceIndex(main.outcome)
                let offer = main.press
                buttons.append(makeChoiceButton(
                    ChatWords.button(choice(main.outcome)), kind: .primary, id: "ask.choice.\(idx)",
                    enabled: offer.ready != nil
                ) { [weak self] in self?.phone.press(offer) })
            }
            if asks.refuse.shown {
                let offer = asks.refuse
                buttons.append(makeChoiceButton(
                    String(localized: "Deny…"), kind: .outline, id: "ask.deny",
                    enabled: offer.ready != nil
                ) { [weak self] in self?.phone.press(offer) })
            } else if let deny = asks.refusals.first {
                let c = choice(deny.outcome)
                let idx = choiceIndex(deny.outcome)
                let offer = deny.press
                buttons.append(makeChoiceButton(
                    c.takesNote ? ChatWords.choice(c) : ChatWords.button(c),
                    kind: .outline,
                    id: c.takesNote ? "ask.deny" : "ask.choice.\(idx)",
                    enabled: offer.ready != nil
                ) { [weak self] in self?.phone.press(offer) })
            }
            return buttons.isEmpty ? nil : ButtonPairView(buttons)
        }
    }

    // MARK: - Note & Reply Steps

    private func makeNoteStep(_ note: NoteView) -> UIView {
        let backBtn = makeBackButton(id: "ask.note.back")
        if let given = note.field {
            let prompt = note.required
                ? String(localized: "What should change")
                : String(localized: "Tell it why (optional)")
            let lbl = AmuxLabel(prompt, role: .monoSmall, ink: design.inkMuted, lines: 0, design: design)
            let header = HStackView(spacing: 6, alignment: .firstBaseline, arrangedSubviews: [lbl, UIView(), backBtn])
            let tv = cachedTextView(
                for: field(.note),
                placeholder: "",
                identifier: "ask.note",
                accessibilityLabel: prompt,
                minLines: 2,
                maxLines: 6,
                borderColor: design.ink.uiColor
            )
            tv.sync(given: given)
            return VStackView(spacing: 10, arrangedSubviews: [header, tv])
        } else {
            return HStackView(spacing: 0, alignment: .center, arrangedSubviews: [UIView(), backBtn])
        }
    }

    private func makeNoteButtons(_ note: NoteView) -> UIView {
        let items: [(offer: AnswerOffer, primary: Bool)] =
            [(note.send, true)] + note.others.map { ($0, false) }
        let buttons: [UIView] = items.map { item in
            let idx = choiceIndex(item.offer.outcome)
            let base = choice(item.offer.outcome)
            let plain = AmuxValues.Choice(
                outcome: base.outcome, primary: base.primary, takesNote: false, refuses: base.refuses)
            let offer = item.offer.press
            return makeChoiceButton(
                ChatWords.choice(plain),
                kind: item.primary ? .primary : .outline,
                id: "ask.choice.\(idx)",
                enabled: offer.ready != nil
            ) { [weak self] in self?.phone.press(offer) }
        }
        return ButtonPairView(buttons)
    }

    private func makeReplyStep(given: Given) -> UIView {
        let lbl = AmuxLabel(
            String(localized: "Reply in your own words"), role: .monoSmall, ink: design.inkMuted, design: design)
        let backBtn = makeBackButton(id: "ask.reply.back")
        let header = HStackView(spacing: 6, alignment: .firstBaseline, arrangedSubviews: [lbl, UIView(), backBtn])
        let tv = cachedTextView(
            for: field(.reply),
            placeholder: "",
            identifier: "ask.reply.text",
            accessibilityLabel: String(localized: "Reply in your own words"),
            minLines: 2,
            maxLines: 6,
            borderColor: design.ink.uiColor
        )
        tv.sync(given: given)
        return VStackView(spacing: 10, arrangedSubviews: [header, tv])
    }

    private func makeBackButton(id: String) -> UIView {
        let label = AmuxLabel(String(localized: "Back"), role: .detail, ink: design.inkMuted, design: design)
        let btn = AmuxButton(
            identifier: id, label: String(localized: "Back"), style: .control, design: design, content: label)
        let backOffer = asks.back
        btn.onTap = { [weak self] in self?.phone.press(backOffer) }
        return btn
    }

    // MARK: - Questions

    private func buildQuestionContent(questions: [QuestionView], offers: QuestionsView) {
        let step = Int(offers.step)
        let reviewing = offers.reviewing
        if asks.mode == .replyInstead, let reply = asks.replying {
            scrollContentStack.addArrangedSubview(makeReplyStep(given: reply.field))
            return
        }
        if questions.count > 1 {
            scrollContentStack.addArrangedSubview(makeStepChips(questions: questions, offers: offers))
        }
        if reviewing {
            scrollContentStack.addArrangedSubview(makeQuestionReview(questions: questions, offers: offers))
        } else if questions.indices.contains(step), offers.each.indices.contains(step) {
            appendQuestionStep(questions[step], offers: offers.each[step], at: step)
        }
    }

    private func buildQuestionFooter(questions: [QuestionView], offers: QuestionsView) -> UIView? {
        if asks.mode == .replyInstead, let reply = asks.replying {
            let sendOffer = reply.send
            return makeChoiceButton(
                String(localized: "Send reply"), kind: .primary, id: "ask.reply.send",
                enabled: sendOffer.ready != nil
            ) { [weak self] in self?.phone.press(sendOffer) }
        }
        let stack = VStackView(spacing: 8)
        let step = Int(offers.step)
        if offers.reviewing {
            let sendOffer = offers.send
            stack.addArrangedSubview(makeChoiceButton(
                String(localized: "Send answers"), kind: .primary, id: "ask.send",
                enabled: sendOffer.ready != nil
            ) { [weak self] in self?.phone.press(sendOffer) })
        } else if questions.indices.contains(step), offers.each.indices.contains(step) {
            let question = questions[step]
            let itemOffers = offers.each[step]
            let typing = itemOffers.other != nil
            let count = itemOffers.options.filter(\.picked).count
            let last = questions.count == 1
            var pair: [UIView] = []
            let skipOffer = itemOffers.skip
            pair.append(makeChoiceButton(
                String(localized: "Skip"), kind: .outline, id: "ask.skip",
                enabled: skipOffer.ready != nil
            ) { [weak self] in self?.phone.press(skipOffer) })
            if !offers.pickingAnswers || typing {
                let nextTitle = question.multiSelect && count > 0
                    ? (last ? String(localized: "Send · \(count) selected") : String(localized: "Next · \(count) selected"))
                    : (last ? String(localized: "Send") : String(localized: "Next"))
                let nextOffer = itemOffers.next
                pair.append(makeChoiceButton(
                    nextTitle, kind: .primary, id: "ask.next", enabled: nextOffer.ready != nil
                ) { [weak self] in self?.phone.press(nextOffer) })
            }
            stack.addArrangedSubview(ButtonPairView(pair))
        }
        if asks.reply.shown {
            let replyOffer = asks.reply
            stack.addArrangedSubview(makeLinkButton(
                String(localized: "Reply instead"), id: "ask.reply"
            ) { [weak self] in self?.phone.press(replyOffer) })
        }
        return stack.arrangedSubviews.isEmpty ? nil : stack
    }

    private func stepState(_ offers: QuestionsView, index: Int) -> String {
        guard offers.each.indices.contains(index) else { return "open" }
        switch offers.each[index].summary {
        case .unanswered: return "open"
        case .skipped: return "skipped"
        case .answered, .secretAnswered: return "answered"
        }
    }

    private func isDecided(_ summary: QuestionAnswerSummary) -> Bool {
        if case .unanswered = summary { return false }
        return true
    }

    private func makeStepChips(questions: [QuestionView], offers: QuestionsView) -> UIView {
        let hScroll = UIScrollView()
        hScroll.translatesAutoresizingMaskIntoConstraints = false
        hScroll.showsHorizontalScrollIndicator = false
        hScroll.alwaysBounceVertical = false
        hScroll.constrainSize(height: 44)
        let row = HStackView(spacing: 6, alignment: .center)
        hScroll.addSubview(row)
        NSLayoutConstraint.activate([
            row.topAnchor.constraint(equalTo: hScroll.contentLayoutGuide.topAnchor),
            row.bottomAnchor.constraint(equalTo: hScroll.contentLayoutGuide.bottomAnchor),
            row.leadingAnchor.constraint(equalTo: hScroll.contentLayoutGuide.leadingAnchor),
            row.trailingAnchor.constraint(equalTo: hScroll.contentLayoutGuide.trailingAnchor),
            row.heightAnchor.constraint(equalTo: hScroll.frameLayoutGuide.heightAnchor),
        ])
        let step = Int(offers.step)
        let reviewing = offers.reviewing
        for (index, pair) in zip(questions, offers.each).enumerated() {
            let title = pair.0.header.isEmpty ? String(localized: "Question \(index + 1)") : pair.0.header
            let goOffer = pair.1.go
            let chip = makeStepChip(
                title: title,
                current: !reviewing && index == step,
                done: isDecided(pair.1.summary),
                id: "ask.step.\(index)",
                value: stepState(offers, index: index)
            ) { [weak self] in self?.phone.press(goOffer) }
            row.addArrangedSubview(chip)
        }
        if offers.review.shown {
            let reviewOffer = offers.review
            row.addArrangedSubview(makeStepChip(
                title: String(localized: "Review"),
                current: reviewing,
                done: false,
                id: "ask.step.review",
                value: nil
            ) { [weak self] in self?.phone.press(reviewOffer) })
        }
        return hScroll
    }

    private func makeStepChip(
        title: String, current: Bool, done: Bool, id: String, value: String?,
        action: @escaping @MainActor () -> Void
    ) -> UIView {
        let fg: Ramp = current ? design.ground : (done ? design.ink : design.inkMuted)
        var parts: [UIView] = []
        if done && !current {
            parts.append(AmuxIconView(.check, size: 13, tint: fg.uiColor))
        }
        let lbl = AmuxLabel(title, role: .caption, ink: fg, weight: .medium, lines: 1, design: design)
        parts.append(lbl)
        let inner = HStackView(
            spacing: 5, alignment: .center,
            insets: UIEdgeInsets(top: 0, left: 11, bottom: 0, right: 11),
            arrangedSubviews: parts
        )
        let pill = UIView()
        pill.translatesAutoresizingMaskIntoConstraints = false
        pill.constrainSize(height: 30)
        pill.layer.cornerRadius = 15
        pill.layer.cornerCurve = .continuous
        if current {
            pill.backgroundColor = design.ink.uiColor
        } else {
            pill.backgroundColor = .clear
            pill.layer.borderWidth = 1
            pill.layer.borderColor = design.hairline.uiColor.resolvedColor(with: traitCollection).cgColor
        }
        pill.addPinnedSubview(inner)
        let btn = AmuxButton(identifier: id, label: title, style: .control, design: design, content: pill)
        btn.accessibilityValue = value
        btn.onTap = action
        return btn
    }

    private func previewed(_ question: QuestionView, offers: QuestionOffers) -> Int? {
        if let chosen = offers.preview.map(Int.init),
           question.options.indices.contains(chosen),
           !question.options[chosen].preview.isEmpty
        {
            return chosen
        }
        return question.options.firstIndex { !$0.preview.isEmpty }
    }

    private func appendQuestionStep(_ question: QuestionView, offers: QuestionOffers, at index: Int) {
        let qText = UITextView()
        qText.translatesAutoresizingMaskIntoConstraints = false
        qText.isEditable = false
        qText.isSelectable = true
        qText.isScrollEnabled = false
        qText.backgroundColor = .clear
        qText.textContainerInset = .zero
        qText.textContainer.lineFragmentPadding = 0
        qText.attributedText = design.inlineAttributed(question.questionRuns, .body, traits: traitCollection)
        qText.accessibilityIdentifier = "ask.question"
        qText.accessibilityLabel = ProseText.plain(question.questionRuns)
        scrollContentStack.addArrangedSubview(qText)

        if let shown = previewed(question, offers: offers) {
            let option = question.options[shown]
            let headerLbl = UILabel()
            headerLbl.translatesAutoresizingMaskIntoConstraints = false
            headerLbl.numberOfLines = 0
            headerLbl.attributedText = design.inlineAttributed(
                option.labelRuns, .caption, traits: traitCollection, muted: true)
            let codeLbl = AmuxLabel(option.preview, role: .monoSmall, ink: design.ink, lines: 0, design: design)
            let well = UIView()
            well.translatesAutoresizingMaskIntoConstraints = false
            well.backgroundColor = design.sunken.uiColor
            well.layer.cornerRadius = design.metrics.controlRadius
            well.layer.cornerCurve = .continuous
            well.addPinnedSubview(codeLbl, inset: 10)
            let previewStack = VStackView(spacing: 4, arrangedSubviews: [headerLbl, well])
            previewStack.setAmuxReport("ask.preview", label: ProseText.plain(option.labelRuns))
            scrollContentStack.addArrangedSubview(previewStack)
        }

        let optionsStack = VStackView(spacing: 6)
        for (position, pair) in zip(question.options, offers.options).enumerated() {
            let option = pair.0
            let pick = pair.1
            let row = OptionRowView(
                label: option.labelRuns,
                detail: option.description != option.label ? option.descriptionRuns : [],
                recommended: option.recommended,
                multi: question.multiSelect,
                selected: pick.picked,
                quiet: false,
                design: design
            )
            let btn = AmuxButton(
                identifier: "ask.option.\(position)",
                label: ProseText.plain(option.labelRuns),
                style: .control,
                design: design,
                content: row
            )
            btn.isEnabled = pick.pick.ready != nil
            btn.accessibilityValue = pick.picked ? "selected" : nil
            let pickOffer = pick.pick
            btn.onTap = { [weak self] in self?.phone.press(pickOffer) }
            questionOptionRows.append((btn, row))
            optionsStack.addArrangedSubview(btn)
        }

        if question.allowOther {
            if let given = offers.other {
                let tf = cachedTextField(
                    for: field(.other(UInt32(index))),
                    placeholder: String(localized: "Something else"),
                    identifier: "ask.other",
                    secure: question.secret,
                    keyboard: .default,
                    borderColor: design.ink.uiColor
                )
                tf.sync(given: given)
                optionsStack.addArrangedSubview(tf)
            } else if offers.somethingElse.shown {
                let row = OptionRowView(
                    label: [InlineRun(String(localized: "Something else…"))],
                    detail: [],
                    recommended: false,
                    multi: question.multiSelect,
                    selected: false,
                    quiet: true,
                    design: design
                )
                let btn = AmuxButton(
                    identifier: "ask.option.other",
                    label: String(localized: "Something else…"),
                    style: .control,
                    design: design,
                    content: row
                )
                btn.isEnabled = offers.somethingElse.ready != nil
                let offer = offers.somethingElse
                btn.onTap = { [weak self] in self?.phone.press(offer) }
                optionsStack.addArrangedSubview(btn)
            }
        }
        scrollContentStack.addArrangedSubview(optionsStack)

        if let given = offers.note {
            let tv = cachedTextView(
                for: field(.questionNote(UInt32(index))),
                placeholder: String(localized: "A note on this answer"),
                identifier: "ask.note.\(index)",
                accessibilityLabel: String(localized: "A note on this answer"),
                minLines: 1,
                maxLines: 4,
                borderColor: design.hairline.uiColor
            )
            tv.sync(given: given)
            scrollContentStack.addArrangedSubview(tv)
        } else if offers.addNote.shown {
            let addNoteOffer = offers.addNote
            let btn = makeLinkButton(
                String(localized: "Add a note"), id: "ask.addNote.\(index)"
            ) { [weak self] in self?.phone.press(addNoteOffer) }
            scrollContentStack.addArrangedSubview(btn)
        }
    }

    private func makeQuestionReview(questions: [QuestionView], offers: QuestionsView) -> UIView {
        let stack = VStackView(spacing: 12)
        for (index, pair) in zip(questions, offers.each).enumerated() {
            let question = pair.0
            let item = pair.1
            let decided = isDecided(item.summary)

            let qRuns = question.header.isEmpty
                ? question.questionRuns
                : question.headerRuns + [InlineRun(" · ")] + question.questionRuns
            let qLbl = UILabel()
            qLbl.translatesAutoresizingMaskIntoConstraints = false
            qLbl.numberOfLines = 2
            qLbl.attributedText = design.inlineAttributed(qRuns, .detail, traits: traitCollection, muted: true)

            let summary = summaryWords(item.summary, question: question, item: item)
            let aLbl = AmuxLabel(summary, role: .body, ink: decided ? design.ink : design.accent, lines: 0, design: design)

            var lines: [UIView] = [qLbl, aLbl]
            let note = (item.note?.words.text ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
            if !note.isEmpty {
                lines.append(AmuxLabel(
                    String(localized: "Note: \(note)"), role: .detail, ink: design.inkMuted, lines: 2, design: design))
            }
            let content = VStackView(spacing: 2, alignment: .leading, arrangedSubviews: lines)
            let btn = AmuxButton(
                identifier: "ask.review.\(index)",
                label: "\(ProseText.plain(qRuns)), \(summary)",
                style: .control,
                design: design,
                content: content
            )
            btn.accessibilityValue = stepState(offers, index: index)
            let goOffer = item.go
            btn.onTap = { [weak self] in self?.phone.press(goOffer) }
            stack.addArrangedSubview(btn)
        }
        return stack
    }

    private func summaryWords(
        _ summary: QuestionAnswerSummary, question: QuestionView, item: QuestionOffers
    ) -> String {
        switch summary {
        case .unanswered:
            return String(localized: "Not answered")
        case .skipped:
            return String(localized: "Skipped")
        case .secretAnswered:
            return String(localized: "answered (hidden)")
        case .answered(let labels, let other):
            var parts = zip(question.options, item.options).compactMap { option, pick -> String? in
                pick.picked ? ProseText.plain(option.labelRuns) : nil
            }
            if parts.isEmpty { parts = labels }
            if let other, !other.isEmpty { parts.append("“\(other)”") }
            return parts.joined(separator: ", ")
        }
    }

    // MARK: - Controls & Cached Fields

    private func makeChoiceButton(
        _ title: String, kind: ActionKind, id: String, enabled: Bool,
        action: @escaping @MainActor () -> Void
    ) -> ActionButton {
        let btn = ActionButton(title, kind: kind, fill: true, identifier: id, design: design, action: action)
        btn.setEnabled(enabled)
        return btn
    }

    private func cachedTextField(
        for id: FieldId,
        placeholder: String,
        identifier: String,
        secure: Bool,
        keyboard: UIKeyboardType,
        borderColor: UIColor
    ) -> SyncedTextField {
        if let existing = textFields[id] {
            existing.configure(
                placeholder: placeholder, identifier: identifier, secure: secure,
                keyboard: keyboard, borderColor: borderColor)
            return existing
        }
        let created = SyncedTextField(field: id, phone: phone, design: design)
        created.configure(
            placeholder: placeholder, identifier: identifier, secure: secure,
            keyboard: keyboard, borderColor: borderColor)
        textFields[id] = created
        return created
    }

    private func cachedTextView(
        for id: FieldId,
        placeholder: String,
        identifier: String,
        accessibilityLabel: String,
        minLines: Int,
        maxLines: Int,
        borderColor: UIColor
    ) -> SyncedTextView {
        if let existing = textViews[id] {
            existing.configure(
                placeholder: placeholder, identifier: identifier, accessibilityLabel: accessibilityLabel,
                minLines: minLines, maxLines: maxLines, borderColor: borderColor)
            return existing
        }
        let created = SyncedTextView(field: id, phone: phone, design: design)
        created.configure(
            placeholder: placeholder, identifier: identifier, accessibilityLabel: accessibilityLabel,
            minLines: minLines, maxLines: maxLines, borderColor: borderColor)
        created.onHeightChanged = { [weak self] in
            guard let self else { return }
            self.updateScrollHeight(forWidth: self.bounds.width)
            self.setNeedsLayout()
        }
        textViews[id] = created
        return created
    }
}

// MARK: - Supporting Views

private final class AskMarkView: AmuxView {
    init(glyph: AmuxIcon, design: Design = .app) {
        super.init(design: design)
        translatesAutoresizingMaskIntoConstraints = false
        isAccessibilityElement = false
        constrainSize(width: 24, height: 24)
        layer.cornerRadius = 12
        backgroundColor = design.accent.uiColor
        let icon = AmuxIconView(glyph, size: 16, tint: design.onAccent.uiColor)
        addSubview(icon)
        icon.center(in: self)
    }

    static func glyph(_ body: AskBody) -> AmuxIcon {
        switch body {
        case .command, .edit, .tool: .shield
        case .question: .circleHelp
        case .plan: .list
        case .form: .listChecks
        case .link: .link
        case .access: .lock
        case .unknown: .circleAlert
        }
    }
}

private final class SubjectBoxView: AmuxView {
    init(
        text: String,
        lines: Int = 4,
        counts: (added: UInt32, removed: UInt32)? = nil,
        truncation: NSLineBreakMode = .byTruncatingTail,
        design: Design = .app
    ) {
        super.init(design: design)
        translatesAutoresizingMaskIntoConstraints = false
        backgroundColor = design.sunken.uiColor
        layer.cornerRadius = design.metrics.controlRadius
        layer.cornerCurve = .continuous

        let textView: UIView
        if lines == 0 {
            let tv = UITextView()
            tv.translatesAutoresizingMaskIntoConstraints = false
            tv.isEditable = false
            tv.isSelectable = true
            tv.isScrollEnabled = false
            tv.backgroundColor = .clear
            tv.textContainerInset = .zero
            tv.textContainer.lineFragmentPadding = 0
            tv.font = design.uiFont(.mono, traits: traitCollection)
            tv.textColor = design.ink.uiColor
            tv.text = text
            textView = tv
        } else {
            let lbl = AmuxLabel(text, role: .mono, ink: design.ink, lines: lines, design: design)
            lbl.lineBreakMode = truncation
            textView = lbl
        }
        textView.setContentHuggingPriority(.defaultLow, for: .horizontal)

        var items: [UIView] = [textView]
        if let counts {
            let added = AmuxLabel("+\(counts.added)", role: .monoSmall, ink: design.added, lines: 1, design: design)
            let removed = AmuxLabel("−\(counts.removed)", role: .monoSmall, ink: design.removed, lines: 1, design: design)
            let countStack = HStackView(spacing: 5, alignment: .center, arrangedSubviews: [added, removed])
            countStack.setContentHuggingPriority(.required, for: .horizontal)
            countStack.setContentCompressionResistancePriority(.required, for: .horizontal)
            items.append(countStack)
        }
        let row = HStackView(
            spacing: 8,
            alignment: .firstBaseline,
            insets: UIEdgeInsets(top: 11, left: 14, bottom: 11, right: 14),
            arrangedSubviews: items
        )
        addPinnedSubview(row)
        setAmuxReport("ask.subject", label: text)
    }
}

private final class ChoiceRowView: AmuxView {
    private let box = UIView()

    init(
        title: String,
        detail: String?,
        id: String,
        enabled: Bool,
        design: Design = .app,
        action: @escaping @MainActor () -> Void
    ) {
        super.init(design: design)
        translatesAutoresizingMaskIntoConstraints = false

        box.translatesAutoresizingMaskIntoConstraints = false
        box.layer.cornerRadius = design.metrics.controlRadius + 2
        box.layer.cornerCurve = .continuous
        box.layer.borderWidth = 1
        box.constrainMinSize(height: 50)

        let repeatIcon = AmuxIconView(.repeat, size: 17, tint: design.inkMuted.uiColor)
        let iconSlot = UIView()
        iconSlot.translatesAutoresizingMaskIntoConstraints = false
        iconSlot.constrainSize(width: 18)
        iconSlot.addSubview(repeatIcon)
        repeatIcon.center(in: iconSlot)

        var textItems: [UIView] = [AmuxLabel(title, role: .body, ink: design.ink, lines: 0, design: design)]
        if let detail {
            textItems.append(AmuxLabel(detail, role: .monoSmall, ink: design.inkMuted, lines: 0, design: design))
        }
        let textStack = VStackView(spacing: 2, alignment: .leading, arrangedSubviews: textItems)
        let chev = AmuxIconView(.chevronRight, size: 16, tint: design.inkFaint.uiColor)
        let row = HStackView(
            spacing: 12,
            alignment: .center,
            insets: UIEdgeInsets(top: 10, left: 14, bottom: 10, right: 14),
            arrangedSubviews: [iconSlot, textStack, chev]
        )
        box.addPinnedSubview(row)

        let spoken = [title, detail].compactMap { $0 }.joined(separator: ", ")
        let reportLabel = [title, detail].compactMap { $0 }.joined(separator: " ")
        let button = AmuxButton(
            identifier: id, label: spoken, style: .control, design: design, content: box)
        button.isEnabled = enabled
        button.onTap = action
        button.setAmuxReport(id, label: reportLabel, enabled: enabled)
        addPinnedSubview(button)
        applyAppearance()
    }

    override func applyAppearance() {
        super.applyAppearance()
        box.layer.borderColor = design.hairline.uiColor.resolvedColor(with: traitCollection).cgColor
    }
}

private final class OptionRowView: AmuxView {
    private let box = UIView()
    private let checkBox = UIView()
    private let checkIcon: AmuxIconView
    private var selected: Bool
    private let multi: Bool

    init(
        label: [InlineRun],
        detail: [InlineRun],
        recommended: Bool,
        multi: Bool,
        selected: Bool,
        quiet: Bool,
        design: Design = .app
    ) {
        self.selected = selected
        self.multi = multi
        self.checkIcon = AmuxIconView(.check, size: 13, tint: design.raised.uiColor)
        super.init(design: design)
        translatesAutoresizingMaskIntoConstraints = false

        box.translatesAutoresizingMaskIntoConstraints = false
        box.backgroundColor = design.sunken.uiColor
        box.layer.cornerRadius = design.metrics.controlRadius + 1
        box.layer.cornerCurve = .continuous
        box.layer.borderWidth = 1.5
        box.constrainMinSize(height: 48)

        checkBox.translatesAutoresizingMaskIntoConstraints = false
        checkBox.constrainSize(width: 18, height: 18)
        checkBox.layer.cornerRadius = multi ? 5 : 9
        checkBox.layer.cornerCurve = .continuous
        checkBox.addSubview(checkIcon)
        checkIcon.center(in: checkBox)
        applySelectionState()

        let titleLbl = UILabel()
        titleLbl.translatesAutoresizingMaskIntoConstraints = false
        titleLbl.numberOfLines = 0
        titleLbl.attributedText = design.inlineAttributed(
            label, quiet ? .body : .bodyEmphasis, traits: traitCollection, muted: quiet)

        let titleRow: UIView
        if recommended {
            let tag = UIView()
            tag.translatesAutoresizingMaskIntoConstraints = false
            tag.layer.cornerRadius = 5
            tag.layer.borderWidth = 1
            tag.layer.borderColor = design.hairline.uiColor.resolvedColor(with: traitCollection).cgColor
            let tagLbl = AmuxLabel(
                String(localized: "RECOMMENDED"), role: .sectionTitle, ink: design.inkMuted, lines: 1, design: design)
            tagLbl.setContentHuggingPriority(.required, for: .horizontal)
            tagLbl.setContentCompressionResistancePriority(.required, for: .horizontal)
            tag.addPinnedSubview(tagLbl, insets: UIEdgeInsets(top: 2, left: 5, bottom: 2, right: 5))
            titleRow = HStackView(
                spacing: 6,
                alignment: .center,
                flipsAtAccessibilitySizes: true,
                accessibilityAlignment: .leading,
                accessibilitySpacing: 4,
                arrangedSubviews: [titleLbl, tag, UIView()]
            )
        } else {
            titleRow = titleLbl
        }

        var textViews: [UIView] = [titleRow]
        if !detail.isEmpty {
            let detailLbl = UILabel()
            detailLbl.translatesAutoresizingMaskIntoConstraints = false
            detailLbl.numberOfLines = 0
            detailLbl.attributedText = design.inlineAttributed(
                detail, .detail, traits: traitCollection, muted: true)
            textViews.append(detailLbl)
        }
        let textStack = VStackView(spacing: 2, alignment: .leading, arrangedSubviews: textViews)
        let row = HStackView(
            spacing: 12,
            alignment: .top,
            insets: UIEdgeInsets(top: 11, left: 14, bottom: 11, right: 14),
            arrangedSubviews: [checkBox, textStack]
        )
        box.addPinnedSubview(row)
        addPinnedSubview(box)
        applyAppearance()
    }

    func setSelected(_ next: Bool) {
        guard selected != next else { return }
        selected = next
        applySelectionState()
        applyAppearance()
    }

    private func applySelectionState() {
        checkIcon.isHidden = !selected
        if selected {
            checkBox.backgroundColor = design.ink.uiColor
            checkBox.layer.borderWidth = 0
        } else {
            checkBox.backgroundColor = .clear
            checkBox.layer.borderWidth = 1.5
        }
    }

    override func applyAppearance() {
        super.applyAppearance()
        box.layer.borderColor = (selected ? design.ink.uiColor : UIColor.clear)
            .resolvedColor(with: traitCollection).cgColor
        if !selected {
            checkBox.layer.borderColor = design.inkFaint.uiColor.resolvedColor(with: traitCollection).cgColor
        }
    }
}

/// Single-line `UITextField` kept in sync with an `AmuxAppCore.Given`.
private final class SyncedTextField: AmuxView {
    private let fieldId: FieldId
    private let phone: PhoneDoing
    private let field = UITextField()
    private var rev: UInt64?
    private var lastGivenText = ""
    private var isSecret = false
    private var borderColor: UIColor

    init(field: FieldId, phone: PhoneDoing, design: Design = .app) {
        self.fieldId = field
        self.phone = phone
        self.borderColor = design.hairline.uiColor
        super.init(design: design)
        translatesAutoresizingMaskIntoConstraints = false
        backgroundColor = design.raised.uiColor
        layer.cornerRadius = design.metrics.controlRadius
        layer.cornerCurve = .continuous
        layer.borderWidth = 1

        self.field.translatesAutoresizingMaskIntoConstraints = false
        self.field.textColor = design.ink.uiColor
        self.field.font = design.uiFont(.body, traits: traitCollection)
        self.field.addAction(UIAction { [weak self] _ in
            self?.edited()
        }, for: .editingChanged)
        addPinnedSubview(self.field, insets: UIEdgeInsets(top: 10, left: 12, bottom: 10, right: 12))
        constrainMinSize(height: 44)
        applyAppearance()
    }

    func configure(
        placeholder: String,
        identifier: String,
        secure: Bool,
        keyboard: UIKeyboardType,
        borderColor: UIColor
    ) {
        self.isSecret = secure
        self.borderColor = borderColor
        field.placeholder = placeholder
        field.isSecureTextEntry = secure
        field.keyboardType = keyboard
        field.accessibilityIdentifier = identifier
        field.accessibilityLabel = placeholder
        applyAppearance()
    }

    func sync(given: Given) {
        lastGivenText = given.words.text
        if rev != given.rev {
            rev = given.rev
            if field.text != given.words.text {
                field.text = given.words.text
            }
        }
        field.accessibilityValue = isSecret ? nil : (field.text ?? "")
    }

    private func edited() {
        let now = field.text ?? ""
        field.accessibilityValue = isSecret ? nil : now
        guard let rev, now != lastGivenText else { return }
        phone.act(fieldTyped(field: fieldId, words: AmuxAppCore.Words(text: now, files: []), rev: rev))
    }

    override func applyAppearance() {
        super.applyAppearance()
        field.font = design.uiFont(.body, traits: traitCollection)
        layer.borderColor = borderColor.resolvedColor(with: traitCollection).cgColor
    }
}

/// Multiline `UITextView` kept in sync with an `AmuxAppCore.Given`.
private final class SyncedTextView: AmuxView, UITextViewDelegate {
    var onHeightChanged: (() -> Void)?

    private let fieldId: FieldId
    private let phone: PhoneDoing
    private let textView = UITextView()
    private let placeholderLabel: AmuxLabel
    private var heightConstraint: NSLayoutConstraint!
    private var rev: UInt64?
    private var lastGivenText = ""
    private var minLines = 2
    private var maxLines = 6
    private var borderColor: UIColor

    init(field: FieldId, phone: PhoneDoing, design: Design = .app) {
        self.fieldId = field
        self.phone = phone
        self.borderColor = design.ink.uiColor
        self.placeholderLabel = AmuxLabel("", role: .body, ink: design.inkFaint, lines: 1, design: design)
        super.init(design: design)
        translatesAutoresizingMaskIntoConstraints = false
        backgroundColor = design.raised.uiColor
        layer.cornerRadius = design.metrics.controlRadius
        layer.cornerCurve = .continuous
        layer.borderWidth = 1

        textView.translatesAutoresizingMaskIntoConstraints = false
        textView.backgroundColor = .clear
        textView.textColor = design.ink.uiColor
        textView.font = design.uiFont(.body, traits: traitCollection)
        textView.textContainerInset = UIEdgeInsets(top: 10, left: 12, bottom: 10, right: 12)
        textView.textContainer.lineFragmentPadding = 0
        textView.isScrollEnabled = true
        textView.alwaysBounceVertical = false
        textView.delegate = self
        addPinnedSubview(textView)

        placeholderLabel.isUserInteractionEnabled = false
        placeholderLabel.isAccessibilityElement = false
        addSubview(placeholderLabel)
        NSLayoutConstraint.activate([
            placeholderLabel.topAnchor.constraint(equalTo: topAnchor, constant: 10),
            placeholderLabel.leadingAnchor.constraint(equalTo: leadingAnchor, constant: 12),
            placeholderLabel.trailingAnchor.constraint(equalTo: trailingAnchor, constant: -12),
        ])

        heightConstraint = textView.heightAnchor.constraint(equalToConstant: 56)
        heightConstraint.isActive = true
        applyAppearance()
        updateHeight()
    }

    func configure(
        placeholder: String,
        identifier: String,
        accessibilityLabel: String,
        minLines: Int,
        maxLines: Int,
        borderColor: UIColor
    ) {
        self.minLines = minLines
        self.maxLines = maxLines
        self.borderColor = borderColor
        placeholderLabel.text = placeholder
        textView.accessibilityIdentifier = identifier
        textView.accessibilityLabel = accessibilityLabel
        applyAppearance()
        updateHeight()
    }

    func sync(given: Given) {
        lastGivenText = given.words.text
        if rev != given.rev {
            rev = given.rev
            if textView.text != given.words.text {
                textView.text = given.words.text
                updateHeight()
            }
        }
        placeholderLabel.isHidden = !textView.text.isEmpty
        textView.accessibilityValue = textView.text
    }

    func textViewDidChange(_ textView: UITextView) {
        let now = textView.text ?? ""
        placeholderLabel.isHidden = !now.isEmpty
        textView.accessibilityValue = now
        updateHeight()
        guard let rev, now != lastGivenText else { return }
        phone.act(fieldTyped(field: fieldId, words: AmuxAppCore.Words(text: now, files: []), rev: rev))
    }

    private func updateHeight() {
        let font = design.uiFont(.body, traits: traitCollection)
        let lineH = ceil(font.lineHeight)
        let minH = lineH * CGFloat(minLines) + 20
        let maxH = lineH * CGFloat(maxLines) + 20
        let width = bounds.width > 1 ? bounds.width : 320
        let fitted = textView.sizeThatFits(CGSize(width: width, height: .greatestFiniteMagnitude)).height
        let clamped = min(max(ceil(fitted), minH), maxH)
        if abs(heightConstraint.constant - clamped) > 0.5 {
            heightConstraint.constant = clamped
            onHeightChanged?()
        }
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        updateHeight()
    }

    override func applyAppearance() {
        super.applyAppearance()
        textView.font = design.uiFont(.body, traits: traitCollection)
        layer.borderColor = borderColor.resolvedColor(with: traitCollection).cgColor
        updateHeight()
    }
}

/// A short diff inline, green and red, with the whole of it one tap away.
/// Where each hunk starts reads as its first line in the new file. Each
/// file's code is coloured as that file reads, hunk by hunk and each side
/// of a change read apart, as the shared view colours it.
final class DiffPreview: AmuxView {
    static let lines = 12
    /// How strongly a changed line's green or red lies under it: enough to
    /// read as a change, light enough that its code's colours still read.
    static let wash = 0.12
    /// The most an opened diff draws.
    static let most = 400

    /// One drawn row of a file's part: its header in a patch of several
    /// files, where a hunk starts, a break before a hunk the provider gave
    /// no start for, or a line, by its place among the file's lines.
    enum Row: Hashable {
        case file(FileRow)
        case start(newLine: UInt32)
        case gap
        case line(Int)
    }

    /// A file's part as rows, its hunks drawn exactly as the shared view
    /// handed them.
    static func rows(_ file: FilePatch) -> [Row] {
        var rows: [Row] = file.file.map { [.file($0)] } ?? []
        var index = 0
        for (number, hunk) in file.hunks.enumerated() {
            if let start = hunk.start {
                rows.append(.start(newLine: start.new))
            } else if number > 0 {
                rows.append(.gap)
            }
            for _ in hunk.lines {
                rows.append(.line(index))
                index += 1
            }
        }
        return rows
    }

    /// How many rows the whole patch draws, which decides whether it folds.
    static func count(_ patch: [FilePatch]) -> Int {
        patch.reduce(0) { $0 + rows($1).count }
    }

    private let scrollView = UIScrollView()
    private let stack = VStackView(spacing: 0)
    private var fileDiffViews: [FileDiffView] = []

    init(path: String, patch: [FilePatch], whole: Bool, design: Design = .app) {
        super.init(design: design)
        translatesAutoresizingMaskIntoConstraints = false
        backgroundColor = design.sunken.uiColor
        layer.cornerRadius = design.metrics.controlRadius
        layer.cornerCurve = .continuous
        clipsToBounds = true

        scrollView.translatesAutoresizingMaskIntoConstraints = false
        scrollView.showsHorizontalScrollIndicator = false
        scrollView.showsVerticalScrollIndicator = false
        scrollView.alwaysBounceVertical = false
        addPinnedSubview(scrollView)

        stack.isLayoutMarginsRelativeArrangement = true
        stack.directionalLayoutMargins = NSDirectionalEdgeInsets(top: 6, leading: 0, bottom: 6, trailing: 0)
        scrollView.addSubview(stack)
        NSLayoutConstraint.activate([
            stack.topAnchor.constraint(equalTo: scrollView.contentLayoutGuide.topAnchor),
            stack.bottomAnchor.constraint(equalTo: scrollView.contentLayoutGuide.bottomAnchor),
            stack.leadingAnchor.constraint(equalTo: scrollView.contentLayoutGuide.leadingAnchor),
            stack.trailingAnchor.constraint(equalTo: scrollView.contentLayoutGuide.trailingAnchor),
            stack.heightAnchor.constraint(equalTo: scrollView.frameLayoutGuide.heightAnchor),
            stack.widthAnchor.constraint(greaterThanOrEqualTo: scrollView.frameLayoutGuide.widthAnchor),
        ])

        let shares = patch.reduce(into: (left: whole ? Self.most : Self.lines, rows: [[Row]]())) { out, file in
            let rows = Array(Self.rows(file).prefix(out.left))
            out.left -= rows.count
            out.rows.append(rows)
        }.rows

        for (index, file) in patch.enumerated() {
            let view = FileDiffView(
                path: file.file?.path ?? path,
                hunks: file.hunks,
                rows: shares[index],
                highlighting: CodeHighlighting.shared,
                design: design
            )
            fileDiffViews.append(view)
            stack.addArrangedSubview(view)
        }
    }
}

private final class FileDiffView: AmuxView {
    private let path: String
    private let hunks: [PatchHunk]
    private let rows: [DiffPreview.Row]
    private let highlighting: CodeHighlighting
    private let stack = VStackView(spacing: 0)
    private var answer: HighlightedCode?
    private var task: Task<Void, Never>?

    init(
        path: String,
        hunks: [PatchHunk],
        rows: [DiffPreview.Row],
        highlighting: CodeHighlighting,
        design: Design = .app
    ) {
        self.path = path
        self.hunks = hunks
        self.rows = rows
        self.highlighting = highlighting
        super.init(design: design)
        translatesAutoresizingMaskIntoConstraints = false
        addPinnedSubview(stack)

        let request = CodeHighlighting.Request.patch(path: path, hunks: hunks)
        answer = highlighting.kept(request)
        render()
        task = Task { @MainActor [weak self] in
            await highlighting.follow(request) { [weak self] code in
                guard let self, !Task.isCancelled else { return }
                self.answer = code
                self.render()
            }
        }
    }

    deinit { task?.cancel() }

    override func applyAppearance() {
        super.applyAppearance()
        render()
    }

    private func render() {
        for subview in stack.arrangedSubviews {
            stack.removeArrangedSubview(subview)
            subview.removeFromSuperview()
        }
        let lines = hunks.flatMap(\.lines)
        let texts = lines.map(\.text)
        let runs = answer?.runs(texts) ?? HighlightedCode.plain(texts)
        let font = design.uiFont(.monoSmall, traits: traitCollection)

        for row in rows {
            let label = UILabel()
            label.translatesAutoresizingMaskIntoConstraints = false
            label.numberOfLines = 1
            label.attributedText = attributed(row, lines: lines, runs: runs, font: font)
            let wrap = UIView()
            wrap.translatesAutoresizingMaskIntoConstraints = false
            wrap.backgroundColor = wash(row, lines: lines)
            wrap.addPinnedSubview(label, insets: UIEdgeInsets(top: 0, left: 8, bottom: 0, right: 8))
            stack.addArrangedSubview(wrap)
        }
    }

    private func attributed(
        _ row: DiffPreview.Row, lines: [PatchLine], runs: [[CodeRun]], font: UIFont
    ) -> NSAttributedString {
        switch row {
        case .file(let file):
            return NSAttributedString(string: ChatWords.fileHeader(file), attributes: [
                .font: font, .foregroundColor: design.inkMuted.uiColor,
            ])
        case .start(let newLine):
            return NSAttributedString(string: String(localized: "Line \(newLine)"), attributes: [
                .font: font, .foregroundColor: design.inkFaint.uiColor,
            ])
        case .gap:
            return NSAttributedString(string: "⋯", attributes: [
                .font: font, .foregroundColor: design.inkFaint.uiColor,
            ])
        case .line(let index):
            let sign = switch lines[index].kind {
            case .added: "+"
            case .removed: "-"
            case .context: " "
            }
            let out = NSMutableAttributedString(string: sign, attributes: [
                .font: font, .foregroundColor: design.ink.uiColor,
            ])
            for run in runs[index] {
                out.append(NSAttributedString(string: run.text, attributes: [
                    .font: font, .foregroundColor: design.ink(run.kind).uiColor,
                ]))
            }
            return out
        }
    }

    private func wash(_ row: DiffPreview.Row, lines: [PatchLine]) -> UIColor {
        guard case .line(let index) = row else { return .clear }
        switch lines[index].kind {
        case .added: return design.added.uiColor.withAlphaComponent(DiffPreview.wash)
        case .removed: return design.removed.uiColor.withAlphaComponent(DiffPreview.wash)
        case .context: return .clear
        }
    }
}

private extension FormFieldKind {
    var isNumber: Bool {
        if case .number = self { return true }
        return false
    }
}
