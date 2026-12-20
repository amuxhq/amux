import func AmuxAppCore.draftRuns
import func AmuxAppCore.pastesAsAttachment
import AmuxAppCore
import AmuxDesign
import AmuxMirror
import AmuxValues
import AmuxWords
import UIKit

/// What the plus offers.
public enum AttachChoice: String, Equatable, Sendable {
    case photo
    case file
}

// MARK: - Model Pill

/// What the composer says it runs: the provider's mark, then the model in
/// ink and its effort quieter after a space, as the Mac says them
/// ("Opus 5.5 High"); a permission or mode out of the usual after a dot.
public final class ModelPillView: AmuxView {
    private var provider: ProviderLabel?
    private var name: String
    private var detail: String
    private var unusual: [String]
    private var warns: Bool

    private let backgroundPill = UIView()
    private var markView: ProviderMarkUIView?
    private let textLabel = UILabel()
    private let trailingUnusualLabel = UILabel()
    private let chevronView: AmuxIconView
    private let rowStack = HStackView(spacing: 5, alignment: .center)
    private let wordsCluster = HStackView(spacing: 0, alignment: .center)
    private var lastFittedWidth: CGFloat = -1

    public init(
        provider: ProviderLabel?,
        name: String,
        detail: String,
        unusual: [String],
        warns: Bool,
        design: Design = .app
    ) {
        self.provider = provider
        self.name = name
        self.detail = detail
        self.unusual = unusual
        self.warns = warns
        self.chevronView = AmuxIconView(.chevronDown, size: 12, fixed: false, tint: design.inkFaint.uiColor)
        super.init(design: design)
        translatesAutoresizingMaskIntoConstraints = false
        isAccessibilityElement = false

        backgroundPill.translatesAutoresizingMaskIntoConstraints = false
        backgroundPill.backgroundColor = design.sunken.uiColor
        backgroundPill.layer.cornerCurve = .continuous
        backgroundPill.clipsToBounds = true
        backgroundPill.constrainMinSize(height: ComposerBoxView.round)
        addPinnedSubview(backgroundPill)

        textLabel.translatesAutoresizingMaskIntoConstraints = false
        textLabel.backgroundColor = .clear
        textLabel.setContentHuggingPriority(.required, for: .horizontal)

        trailingUnusualLabel.translatesAutoresizingMaskIntoConstraints = false
        trailingUnusualLabel.backgroundColor = .clear
        trailingUnusualLabel.numberOfLines = 1
        trailingUnusualLabel.isHidden = true
        trailingUnusualLabel.setContentCompressionResistancePriority(.required, for: .horizontal)
        trailingUnusualLabel.setContentHuggingPriority(.required, for: .horizontal)

        wordsCluster.addArrangedSubview(textLabel)
        wordsCluster.addArrangedSubview(trailingUnusualLabel)

        rowStack.isLayoutMarginsRelativeArrangement = true
        rowStack.directionalLayoutMargins = NSDirectionalEdgeInsets(top: 0, leading: 12, bottom: 0, trailing: 12)
        backgroundPill.addPinnedSubview(rowStack)

        rebuildContent()
    }

    public func update(
        provider: ProviderLabel?,
        name: String,
        detail: String,
        unusual: [String],
        warns: Bool
    ) {
        guard self.provider != provider || self.name != name || self.detail != detail
            || self.unusual != unusual || self.warns != warns
        else { return }
        self.provider = provider
        self.name = name
        self.detail = detail
        self.unusual = unusual
        self.warns = warns
        lastFittedWidth = -1
        rebuildContent()
    }

    public override func applyAppearance() {
        super.applyAppearance()
        backgroundPill.backgroundColor = design.sunken.uiColor
        lastFittedWidth = -1
        rebuildContent()
    }

    private var isAccessibilitySize: Bool {
        traitCollection.preferredContentSizeCategory.isAccessibilityCategory
    }

    private func rebuildContent() {
        for subview in rowStack.arrangedSubviews {
            rowStack.removeArrangedSubview(subview)
            if subview !== wordsCluster && subview !== chevronView {
                subview.removeFromSuperview()
            }
        }
        markView = nil
        if let provider, ProviderMarks.has(provider.provider) {
            let mv = ProviderMarkUIView(
                provider: provider.provider, name: provider.name, size: 13, design: design)
            mv.isAccessibilityElement = false
            markView = mv
            rowStack.addArrangedSubview(mv)
        }
        rowStack.addArrangedSubview(wordsCluster)
        rowStack.addArrangedSubview(chevronView)

        let accessible = isAccessibilitySize
        rowStack.directionalLayoutMargins = NSDirectionalEdgeInsets(
            top: accessible ? 6 : 0, leading: 12, bottom: accessible ? 6 : 0, trailing: 12)

        if accessible {
            textLabel.numberOfLines = 0
            textLabel.lineBreakMode = .byWordWrapping
            textLabel.attributedText = attributedWords(name: name, detail: detail, joint: "\u{00A0}· ")
            trailingUnusualLabel.isHidden = true
            trailingUnusualLabel.attributedText = nil
        } else {
            textLabel.numberOfLines = 1
            textLabel.lineBreakMode = .byTruncatingTail
            applySingleLineFit(availableWidth: bounds.width > 1 ? bounds.width : .greatestFiniteMagnitude)
        }
        invalidateIntrinsicContentSize()
        setNeedsLayout()
    }

    private var chromeWidth: CGFloat {
        var total: CGFloat = 24 // horizontal padding 12 + 12
        if let mark = markView {
            let markW = mark.bounds.width > 0 ? mark.bounds.width : 13
            total += markW + 5
        }
        let chevW = chevronView.bounds.width > 0
            ? chevronView.bounds.width
            : chevronView.intrinsicContentSize.width
        total += 5 + (chevW > 0 ? chevW : 12)
        return total
    }

    public override var intrinsicContentSize: CGSize {
        if isAccessibilitySize {
            return super.intrinsicContentSize
        }
        let full = attributedWords(name: name, detail: detail)
        let textW = ceil(full.size().width)
        let h = max(ComposerBoxView.round, ceil(design.uiFont(.caption, traits: traitCollection).lineHeight) + 12)
        return CGSize(width: ceil(chromeWidth + textW), height: h)
    }

    public override func layoutSubviews() {
        super.layoutSubviews()
        if isAccessibilitySize {
            backgroundPill.layer.cornerRadius = ComposerBoxView.round / 2
        } else {
            backgroundPill.layer.cornerRadius = backgroundPill.bounds.height / 2
            if bounds.width > 1, abs(bounds.width - lastFittedWidth) > 0.25 {
                lastFittedWidth = bounds.width
                applySingleLineFit(availableWidth: bounds.width)
            }
        }
    }

    private func applySingleLineFit(availableWidth: CGFloat) {
        let budget = max(0, availableWidth - chromeWidth)
        let full = attributedWords(name: name, detail: detail)
        if full.size().width <= budget + 1.0 {
            textLabel.attributedText = full
            trailingUnusualLabel.isHidden = true
            trailingUnusualLabel.attributedText = nil
            return
        }
        let withoutDetail = attributedWords(name: name, detail: "")
        if withoutDetail.size().width <= budget + 1.0 || unusual.isEmpty {
            textLabel.attributedText = withoutDetail
            trailingUnusualLabel.isHidden = true
            trailingUnusualLabel.attributedText = nil
            return
        }
        // Truncate name while keeping unusual suffix visible.
        let font = design.uiFont(.caption, traits: traitCollection)
        textLabel.attributedText = NSAttributedString(
            string: name,
            attributes: [.font: font, .foregroundColor: design.ink.uiColor])
        trailingUnusualLabel.attributedText = attributedWords(name: "", detail: "", after: true)
        trailingUnusualLabel.isHidden = false
    }

    private func attributedWords(
        name: String, detail: String = "", after: Bool = false, joint: String = " · "
    ) -> NSAttributedString {
        let font = design.uiFont(.caption, traits: traitCollection)
        let out = NSMutableAttributedString()
        var led = after || !name.isEmpty
        if !name.isEmpty {
            out.append(NSAttributedString(string: name, attributes: [
                .font: font, .foregroundColor: design.ink.uiColor,
            ]))
        }
        if !detail.isEmpty {
            out.append(NSAttributedString(string: (led ? " " : "") + detail, attributes: [
                .font: font, .foregroundColor: design.inkMuted.uiColor,
            ]))
            led = true
        }
        for (index, word) in unusual.enumerated() {
            let red = warns && index == 0
            out.append(NSAttributedString(string: (led ? joint : "") + word, attributes: [
                .font: font, .foregroundColor: (red ? design.removed : design.ink).uiColor,
            ]))
            led = true
        }
        return out
    }
}

// MARK: - Composer Box

/// The composer: the review's chip; the field, with the draft's attachments
/// standing among its words; and under it the plus, the model chip, the
/// microphone and one round button that sends or stops.
final class ComposerBoxView: AmuxView {
    /// The least side of every control's target in the row under the field.
    static let slot: CGFloat = 44
    /// The height every control under the field is drawn at.
    static let round: CGFloat = 34
    static let reach: CGFloat = (slot - round) / 2
    static let gap: CGFloat = reach * 2

    /// What the one round button under the field does.
    enum Primary: Equatable {
        /// Ends the turn under way: there is nothing to send.
        case interrupt
        /// Sends, or queues while the agent works, or starts a stopped agent
        /// again with the message.
        case send
    }

    /// A message is the draft or the review's chip alone, which goes with or
    /// without words, so either one sends rather than interrupts.
    static func primary(hasMessage: Bool, working: Bool) -> Primary {
        !hasMessage && working ? .interrupt : .send
    }

    var onTogglePlus: (@MainActor () -> Void)?
    var onOpenSettings: (@MainActor () -> Void)?
    var onOpenReview: (@MainActor () -> Void)?
    var onDiscardReview: (@MainActor () -> Void)?
    var onFocusChanged: (@MainActor (Bool) -> Void)?

    let handle = CoreComposerHandle()
    let textView: CoreComposerTextView

    private var chat: ChatMirror
    private let id: ChatId
    private let phone: PhoneDoing
    private var plusOpen = false

    private let frosted: FrostedView
    private let mainStack = VStackView(spacing: 10)
    private let dictationStack = VStackView(spacing: 4, alignment: .leading)
    private let dictationSentenceLabel: AmuxLabel
    private let dictationSettingsButton: AmuxButton
    private let aboveFieldStack = VStackView(spacing: 6, alignment: .leading)
    private let reviewChipHolder = UIView()
    private var reviewChipView: ReviewChipUIView?
    private let attachingLabel: AmuxLabel
    private let fieldContainer = UIView()
    private let chipOverlay: DraftChipOverlayView
    private let accessibilityModelHolder = UIView()
    private let controlsRow = HStackView(spacing: ComposerBoxView.gap, alignment: .center)
    private let plusIconView: AmuxIconView
    private let plusButton: AmuxButton
    private let inlineModelHolder = UIView()
    private let modelButton: AmuxButton
    private let modelPill: ModelPillView
    private let dictateIconView: AmuxIconView
    private let dictateCircle = UIView()
    private let dictateButton: AmuxButton
    private let primaryIconView: AmuxIconView
    private let primaryCircle = UIView()
    private let primaryButton: AmuxButton
    private var textHeightConstraint: NSLayoutConstraint!
    private var lastPrimaryAction: (@MainActor () -> Void)?
    private var lastDictateOffer: AmuxAppCore.Offer = .hidden
    private var lastComposerStatic: AmuxAppCore.ComposerView?
    private var lastPlaceholder: String?
    private var lastChatId: ChatId?
    private var hasAppliedPlusState = false

    init(chat: ChatMirror, id: ChatId, phone: PhoneDoing, design: Design = .app) {
        self.chat = chat
        self.id = id
        self.phone = phone
        self.frosted = FrostedView(finish: .panel, cornerRadius: design.metrics.floatRadius, design: design)
        self.textView = CoreComposerTextView(chat: chat, phone: phone, design: design)
        self.chipOverlay = DraftChipOverlayView(design: design)
        self.dictationSentenceLabel = AmuxLabel("", role: .caption, ink: design.inkMuted, lines: 0, design: design)
        let settingsLbl = AmuxLabel(String(localized: "Open Settings"), role: .caption, ink: design.accent, design: design)
        self.dictationSettingsButton = AmuxButton(
            identifier: "chat.dictationSettings",
            label: String(localized: "Open Settings"),
            style: .control,
            design: design,
            content: settingsLbl
        )
        self.attachingLabel = AmuxLabel(String(localized: "Attaching…"), role: .caption, ink: design.inkFaint, design: design)
        self.plusIconView = AmuxIconView(.plus, size: 21, tint: design.ink.uiColor)
        let plusCircle = UIView()
        plusCircle.translatesAutoresizingMaskIntoConstraints = false
        plusCircle.backgroundColor = design.sunken.uiColor
        plusCircle.layer.cornerRadius = Self.round / 2
        plusCircle.constrainSize(width: Self.round, height: Self.round)
        plusCircle.addSubview(plusIconView)
        plusIconView.center(in: plusCircle)
        self.plusButton = AmuxButton(
            identifier: "chat.attach",
            label: String(localized: "Attach"),
            style: .control,
            design: design,
            content: plusCircle
        )
        self.modelPill = ModelPillView(
            provider: nil, name: "", detail: "", unusual: [], warns: false, design: design)
        self.modelButton = AmuxButton(
            identifier: "chat.model",
            label: "",
            style: .control,
            design: design,
            content: modelPill
        )
        self.dictateIconView = AmuxIconView(.mic, size: 16 * 1.3, tint: design.ink.uiColor)
        self.dictateButton = AmuxButton(
            identifier: "chat.dictate",
            label: String(localized: "Dictate"),
            style: .control,
            design: design
        )
        self.primaryIconView = AmuxIconView(.send, size: 18, tint: design.ground.uiColor)
        self.primaryButton = AmuxButton(
            identifier: "chat.send",
            label: String(localized: "Send"),
            style: .control,
            design: design
        )
        super.init(design: design)
        translatesAutoresizingMaskIntoConstraints = false
        backgroundColor = .clear

        addPinnedSubview(frosted)

        // Dictation status line
        dictationSettingsButton.onTap = {
            if let url = URL(string: UIApplication.openSettingsURLString) {
                UIApplication.shared.open(url)
            }
        }
        dictationStack.addArrangedSubview(dictationSentenceLabel)
        dictationStack.addArrangedSubview(dictationSettingsButton)
        dictationStack.isHidden = true

        // Above field (review chip + attaching)
        reviewChipHolder.translatesAutoresizingMaskIntoConstraints = false
        attachingLabel.isAccessibilityElement = true
        attachingLabel.accessibilityIdentifier = "chat.attaching"
        attachingLabel.isHidden = true
        aboveFieldStack.addArrangedSubview(reviewChipHolder)
        aboveFieldStack.addArrangedSubview(attachingLabel)
        aboveFieldStack.isHidden = true

        // Text view + chip overlay
        fieldContainer.translatesAutoresizingMaskIntoConstraints = false
        textView.translatesAutoresizingMaskIntoConstraints = false
        textView.accessibilityIdentifier = "chat.field"
        fieldContainer.addPinnedSubview(textView)
        fieldContainer.addPinnedSubview(chipOverlay)
        textHeightConstraint = textView.heightAnchor.constraint(equalToConstant: 30)
        textHeightConstraint.isActive = true
        handle.view = textView
        textView.heightChanged = { [weak self] in self?.refreshTextHeight() }
        textView.chipsMoved = { [weak self] places in self?.chipOverlay.update(chips: places) }
        textView.focusChanged = { [weak self] has in self?.onFocusChanged?(has) }
        chipOverlay.onRemove = { [weak self] index in self?.handle.remove(at: index) }

        // Controls row
        plusButton.constrainSize(width: Self.round, height: Self.round)
        plusButton.onTap = { [weak self] in self?.onTogglePlus?() }

        modelButton.setContentCompressionResistancePriority(.defaultHigh, for: .horizontal)
        modelButton.setContentHuggingPriority(.required, for: .horizontal)
        modelButton.onTap = { [weak self] in self?.onOpenSettings?() }

        inlineModelHolder.translatesAutoresizingMaskIntoConstraints = false
        accessibilityModelHolder.translatesAutoresizingMaskIntoConstraints = false
        accessibilityModelHolder.isHidden = true

        dictateCircle.translatesAutoresizingMaskIntoConstraints = false
        dictateCircle.backgroundColor = design.sunken.uiColor
        dictateCircle.layer.cornerRadius = Self.round / 2
        dictateCircle.constrainSize(width: Self.round, height: Self.round)
        dictateCircle.addSubview(dictateIconView)
        dictateIconView.center(in: dictateCircle)
        dictateButton.setContent(dictateCircle)
        dictateButton.constrainSize(width: Self.round, height: Self.round)
        dictateButton.onTap = { [weak self] in
            guard let self else { return }
            self.handle.finish()
            self.phone.press(self.lastDictateOffer)
        }

        primaryCircle.translatesAutoresizingMaskIntoConstraints = false
        primaryCircle.layer.cornerRadius = Self.round / 2
        primaryCircle.constrainSize(width: Self.round, height: Self.round)
        primaryCircle.addSubview(primaryIconView)
        primaryIconView.center(in: primaryCircle)
        primaryButton.setContent(primaryCircle)
        primaryButton.constrainSize(width: Self.round, height: Self.round)
        primaryButton.onTap = { [weak self] in
            self?.lastPrimaryAction?()
        }

        let spacer = UIView()
        spacer.translatesAutoresizingMaskIntoConstraints = false
        spacer.setContentHuggingPriority(.defaultLow, for: .horizontal)
        spacer.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)

        controlsRow.addArrangedSubview(plusButton)
        controlsRow.addArrangedSubview(inlineModelHolder)
        controlsRow.addArrangedSubview(spacer)
        controlsRow.addArrangedSubview(dictateButton)
        controlsRow.addArrangedSubview(primaryButton)

        mainStack.isLayoutMarginsRelativeArrangement = true
        mainStack.directionalLayoutMargins = NSDirectionalEdgeInsets(top: 14, leading: 16, bottom: 12, trailing: 16)
        mainStack.addArrangedSubview(dictationStack)
        mainStack.addArrangedSubview(aboveFieldStack)
        mainStack.addArrangedSubview(fieldContainer)
        mainStack.addArrangedSubview(accessibilityModelHolder)
        mainStack.addArrangedSubview(controlsRow)
        frosted.contentView.addPinnedSubview(mainStack)

        placeModelButton()
    }

    func resignFieldFocus() {
        textView.wantsFocus = false
        textView.resignFirstResponder()
    }

    func update(chat: ChatMirror, placeholder: String, plusOpen: Bool) {
        self.chat = chat
        let oldPlusOpen = self.plusOpen
        self.plusOpen = plusOpen
        let composer = chat.composerStatic

        let composerChanged = lastComposerStatic != composer || lastPlaceholder != placeholder || lastChatId != chat.id
        if composerChanged {
            lastComposerStatic = composer
            lastPlaceholder = placeholder
            lastChatId = chat.id

            textView.placeholder = placeholder
            textView.bind(chat)
            let rawText = composer.field?.words.text ?? ""
            textView.setLazyAmuxReport("chat.field", value: rawText.contains("\u{FFFC}") ? rawText.replacingOccurrences(of: "\u{FFFC}", with: "") : rawText) { placeholder }
            refreshTextHeight()
        }

        // Dictation line
        if composerChanged {
            if let sentence = Self.dictationSentence(composer.dictation) {
                dictationStack.isHidden = false
                dictationSentenceLabel.text = sentence
                dictationSettingsButton.isHidden = composer.dictation != .denied
                dictationStack.setAmuxReport(
                    "chat.dictation", label: sentence, value: Self.dictationPhaseName(composer.dictation))
            } else {
                dictationStack.isHidden = true
                dictationStack.amuxReport = nil
            }

            // Above field (review chip + attaching)
            let attaching = composer.chips.contains(where: \.attaching)
            if let chip = composer.comments {
                reviewChipHolder.isHidden = false
                if let existing = reviewChipView {
                    existing.update(chip: chip)
                } else {
                    let chipView = ReviewChipUIView(
                        chip: chip,
                        design: design,
                        open: { [weak self] in self?.onOpenReview?() },
                        discard: { [weak self] in self?.onDiscardReview?() }
                    )
                    reviewChipView = chipView
                    reviewChipHolder.addPinnedSubview(chipView)
                }
            } else {
                reviewChipHolder.isHidden = true
                reviewChipView?.removeFromSuperview()
                reviewChipView = nil
            }
            attachingLabel.isHidden = !attaching
            aboveFieldStack.isHidden = !attaching && composer.comments == nil
        }

        // Plus button rotation — only animate when `plusOpen` actually flips.
        if oldPlusOpen != plusOpen || !hasAppliedPlusState {
            hasAppliedPlusState = true
            let targetTransform = plusOpen ? CGAffineTransform(rotationAngle: .pi / 4) : .identity
            if oldPlusOpen != plusOpen {
                Motion.animateQuick {
                    self.plusIconView.transform = targetTransform
                }
            } else {
                plusIconView.transform = targetTransform
            }
            plusButton.accessibilityValue = plusOpen ? "open" : "closed"
        }

        // Model pill
        updateModelChip()

        guard composerChanged else { return }

        // Dictate button
        let dictating = composer.dictation == .starting || composer.dictation == .listening
        lastDictateOffer = composer.dictate
        dictateButton.isHidden = !composer.dictate.shown
        dictateButton.isEnabled = composer.dictate.ready != nil
        dictateIconView.icon = dictating ? .stop : .mic
        dictateIconView.baseSize = (dictating ? 13 : 16) * 1.3
        dictateIconView.tintColor = (dictating ? design.accent : design.ink).uiColor
        let dictLabel = dictating ? String(localized: "Stop Dictation") : String(localized: "Dictate")
        dictateButton.accessibilityLabel = dictLabel
        dictateButton.accessibilityValue = dictating ? "listening" : "idle"

        // Primary button (stop / queue / send)
        switch composer.button {
        case .stop(let offer):
            configurePrimary(
                glyph: .stop, label: String(localized: "Interrupt"),
                id: "chat.stop", enabled: offer.ready != nil
            ) { [weak self] in
                guard let self else { return }
                self.handle.finish()
                self.phone.press(offer)
            }
        case .queue(let offer):
            configurePrimary(
                glyph: .send, label: String(localized: "Queue"),
                id: "chat.send", enabled: offer.ready != nil
            ) { [weak self] in
                guard let self else { return }
                self.handle.finish()
                self.phone.press(offer)
                self.resignFieldFocus()
            }
        case .send(let offer):
            configurePrimary(
                glyph: .send, label: String(localized: "Send"),
                id: "chat.send", enabled: offer.ready != nil
            ) { [weak self] in
                guard let self else { return }
                self.handle.finish()
                self.phone.press(offer)
                self.resignFieldFocus()
            }
        }
    }

    private func configurePrimary(
        glyph: AmuxIcon, label: String, id: String, enabled: Bool,
        action: @escaping @MainActor () -> Void
    ) {
        lastPrimaryAction = action
        primaryIconView.icon = glyph
        primaryIconView.tintColor = (enabled ? design.ground : design.inkFaint).uiColor
        primaryCircle.backgroundColor = (enabled ? design.ink : design.sunken).uiColor
        primaryButton.isEnabled = enabled
        primaryButton.accessibilityIdentifier = id
        primaryButton.accessibilityLabel = label
        primaryButton.setAmuxReport(id, label: label, enabled: enabled)
    }

    private func updateModelChip() {
        guard let runsOn = chat.parts.card?.runsOn, let chip = pillWords(runsOn) else {
            modelButton.isHidden = true
            inlineModelHolder.isHidden = true
            accessibilityModelHolder.isHidden = true
            return
        }
        modelButton.isHidden = false
        let label = ([chip.model, chip.detail] + chip.unusual).filter { !$0.isEmpty }
            .joined(separator: " · ")
        let provider = chat.parts.agent.card.map { ProviderLabel(provider: $0.provider, name: $0.providerName) }
        modelPill.update(
            provider: provider, name: chip.model, detail: chip.detail,
            unusual: chip.unusual, warns: runsOn.controls.permission?.neverAsks == true)
        modelButton.isEnabled = runsOn.settings.ready != nil
        modelButton.accessibilityLabel = label
        modelButton.setAmuxReport("chat.model", label: label, enabled: modelButton.isEnabled)
        placeModelButton()
    }

    private func pillWords(_ runsOn: RunsOn) -> (model: String, detail: String, unusual: [String])? {
        if let chip = ChatWords.chip(runsOn.controls) { return chip }
        guard runsOn.settings.shown, let name = chat.parts.agent.card?.providerName else { return nil }
        return (name, "", [])
    }

    private func placeModelButton() {
        let accessible = traitCollection.preferredContentSizeCategory.isAccessibilityCategory
        let target: UIView = accessible ? accessibilityModelHolder : inlineModelHolder
        let other: UIView = accessible ? inlineModelHolder : accessibilityModelHolder
        if modelButton.superview !== target {
            modelButton.removeFromSuperview()
            target.addSubview(modelButton)
            if accessible {
                NSLayoutConstraint.activate([
                    modelButton.topAnchor.constraint(equalTo: target.topAnchor),
                    modelButton.bottomAnchor.constraint(equalTo: target.bottomAnchor),
                    modelButton.leadingAnchor.constraint(equalTo: target.leadingAnchor),
                    modelButton.trailingAnchor.constraint(lessThanOrEqualTo: target.trailingAnchor),
                ])
            } else {
                modelButton.pin(to: target)
            }
        }
        target.isHidden = modelButton.isHidden
        other.isHidden = true
    }

    private func refreshTextHeight() {
        let width = textView.bounds.width > 1 ? textView.bounds.width : max(100, bounds.width - 32)
        let h = textView.height(forWidth: width, lines: 1...8)
        if abs(textHeightConstraint.constant - h) > 0.5 {
            textHeightConstraint.constant = h
            invalidateIntrinsicContentSize()
        }
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        refreshTextHeight()
    }

    override func applyAppearance() {
        super.applyAppearance()
        dictateCircle.backgroundColor = design.sunken.uiColor
        placeModelButton()
        refreshTextHeight()
    }

    private static func dictationSentence(_ phase: Dictation) -> String? {
        switch phase {
        case .off: nil
        case .starting: String(localized: "Getting ready to listen. Your draft stays here.")
        case .listening: String(localized: "Listening. Tap Stop Dictation when you’re done.")
        case .denied: String(localized: "Dictation needs microphone and speech access. You can allow them in Settings.")
        case .unavailable: String(localized: "Dictation isn’t available right now. You can keep typing.")
        }
    }

    private static func dictationPhaseName(_ phase: Dictation) -> String {
        switch phase {
        case .off: "idle"
        case .starting: "starting"
        case .listening: "listening"
        case .denied: "denied"
        case .unavailable: "unavailable"
        }
    }
}

// MARK: - Review Chip

final class ReviewChipUIView: AmuxView {
    private var chip: ReviewChip
    private let open: @MainActor () -> Void
    private let discard: @MainActor () -> Void

    private let capsule = UIView()
    private let openButton: AmuxButton
    private let discardButton: AmuxButton
    private let textLabel = UILabel()

    init(
        chip: ReviewChip,
        design: Design = .app,
        open: @escaping @MainActor () -> Void,
        discard: @escaping @MainActor () -> Void
    ) {
        self.chip = chip
        self.open = open
        self.discard = discard
        self.openButton = AmuxButton(
            identifier: "chat.review.chip",
            label: "",
            style: .control,
            design: design
        )
        let xIcon = AmuxIconView(.x, size: 13, tint: design.inkFaint.uiColor)
        self.discardButton = AmuxButton(
            identifier: "chat.review.discard",
            label: String(localized: "Discard Drafts"),
            style: .control,
            design: design,
            content: xIcon
        )
        super.init(design: design)
        translatesAutoresizingMaskIntoConstraints = false

        capsule.translatesAutoresizingMaskIntoConstraints = false
        capsule.layer.borderWidth = 1
        capsule.clipsToBounds = true
        addPinnedSubview(capsule)

        let icon = AmuxIconView(.messageSquareText, size: 16, tint: design.accent.uiColor)
        textLabel.translatesAutoresizingMaskIntoConstraints = false
        textLabel.numberOfLines = 0
        let openContent = HStackView(spacing: 7, alignment: .center, arrangedSubviews: [icon, textLabel])
        openButton.setContent(openContent)
        openButton.accessibilityHint = String(localized: "Opens the review")
        openButton.onTap = open

        discardButton.constrainSize(width: 20, height: 20)
        discardButton.onTap = discard

        let row = HStackView(
            spacing: 7,
            alignment: .center,
            insets: UIEdgeInsets(top: 5, left: 9, bottom: 5, right: 9),
            arrangedSubviews: [openButton, discardButton]
        )
        capsule.addPinnedSubview(row)

        update(chip: chip)
        applyAppearance()
    }

    func update(chip: ReviewChip) {
        self.chip = chip
        let words = ChatWords.reviewChip(chip)
        let spoken = chip.moved ? "\(words), \(ChatWords.reviewChipMoved)" : words
        openButton.accessibilityLabel = spoken
        openButton.accessibilityValue = chip.moved ? "moved" : nil
        openButton.setAmuxReport("chat.review.chip", label: spoken, value: chip.moved ? "moved" : nil)

        let font = design.uiFont(.caption, traits: traitCollection)
        let attr = NSMutableAttributedString(string: words, attributes: [
            .font: font, .foregroundColor: design.ink.uiColor,
        ])
        if chip.moved {
            let sep = traitCollection.preferredContentSizeCategory.isAccessibilityCategory ? "\n" : " · "
            attr.append(NSAttributedString(string: sep, attributes: [
                .font: font, .foregroundColor: design.inkFaint.uiColor,
            ]))
            attr.append(NSAttributedString(string: ChatWords.reviewChipMoved, attributes: [
                .font: font, .foregroundColor: design.inkMuted.uiColor,
            ]))
        }
        textLabel.attributedText = attr
        textLabel.numberOfLines = chip.moved ? 2 : (traitCollection.preferredContentSizeCategory.isAccessibilityCategory ? 2 : 1)
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        capsule.layer.cornerRadius = min(capsule.bounds.height / 2, 18)
    }

    override func applyAppearance() {
        super.applyAppearance()
        let accent = design.accent.uiColor.resolvedColor(with: traitCollection)
        capsule.backgroundColor = accent.withAlphaComponent(0.12)
        capsule.layer.borderColor = accent.withAlphaComponent(0.35).cgColor
        update(chip: chip)
    }
}

// MARK: - Native Composer (Provider Subagent)

final class NativeComposerView: AmuxView {
    private let phone: PhoneDoing
    private let frosted: FrostedView
    private let mainStack = VStackView(spacing: 10)
    private let runnerLabel: AmuxLabel
    private let detailLabel: AmuxLabel
    private let textBlock: VStackView
    private let stoppingLabel: AmuxLabel
    private let stopButton: ActionButton
    private let refusedLabel: AmuxLabel
    private var currentStopOffer: AmuxAppCore.Offer = .hidden

    init(phone: PhoneDoing, design: Design = .app) {
        self.phone = phone
        self.frosted = FrostedView(finish: .panel, cornerRadius: design.metrics.floatRadius, design: design)
        self.runnerLabel = AmuxLabel("", role: .bodyEmphasis, ink: design.ink, lines: 0, design: design)
        self.detailLabel = AmuxLabel("", role: .detail, ink: design.inkMuted, lines: 0, design: design)
        self.textBlock = VStackView(spacing: 2, alignment: .leading, arrangedSubviews: [runnerLabel, detailLabel])
        self.stoppingLabel = AmuxLabel(String(localized: "Stopping…"), role: .detail, ink: design.inkMuted, lines: 1, design: design)
        self.stopButton = ActionButton(
            String(localized: "Stop"), kind: .outline, fill: false,
            identifier: "chat.native.stop", design: design
        )
        self.refusedLabel = AmuxLabel("", role: .detail, ink: design.removed, lines: 0, design: design)
        super.init(design: design)
        translatesAutoresizingMaskIntoConstraints = false

        addPinnedSubview(frosted)

        let icon = AmuxIconView(.gitBranch, size: 18, tint: design.inkMuted.uiColor)
        textBlock.isAccessibilityElement = true
        textBlock.setContentHuggingPriority(.defaultLow, for: .horizontal)

        stoppingLabel.isAccessibilityElement = true
        stoppingLabel.accessibilityIdentifier = "chat.native.stopping"
        stoppingLabel.accessibilityLabel = String(localized: "Stopping…")
        stoppingLabel.setContentHuggingPriority(.required, for: .horizontal)
        stoppingLabel.isHidden = true

        stopButton.button.onTap = { [weak self] in
            guard let self else { return }
            self.phone.press(self.currentStopOffer)
        }
        stopButton.isHidden = true

        let topRow = HStackView(
            spacing: 12,
            alignment: .center,
            arrangedSubviews: [icon, textBlock, stoppingLabel, stopButton]
        )

        refusedLabel.isAccessibilityElement = true
        refusedLabel.accessibilityIdentifier = "chat.native.refused"
        refusedLabel.isHidden = true

        mainStack.isLayoutMarginsRelativeArrangement = true
        mainStack.directionalLayoutMargins = NSDirectionalEdgeInsets(top: 14, leading: 16, bottom: 14, trailing: 16)
        mainStack.addArrangedSubview(topRow)
        mainStack.addArrangedSubview(refusedLabel)
        frosted.contentView.addPinnedSubview(mainStack)
    }

    func update(chat: ChatMirror) {
        let agentCard = chat.parts.agent.card
        let stop = chat.composerStatic.stop
        currentStopOffer = stop

        let runner = ChatWords.nativeRunner(agentCard?.providerName)
        let detail = agentCard?.exitCause.map { ChatWords.exited($0) } ?? ChatWords.nativeTakesNoMessages
        runnerLabel.text = runner
        detailLabel.text = detail
        textBlock.accessibilityIdentifier = "chat.native"
        textBlock.accessibilityLabel = runner
        textBlock.accessibilityValue = detail

        if stop.working {
            stoppingLabel.isHidden = false
            stopButton.isHidden = true
        } else if stop.ready != nil {
            stoppingLabel.isHidden = true
            stopButton.isHidden = false
        } else {
            stoppingLabel.isHidden = true
            stopButton.isHidden = true
        }

        if let notDone = chat.parts.card?.notDone, case .stop = notDone.asked {
            let refused = notDone.why.map(ChatWords.refusal) ?? ChatWords.notConfirmed
            refusedLabel.text = refused
            refusedLabel.accessibilityLabel = refused
            refusedLabel.isHidden = false
        } else {
            refusedLabel.isHidden = true
        }
    }
}

// MARK: - Chat Dock (Queued & Underway Prompts)

final class ChatDockView: AmuxView {
    private let phone: PhoneDoing
    private let frosted: FrostedView
    private let stack = VStackView(spacing: 0)
    private var lastQueue: [QueuedView] = []
    private var lastUnderway: [UnderwayView] = []
    private var lastHost: String = ""

    init(phone: PhoneDoing, design: Design = .app) {
        self.phone = phone
        self.frosted = FrostedView(finish: .panel, cornerRadius: design.metrics.floatRadius, design: design)
        super.init(design: design)
        translatesAutoresizingMaskIntoConstraints = false
        addPinnedSubview(frosted)
        frosted.contentView.addPinnedSubview(stack)
        isHidden = true
    }

    func update(composer: AmuxAppCore.ComposerView, host: String) {
        let queue = composer.queue
        let underway = composer.underway.filter { $0.prompt.lands == .queue || $0.discard.shown }
        let empty = queue.isEmpty && underway.isEmpty
        isHidden = empty
        guard !empty else {
            amuxReport = nil
            lastQueue = []
            lastUnderway = []
            return
        }
        guard queue != lastQueue || underway != lastUnderway || host != lastHost else { return }
        lastQueue = queue
        lastUnderway = underway
        lastHost = host

        setAmuxReport("chat.dock")
        for subview in stack.arrangedSubviews {
            stack.removeArrangedSubview(subview)
            subview.removeFromSuperview()
        }
        for (index, item) in queue.enumerated() {
            if index > 0 { stack.addArrangedSubview(HairlineView(axis: .horizontal, design: design)) }
            stack.addArrangedSubview(makeQueuedRow(item, index: index))
        }
        for (index, item) in underway.enumerated() {
            if !queue.isEmpty || index > 0 { stack.addArrangedSubview(HairlineView(axis: .horizontal, design: design)) }
            stack.addArrangedSubview(makeUnderwayRow(item, index: index, host: host))
        }
    }

    private func makeQueuedRow(_ item: QueuedView, index: Int) -> UIView {
        let id = "chat.queued.\(index)"
        let row = item.row
        var actions: [UIView] = []
        if item.sendNow.shown {
            let offer = item.sendNow
            actions.append(makeIconButton(
                .circleArrowUp, String(localized: "Send Now"), id: "\(id).sendNow", enabled: offer.ready != nil
            ) { [weak self] in self?.phone.press(offer) })
        }
        if item.withdraw.shown {
            let offer = item.withdraw
            actions.append(makeIconButton(
                .pencil, String(localized: "Withdraw"), id: "\(id).withdraw", enabled: offer.ready != nil
            ) { [weak self] in self?.phone.press(offer) })
        }
        return makeTrayRow(
            text: ChatWords.text(of: row.text),
            state: ChatWords.queued(row),
            warn: false,
            id: id,
            glyph: AmuxIconView(.clock, size: 18, tint: design.inkMuted.uiColor),
            actions: actions
        )
    }

    private func makeUnderwayRow(_ item: UnderwayView, index: Int, host: String) -> UIView {
        let id = "chat.underway.\(index)"
        let prompt = item.prompt
        let lost = prompt.underway == .mayNotHaveArrived
        let glyph = AmuxIconView(
            lost ? .circleAlert : .clock, size: 18,
            tint: (lost ? design.accent : design.inkMuted).uiColor)
        var actions: [UIView] = []
        if item.resend.shown {
            let offer = item.resend
            actions.append(makeIconButton(
                .refreshCw, String(localized: "Resend"), id: "\(id).resend", enabled: offer.ready != nil
            ) { [weak self] in self?.phone.press(offer) })
        }
        if item.discard.shown {
            let offer = item.discard
            actions.append(makeIconButton(
                .x, String(localized: "Discard"), id: "\(id).discard", enabled: offer.ready != nil
            ) { [weak self] in self?.phone.press(offer) })
        }
        return makeTrayRow(
            text: ChatWords.text(of: prompt.text),
            state: ChatWords.underway(prompt.underway, host: host) ?? String(localized: "queued"),
            warn: lost,
            id: id,
            glyph: glyph,
            actions: actions
        )
    }

    private func makeTrayRow(
        text: String, state: String, warn: Bool, id: String,
        glyph: UIView, actions: [UIView]
    ) -> UIView {
        let iconSlot = UIView()
        iconSlot.translatesAutoresizingMaskIntoConstraints = false
        iconSlot.constrainSize(width: 18)
        iconSlot.addSubview(glyph)
        glyph.center(in: iconSlot)

        let textLabel = AmuxLabel(text, role: .body, ink: design.ink, lines: 1, design: design)
        let stateLabel = AmuxLabel(
            state, role: .caption, ink: warn ? design.accent : design.inkFaint, lines: 2, design: design)
        let words = VStackView(spacing: 2, alignment: .leading, arrangedSubviews: [textLabel, stateLabel])
        words.setContentHuggingPriority(.defaultLow, for: .horizontal)

        let actionsStack = HStackView(spacing: 0, alignment: .center, arrangedSubviews: actions)
        let row = HStackView(
            spacing: 12,
            alignment: .center,
            insets: UIEdgeInsets(top: 8, left: 16, bottom: 8, right: 6),
            arrangedSubviews: [iconSlot, words, actionsStack]
        )
        row.constrainMinSize(height: 52)
        row.setAmuxReport(id, label: text, value: state)
        return row
    }

    private func makeIconButton(
        _ glyph: AmuxIcon, _ title: String, id: String, enabled: Bool,
        action: @escaping @MainActor () -> Void
    ) -> UIView {
        let icon = AmuxIconView(glyph, size: 21, tint: (enabled ? design.inkMuted : design.inkFaint).uiColor)
        let btn = AmuxButton(identifier: id, label: title, style: .control, design: design, content: icon)
        btn.constrainSize(width: 40, height: 44)
        btn.isEnabled = enabled
        btn.onTap = action
        return btn
    }
}

// MARK: - Plus Card

final class PlusCardView: AmuxView {
    var onPickPhotos: (@MainActor () -> Void)?
    var onPickFiles: (@MainActor () -> Void)?
    var onOpenPermissions: (@MainActor () -> Void)?

    private let frosted: FrostedView
    private let stack = VStackView(spacing: 10)
    private let permissionsHolder = UIView()

    override init(design: Design = .app, frame: CGRect = .zero) {
        self.frosted = FrostedView(finish: .panel, cornerRadius: design.metrics.floatRadius, design: design)
        super.init(design: design, frame: frame)
        translatesAutoresizingMaskIntoConstraints = false
        addPinnedSubview(frosted)

        let photoTile = makeTile(String(localized: "Photo"), icon: .image, id: "chat.attach.photo") { [weak self] in
            self?.onPickPhotos?()
        }
        let fileTile = makeTile(String(localized: "File"), icon: .file, id: "chat.attach.file") { [weak self] in
            self?.onPickFiles?()
        }
        let tilesRow = HStackView(
            spacing: 10, alignment: .fill, distribution: .fillEqually,
            arrangedSubviews: [photoTile, fileTile]
        )

        permissionsHolder.translatesAutoresizingMaskIntoConstraints = false
        permissionsHolder.isHidden = true

        stack.isLayoutMarginsRelativeArrangement = true
        stack.directionalLayoutMargins = NSDirectionalEdgeInsets(top: 10, leading: 10, bottom: 10, trailing: 10)
        stack.addArrangedSubview(tilesRow)
        stack.addArrangedSubview(permissionsHolder)
        frosted.contentView.addPinnedSubview(stack)
        setAmuxReport("chat.plus")
    }

    func update(runsOn: RunsOn?) {
        for subview in permissionsHolder.subviews { subview.removeFromSuperview() }
        guard let runsOn, !runsOn.permissions.isEmpty else {
            permissionsHolder.isHidden = true
            return
        }
        permissionsHolder.isHidden = false
        let current = runsOn.permissions.first { $0.choice.current }.map { ChatWords.permission($0.choice) }
        let label = current.map { String(localized: "Permissions · \($0)") } ?? String(localized: "Permissions")

        let lockIcon = AmuxIconView(.lock, size: 21, tint: design.ink.uiColor)
        let lockSlot = UIView()
        lockSlot.translatesAutoresizingMaskIntoConstraints = false
        lockSlot.constrainSize(width: 20)
        lockSlot.addSubview(lockIcon)
        lockIcon.center(in: lockSlot)

        let titleLbl = AmuxLabel(String(localized: "Permissions"), role: .body, ink: design.ink, lines: 1, design: design)
        titleLbl.setContentCompressionResistancePriority(.required, for: .horizontal)

        var items: [UIView] = [lockSlot, titleLbl, UIView()]
        if let current {
            let valLbl = AmuxLabel(current, role: .monoSmall, ink: design.inkMuted, lines: 1, design: design)
            items.append(valLbl)
        }
        items.append(AmuxIconView(.chevronRight, size: 16, tint: design.inkFaint.uiColor))

        let row = HStackView(
            spacing: 12,
            alignment: .center,
            insets: UIEdgeInsets(top: 0, left: 16, bottom: 0, right: 16),
            arrangedSubviews: items
        )
        row.constrainMinSize(height: 52)
        let box = UIView()
        box.translatesAutoresizingMaskIntoConstraints = false
        box.backgroundColor = design.sunken.uiColor
        box.layer.cornerRadius = design.metrics.controlRadius
        box.layer.cornerCurve = .continuous
        box.addPinnedSubview(row)

        let btn = AmuxButton(identifier: "chat.permissions", label: label, style: .control, design: design, content: box)
        btn.onTap = { [weak self] in self?.onOpenPermissions?() }
        permissionsHolder.addPinnedSubview(btn)
    }

    private func makeTile(
        _ title: String, icon: AmuxIcon, id: String, action: @escaping @MainActor () -> Void
    ) -> UIView {
        let glyph = AmuxIconView(icon, size: 29, tint: design.ink.uiColor)
        let label = AmuxLabel(title, role: .detail, ink: design.inkMuted, lines: 1, alignment: .center, design: design)
        let content = VStackView(spacing: 8, alignment: .center, arrangedSubviews: [glyph, label])
        let box = UIView()
        box.translatesAutoresizingMaskIntoConstraints = false
        box.backgroundColor = design.sunken.uiColor
        box.layer.cornerRadius = design.metrics.controlRadius
        box.layer.cornerCurve = .continuous
        box.constrainMinSize(height: 84)
        box.addSubview(content)
        content.center(in: box)

        let btn = AmuxButton(identifier: id, label: title, style: .control, design: design, content: box)
        btn.onTap = action
        return btn
    }
}

// MARK: - Slash Command Suggestions

final class SlashRowsView: AmuxView {
    var onPick: (@MainActor (CommandOffer) -> Void)?

    private let frosted: FrostedView
    private let stack = VStackView(spacing: 0)
    private var lastCommands: [CommandOffer] = []

    override init(design: Design = .app, frame: CGRect = .zero) {
        self.frosted = FrostedView(finish: .glass, cornerRadius: design.metrics.floatRadius, design: design)
        super.init(design: design, frame: frame)
        translatesAutoresizingMaskIntoConstraints = false
        addPinnedSubview(frosted)
        stack.isLayoutMarginsRelativeArrangement = true
        stack.directionalLayoutMargins = NSDirectionalEdgeInsets(top: 4, leading: 0, bottom: 4, trailing: 0)
        frosted.contentView.addPinnedSubview(stack)
        isHidden = true
    }

    func update(commands: [CommandOffer]) {
        isHidden = commands.isEmpty
        guard !commands.isEmpty else {
            lastCommands = []
            return
        }
        guard commands != lastCommands else { return }
        lastCommands = commands
        for subview in stack.arrangedSubviews {
            stack.removeArrangedSubview(subview)
            subview.removeFromSuperview()
        }
        for offer in commands {
            let cmd = offer.command
            let nameLbl = AmuxLabel(cmd.sigil + cmd.name, role: .mono, ink: design.ink, lines: 1, design: design)
            var topItems: [UIView] = [nameLbl]
            if !cmd.argumentHint.isEmpty {
                topItems.append(AmuxLabel(cmd.argumentHint, role: .monoSmall, ink: design.inkFaint, lines: 1, design: design))
            }
            topItems.append(UIView())
            let topRow = HStackView(spacing: 6, alignment: .firstBaseline, arrangedSubviews: topItems)

            var lines: [UIView] = [topRow]
            if !cmd.description.isEmpty {
                lines.append(AmuxLabel(cmd.description, role: .detail, ink: design.inkMuted, lines: 1, design: design))
            }
            let content = VStackView(
                spacing: 2,
                alignment: .leading,
                insets: UIEdgeInsets(top: 8, left: 14, bottom: 8, right: 14),
                arrangedSubviews: lines
            )
            content.constrainMinSize(height: 44)
            let spoken = ChatWords.command(cmd)
            let btn = AmuxButton(
                identifier: "chat.slash.\(cmd.name)",
                label: spoken,
                style: .control,
                design: design,
                content: content
            )
            btn.onTap = { [weak self] in self?.onPick?(offer) }
            stack.addArrangedSubview(btn)
        }
    }
}

// MARK: - Foot Card

final class FootCardView: AmuxView {
    private let frosted: FrostedView
    private let titleLabel: AmuxLabel
    private let detailLabel: ExplainLabel

    init(kind: String, title: String, detail: String, design: Design = .app) {
        self.frosted = FrostedView(finish: .panel, cornerRadius: design.metrics.floatRadius, design: design)
        self.titleLabel = AmuxLabel(title, role: .bodyEmphasis, ink: design.ink, lines: 0, design: design)
        self.detailLabel = ExplainLabel(detail, design: design)
        super.init(design: design)
        translatesAutoresizingMaskIntoConstraints = false
        addPinnedSubview(frosted)

        let icon = AmuxIconView(.circleAlert, size: 20, tint: design.accent.uiColor)
        detailLabel.isHidden = detail.isEmpty
        let words = VStackView(spacing: 3, alignment: .leading, arrangedSubviews: [titleLabel, detailLabel])
        let row = HStackView(
            spacing: 10,
            alignment: .top,
            insets: UIEdgeInsets(top: 16, left: 16, bottom: 16, right: 16),
            arrangedSubviews: [icon, words]
        )
        frosted.contentView.addPinnedSubview(row)
        update(kind: kind, title: title, detail: detail)
    }

    func update(kind: String, title: String, detail: String) {
        titleLabel.text = title
        detailLabel.text = detail
        detailLabel.isHidden = detail.isEmpty
        setAmuxReport("chat.foot.\(kind)", label: title, value: ChatWords.withoutCodeMarks(detail))
    }
}

// MARK: - Core-backed composer text field

/// Reaches the active composer text view from outside: commits IME composition
/// before a button press, reports caret position, and removes chips by index.
@MainActor
final class CoreComposerHandle {
    fileprivate weak var view: CoreComposerTextView?

    func finish() { view?.finish() }
    func remove(at index: Int) { view?.remove(at: index) }
    func caret() -> UInt32? { view?.caret() }
}

/// An attachment chip backed by `AmuxAppCore.Chip` and conforming to `FilePiece`
/// so `CoreField` round-trips its `FileId` across every edit.
@MainActor
final class CoreFileChip: NSTextAttachment, FilePiece, @unchecked Sendable {
    let chip: Chip
    var file: FileId { chip.file }
    let below: CGFloat
    private let height: CGFloat
    private let style: ChipStyle
    private let bytes: @MainActor (BlobRef) -> Data?
    private let name: NSAttributedString
    private let detail: NSAttributedString
    private let natural: CGFloat
    private let detailWidth: CGFloat

    init(_ chip: Chip, style: ChipStyle, bytes: @escaping @MainActor (BlobRef) -> Data?) {
        self.chip = chip
        self.style = style
        self.bytes = bytes
        height = ceil(style.words.ascender - style.words.descender)
        below = ceil(-style.words.descender)
        let parts = ChatWords.chipParts(chip.view)
        let middle = NSMutableParagraphStyle()
        middle.lineBreakMode = .byTruncatingMiddle
        name = NSAttributedString(
            string: parts.name.split(whereSeparator: \.isNewline).joined(separator: " "),
            attributes: [.font: style.name, .foregroundColor: style.ink, .paragraphStyle: middle])
        detail = NSAttributedString(string: parts.detail, attributes: [.font: style.detail, .foregroundColor: style.faint])
        detailWidth = detail.length == 0 ? 0 : ceil(detail.size().width) + 5
        let lead = height + 1
        natural = lead + ceil(name.size().width) + detailWidth + height
        super.init(data: nil, ofType: nil)
        accessibilityLabel = ChatWords.chip(chip.view)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not kept in an archive") }

    func cross(in box: CGRect) -> CGRect {
        CGRect(x: box.maxX - height, y: box.minY, width: height, height: box.height)
    }

    override func attachmentBounds(
        for textContainer: NSTextContainer?, proposedLineFragment lineFrag: CGRect, glyphPosition position: CGPoint,
        characterIndex charIndex: Int
    ) -> CGRect {
        let room = max(60, lineFrag.width - 2 * (textContainer?.lineFragmentPadding ?? 0))
        return CGRect(x: 0, y: -below, width: min(natural, room), height: height)
    }

    override func image(
        forBounds imageBounds: CGRect, textContainer: NSTextContainer?, characterIndex charIndex: Int
    ) -> UIImage? {
        let redraw = CoreChipRedraw(textContainer?.layoutManager, at: charIndex)
        nonisolated(unsafe) let attachment = self
        return MainActor.assumeIsolated { attachment.draw(imageBounds.size, ready: redraw.callAsFunction) }
    }

    @MainActor
    private func draw(_ size: CGSize, ready: @escaping @MainActor () -> Void) -> UIImage {
        let traits = UITraitCollection.current
        let format = UIGraphicsImageRendererFormat.preferred()
        format.scale = traits.displayScale > 0 ? traits.displayScale : 3
        format.opaque = false
        var picture: CGImage?
        if let blob = chip.view.pictured { picture = Thumbnail.picture(blob, bytes: bytes, ready: ready) }
        return UIGraphicsImageRenderer(size: size, format: format).image { _ in
            traits.performAsCurrent {
                let frame = CGRect(origin: .zero, size: size)
                let shape = UIBezierPath(roundedRect: frame.insetBy(dx: 0.5, dy: 0.5), cornerRadius: 6)
                style.fill.setFill()
                shape.fill()
                style.border.setStroke()
                shape.lineWidth = 1
                shape.stroke()
                let well = CGRect(x: 0, y: 0, width: height, height: height)
                if let picture {
                    let side = height - 6
                    let box = CGRect(x: 3, y: 3, width: side, height: side)
                    ChipDrawing.fill(box, with: picture, radius: 3)
                } else {
                    ChipDrawing.symbol(
                        ChatWords.chipGlyph(chip.view), size: min(13, height * 0.55), in: well, tint: style.muted)
                }
                let words = CGRect(
                    x: height + 1, y: 0, width: max(0, size.width - height - 1 - height - detailWidth),
                    height: size.height)
                ChipDrawing.words(name, font: style.name, in: words, capsOf: style.name)
                if detail.length > 0 {
                    ChipDrawing.words(
                        detail, font: style.detail,
                        in: CGRect(x: words.maxX + 5, y: 0, width: detailWidth - 5, height: size.height),
                        capsOf: style.name)
                }
                ChipDrawing.symbol(.x, size: min(10, height * 0.42), in: cross(in: frame), tint: style.muted)
            }
        }
    }
}

private final class CoreChipRedraw: @unchecked Sendable {
    private weak var manager: NSLayoutManager?
    private let at: Int

    init(_ manager: NSLayoutManager?, at: Int) {
        self.manager = manager
        self.at = at
    }

    @MainActor func callAsFunction() {
        manager?.invalidateDisplay(forCharacterRange: NSRange(location: at, length: 1))
    }
}

@MainActor
final class CoreComposerTextView: UITextView, UITextViewDelegate {
    var phone: PhoneDoing
    var chipsMoved: ([DraftChipPlace]) -> Void = { _ in }
    var focusChanged: (Bool) -> Void = { _ in }
    var heightChanged: (() -> Void)?
    var placeholder = "" {
        didSet {
            guard placeholder != oldValue else { return }
            placeholderLabel.text = placeholder
            accessibilityLabel = placeholder
        }
    }
    var wantsFocus = false {
        didSet { DispatchQueue.main.async { [weak self] in self?.takeFocus() } }
    }

    private var chat: ChatMirror
    private var coreField: CoreField!
    private var lastRev: UInt64?
    private let undos = UndoManager()
    private let words = NSTextStorage()
    private let manager = NSLayoutManager()
    private let container = NSTextContainer(size: CGSize(width: 100, height: CGFloat.greatestFiniteMagnitude))
    private let placeholderLabel = UILabel()
    private var styled: (design: String, category: UIContentSizeCategory)?
    private var plain: [NSAttributedString.Key: Any] = [:]
    private var design: Design
    private var contentSizeCategory: UIContentSizeCategory = .large
    private var chipStyle: ChipStyle?
    private var reveal = false
    private var shownChips: [DraftChipPlace] = []

    private var composer: AmuxAppCore.ComposerView { chat.composerStatic }

    init(chat: ChatMirror, phone: PhoneDoing, design: Design = .app) {
        self.chat = chat
        self.phone = phone
        self.design = design
        container.lineFragmentPadding = 0
        container.widthTracksTextView = true
        manager.addTextContainer(container)
        words.addLayoutManager(manager)
        super.init(frame: .zero, textContainer: container)
        backgroundColor = .clear
        textContainerInset = UIEdgeInsets(top: Self.inset, left: 0, bottom: Self.inset, right: 0)
        isScrollEnabled = true
        alwaysBounceVertical = false
        showsVerticalScrollIndicator = true
        smartQuotesType = .no
        smartDashesType = .no
        smartInsertDeleteType = .no
        autocapitalizationType = .sentences
        dataDetectorTypes = []
        adjustsFontForContentSizeCategory = false
        delegate = self
        placeholderLabel.numberOfLines = 1
        placeholderLabel.isAccessibilityElement = false
        addSubview(placeholderLabel)
        let tap = UITapGestureRecognizer(target: self, action: #selector(tappedCross(_:)))
        crossTap.view = self
        tap.delegate = crossTap
        addGestureRecognizer(tap)
        style(design: design, category: traitCollection.preferredContentSizeCategory)
        rebuildCoreField()
        registerForTraitChanges([
            UITraitUserInterfaceStyle.self,
            UITraitPreferredContentSizeCategory.self,
        ]) { (self: Self, _) in
            self.style(design: self.design, category: self.traitCollection.preferredContentSizeCategory)
            self.manager.invalidateDisplay(forCharacterRange: NSRange(location: 0, length: self.words.length))
        }
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not drawn from a nib") }

    static let inset: CGFloat = 3

    override var undoManager: UndoManager? { undos }

    override var accessibilityValue: String? {
        get { words.length == 0 ? super.accessibilityValue : wordsWithChips(words) }
        set { super.accessibilityValue = newValue }
    }

    private func rebuildCoreField() {
        coreField = CoreField(
            self, plain: plain,
            piece: { [unowned self] file in makePiece(file) },
            given: { [unowned self] in composer.field },
            typed: { [unowned self] words, rev in write(.typed(words: words, rev: rev)) })
        lastRev = composer.field?.rev
        if markedTextRange == nil { restyle() }
        resized()
    }

    private func makePiece(_ file: FileId) -> any FilePiece {
        guard let style = chipStyle else { preconditionFailure("style not initialized") }
        let chip = composer.chips.first(where: { $0.file == file })
            ?? Chip(file: file, view: .empty, attaching: false)
        return CoreFileChip(chip, style: style) { [weak self] blob in
            self?.phone.blob(blob.hash)
        }
    }

    func bind(_ next: ChatMirror) {
        if chat !== next {
            let switched = chat.id != next.id
            coreField.finish()
            chat = next
            if switched { undos.removeAllActions() }
            lastRev = nil
            coreField.reset()
        }
        level()
    }

    func level() {
        let rev = composer.field?.rev
        coreField.level()
        let revChanged = rev != lastRev
        if revChanged {
            lastRev = rev
            if markedTextRange == nil { restyle() }
            resized()
        }
        guard markedTextRange == nil, let style = chipStyle else { return }
        var chipUpdated = false
        words.enumerateAttribute(.attachment, in: NSRange(location: 0, length: words.length)) { value, range, _ in
            guard let shown = value as? CoreFileChip,
                let chip = composer.chips.first(where: { $0.file == shown.file }), chip != shown.chip
            else { return }
            let replacement = CoreFileChip(chip, style: style) { [weak self] blob in
                self?.phone.blob(blob.hash)
            }
            words.addAttribute(.attachment, value: replacement, range: range)
            chipUpdated = true
        }
        if chipUpdated { setNeedsLayout() }
    }

    func finish() { coreField.finish() }

    func caret() -> UInt32 {
        coreField.finish()
        if selectedRange.length > 0 { replace(selectedRange, with: NSAttributedString()) }
        return coreField.caret
    }

    private func write(_ what: MessageAct) {
        phone.act(.composer(chat.id, .write(what)))
    }

    func textViewDidChange(_ textView: UITextView) { changed() }

    private func changed() {
        if markedTextRange == nil { restyle() }
        coreField.edited()
        let rev = composer.field?.rev
        if rev != lastRev {
            lastRev = rev
            if markedTextRange == nil { restyle() }
        }
        resized()
    }

    private func resized() {
        placeholderLabel.isHidden = words.length > 0
        reveal = true
        heightChanged?()
        setNeedsLayout()
    }

    // MARK: - Styling

    func style(design: Design, category: UIContentSizeCategory) {
        guard styled.map({ $0.design != design.name || $0.category != category }) ?? true else { return }
        styled = (design.name, category)
        self.design = design
        self.contentSizeCategory = category
        let traits = UITraitCollection(preferredContentSizeCategory: category)
        let font = design.uiFont(.body, traits: traits)
        let paragraph = NSMutableParagraphStyle()
        paragraph.lineSpacing = 3
        plain = [.font: font, .foregroundColor: design.ink.uiColor, .paragraphStyle: paragraph]
        chipStyle = ChipStyle(
            words: font, ink: design.ink.uiColor, muted: design.inkMuted.uiColor, faint: design.inkFaint.uiColor,
            fill: design.raised.uiColor, border: design.hairline.uiColor, waiting: design.sunken.uiColor)
        tintColor = design.accent.uiColor
        placeholderLabel.font = font
        placeholderLabel.textColor = design.inkFaint.uiColor
        if coreField != nil { rebuildCoreField() }
        typingAttributes = plain
        heightChanged?()
        setNeedsLayout()
    }

    private func restyle() {
        var at = 0
        words.beginEditing()
        for run in draftRuns(text: words.string) {
            let start = max(Int(run.start), at)
            let end = min(Int(run.end), words.length)
            guard start < end else { continue }
            if at < start { applyStyle(NSRange(location: at, length: start - at), plain) }
            applyStyle(NSRange(location: start, length: end - start), plain.merging(inkStyle(run.ink)) { $1 })
            at = end
        }
        if at < words.length { applyStyle(NSRange(location: at, length: words.length - at), plain) }
        words.endEditing()
        typingAttributes = plain
    }

    private func applyStyle(_ range: NSRange, _ wanted: [NSAttributedString.Key: Any]) {
        var at = range.location
        while at < NSMaxRange(range) {
            var same = NSRange()
            let has = words.attributes(at: at, longestEffectiveRange: &same, in: range)
            let differs = wanted.contains { key, value in
                (has[key] as? NSObject)?.isEqual(value) != true
            }
            if differs { words.addAttributes(wanted, range: same) }
            at = NSMaxRange(same)
        }
    }

    private func inkStyle(_ ink: DraftInk) -> [NSAttributedString.Key: Any] {
        var out: [NSAttributedString.Key: Any] = [:]
        if ink.mark || ink.rail {
            out[.foregroundColor] = design.inkFaint.uiColor
        } else if ink.code || ink.quote {
            out[.foregroundColor] = design.inkMuted.uiColor
        }
        let weight: UIFont.Weight = ink.bold ? .semibold : .regular
        let traits = UITraitCollection(preferredContentSizeCategory: contentSizeCategory)
        if ink.code {
            out[.font] = design.uiCode(
                beside: .body, traits: traits, weight: weight, italic: ink.italic)
        } else if ink.bold || ink.italic {
            out[.font] = design.uiFont(.body, traits: traits, weight: weight, italic: ink.italic)
        }
        return out
    }

    // MARK: - Layout

    private var lineHeight: CGFloat {
        let font = plain[.font] as? UIFont ?? .preferredFont(forTextStyle: .body)
        return font.lineHeight + 3
    }

    func height(forWidth width: CGFloat, lines: ClosedRange<Int>) -> CGFloat {
        let inner = max(1, width - textContainerInset.left - textContainerInset.right)
        if abs(container.size.width - inner) > 0.25 {
            container.size = CGSize(width: inner, height: .greatestFiniteMagnitude)
        }
        manager.ensureLayout(for: container)
        let used = words.length == 0 ? lineHeight : max(
            manager.usedRect(for: container).maxY,
            manager.extraLineFragmentTextContainer === container ? manager.extraLineFragmentRect.maxY : 0)
        let line = lineHeight
        let clamped = min(max(used, line * CGFloat(lines.lowerBound)), line * CGFloat(lines.upperBound))
        return ceil(clamped + textContainerInset.top + textContainerInset.bottom)
    }

    private var lastHeight: CGFloat = 0

    override func caretRect(for position: UITextPosition) -> CGRect {
        var caret = super.caretRect(for: position)
        let font = (typingAttributes[.font] as? UIFont) ?? font
        if let font { caret.size.height = min(caret.height, ceil(font.lineHeight)) }
        return caret
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        placeholderLabel.frame = CGRect(
            x: textContainerInset.left, y: textContainerInset.top,
            width: max(0, bounds.width - textContainerInset.left - textContainerInset.right), height: lineHeight)
        if abs(bounds.height - lastHeight) > 0.5 {
            lastHeight = bounds.height
            reveal = true
        }
        if reveal {
            reveal = false
            revealCaret()
        }
        tellChips()
    }

    private func revealCaret() {
        guard bounds.height > 0 else { return }
        manager.ensureLayout(for: container)
        let content = manager.usedRect(for: container).maxY + textContainerInset.top + textContainerInset.bottom
        if content <= bounds.height + 0.5 {
            if contentOffset != .zero { contentOffset = .zero }
            return
        }
        guard let range = selectedTextRange else { return }
        let caret = caretRect(for: range.end)
        guard !caret.isNull, !caret.isInfinite else { return }
        let low = caret.maxY + textContainerInset.bottom - bounds.height
        let high = caret.minY - textContainerInset.top
        var y = contentOffset.y
        if y < low { y = low }
        if y > high { y = high }
        y = min(max(0, y), max(0, contentSize.height - bounds.height))
        if abs(y - contentOffset.y) > 0.5 { contentOffset.y = y }
    }

    private func tellChips() {
        var places: [DraftChipPlace] = []
        let shown = bounds
        words.enumerateAttribute(.attachment, in: NSRange(location: 0, length: words.length)) { value, range, _ in
            guard let chip = value as? CoreFileChip else { return }
            let glyph = manager.glyphIndexForCharacter(at: range.location)
            let box = manager.attachmentBox(forGlyph: glyph, below: chip.below)
                .offsetBy(dx: textContainerInset.left, dy: textContainerInset.top)
            guard box.intersects(shown) else { return }
            let seen = box.offsetBy(dx: -contentOffset.x, dy: -contentOffset.y)
            places.append(DraftChipPlace(
                at: range.location, label: ChatWords.chip(chip.chip.view), frame: seen, cross: chip.cross(in: seen)))
        }
        guard places != shownChips else { return }
        shownChips = places
        accessibilityCustomActions = places.map { place in
            UIAccessibilityCustomAction(name: String(localized: "Remove \(place.label)")) { [weak self] _ in
                self?.remove(at: place.at)
                return true
            }
        }
        let told = chipsMoved
        DispatchQueue.main.async { told(places) }
    }

    func scrollViewDidScroll(_ scrollView: UIScrollView) { tellChips() }

    // MARK: - Focus

    override func didMoveToWindow() {
        super.didMoveToWindow()
        takeFocus()
    }

    private func takeFocus() {
        guard window != nil else { return }
        if wantsFocus, !isFirstResponder {
            _ = becomeFirstResponder()
        } else if !wantsFocus, isFirstResponder {
            _ = resignFirstResponder()
        }
    }

    func textViewDidBeginEditing(_ textView: UITextView) { focusChanged(true) }
    func textViewDidEndEditing(_ textView: UITextView) { focusChanged(false) }

    // MARK: - Chips & Editing

    func replace(_ range: NSRange, with text: NSAttributedString) {
        let removed = words.attributedSubstring(from: range)
        let selection = selectedRange
        undos.registerUndo(withTarget: self) { view in
            view.replace(NSRange(location: range.location, length: text.length), with: removed)
            view.selectedRange = selection
        }
        inputDelegate?.textWillChange(self)
        words.replaceCharacters(in: range, with: text)
        inputDelegate?.textDidChange(self)
        selectedRange = NSRange(location: range.location + text.length, length: 0)
        changed()
    }

    func remove(at index: Int) {
        guard index < words.length, words.attribute(.attachment, at: index, effectiveRange: nil) is CoreFileChip
        else { return }
        replace(NSRange(location: index, length: 1), with: NSAttributedString())
    }

    private final class CrossTap: NSObject, UIGestureRecognizerDelegate {
        weak var view: CoreComposerTextView?

        func gestureRecognizerShouldBegin(_ recognizer: UIGestureRecognizer) -> Bool {
            MainActor.assumeIsolated {
                guard let view else { return false }
                return view.crossHit(recognizer.location(in: view)) != nil
            }
        }
    }

    private let crossTap = CrossTap()

    fileprivate func crossHit(_ point: CGPoint) -> Int? {
        guard manager.numberOfGlyphs > 0 else { return nil }
        let inContainer = CGPoint(x: point.x - textContainerInset.left, y: point.y - textContainerInset.top)
        let glyph = manager.glyphIndex(for: inContainer, in: container)
        let at = manager.characterIndexForGlyph(at: glyph)
        guard at < words.length,
            let chip = words.attribute(.attachment, at: at, effectiveRange: nil) as? CoreFileChip
        else { return nil }
        let box = manager.attachmentBox(forGlyph: glyph, below: chip.below)
        guard box.insetBy(dx: 0, dy: -6).contains(inContainer) else { return nil }
        let cross = chip.cross(in: box).insetBy(dx: -6, dy: -8)
        return cross.contains(inContainer) ? at : nil
    }

    @objc private func tappedCross(_ recognizer: UITapGestureRecognizer) {
        guard let at = crossHit(recognizer.location(in: self)) else { return }
        remove(at: at)
    }

    // MARK: - Paste & Copy

    var pasteboard = UIPasteboard.general

    override func canPerformAction(_ action: Selector, withSender sender: Any?) -> Bool {
        if action == #selector(paste(_:)) { return pasteboard.hasStrings || pasteboard.hasImages }
        return super.canPerformAction(action, withSender: sender)
    }

    override func paste(_ sender: Any?) {
        if let pasted = pasteboard.string {
            let said = pasted
                .replacingOccurrences(of: "\r\n", with: "\n")
                .replacingOccurrences(of: "\r", with: "\n")
                .filter { $0 != "\u{FFFC}" }
            if pastesAsAttachment(pasted: said) {
                let before = words.string as NSString
                let loc = min(selectedRange.location, before.length)
                if loc > 0 {
                    let prev = UnicodeScalar(before.character(at: loc - 1))
                    if let prev, !CharacterSet.whitespacesAndNewlines.contains(prev) {
                        insertText(" ")
                    }
                }
                write(.attachText(text: said, at: caret()))
                level()
                let after = words.string as NSString
                let end = min(selectedRange.location, after.length)
                let needsTrail = end >= after.length || (UnicodeScalar(after.character(at: end)).map {
                    !CharacterSet.whitespacesAndNewlines.contains($0)
                } ?? true)
                if needsTrail {
                    insertText(" ")
                }
            } else {
                insertText(said)
            }
        } else if let picture = pasteboard.image, let png = picture.pngData() {
            let picked = phone.picked.bytes(png, name: freshName(), mime: "image/png")
            write(.attach(files: [picked], at: caret()))
            level()
        }
    }

    private func freshName() -> String {
        let taken = Set(composer.chips.compactMap { $0.view.pictured?.name })
        let name = String(localized: "Pasted image")
        return ([name + ".png"] + (2...max(2, taken.count + 2)).map { "\(name) \($0).png" })
            .first { !taken.contains($0) } ?? name + ".png"
    }

    override func copy(_ sender: Any?) {
        let text = words.attributedSubstring(from: selectedRange)
        guard text.length > 0 else { return }
        pasteboard.string = wordsWithChips(text)
    }

    override func cut(_ sender: Any?) {
        guard selectedRange.length > 0 else { return }
        copy(sender)
        replace(selectedRange, with: NSAttributedString())
    }

    private func wordsWithChips(_ text: NSAttributedString) -> String {
        var out = ""
        text.enumerateAttribute(.attachment, in: NSRange(location: 0, length: text.length)) { value, range, _ in
            if let chip = value as? CoreFileChip {
                out += "[\(ChatWords.chipParts(chip.chip.view).name)]"
            } else {
                out += (text.string as NSString).substring(with: range)
            }
        }
        return NativeText.asWritten(out)
    }
}
