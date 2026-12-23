import AmuxAppCore
import AmuxValues
import AmuxWords
import AppKit

/// The confirmation before a device is unpaired, as a sheet on the window.
///
/// It leads with what the other device loses, since a lost phone is why most
/// people are here. It stays up until the device is gone from the list, and
/// says so when that fails: somebody who unpairs a lost phone has to know
/// whether it worked.
final class UnpairSheetView: MacView {
    private let desk: DeskDoing
    private var question: UnpairQuestion

    private let iconBadge = MacSurfaceView(
        fill: Palette.nsText.withAlphaComponent(0.065),
        cornerRadius: Radius.well
    )
    private let iconView: MacIconView
    private let titleLabel = MacLabel("", size: .title, weight: .semibold, color: Palette.nsText, lines: 0)
    private let losingLabel = MacLabel("", size: .body, color: Palette.nsTextSecondary, lines: 0)
    private let othersTick = OthersTickView(what: .unpair)
    private let failedLabel = MacLabel("", size: .body, color: Palette.nsFailure, lines: 0, selectable: true)
    private let spinner = NSProgressIndicator()
    private let cancelButton = MacPillButton("Cancel", style: .quiet)
    private let unpairButton = MacPillButton("Unpair", style: .prominentDestructive)

    init(question: UnpairQuestion, desk: DeskDoing) {
        self.question = question
        self.desk = desk
        self.iconView = MacIconView(
            HostWords.symbol(question.platform),
            size: 18,
            tint: Palette.nsTextSecondary,
            optical: false
        )
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        widthAnchor.constraint(equalToConstant: 440).isActive = true

        iconBadge.constrainSize(width: 36, height: 36)
        iconBadge.addSubview(iconView)
        iconView.center(in: iconBadge)

        othersTick.onToggle = { [weak self] on in
            guard let self else { return }
            self.desk.press(on ? self.question.turnOn : self.question.turnOff)
        }

        let textStack = MacVStackView(
            spacing: 6,
            alignment: .leading,
            arrangedSubviews: [titleLabel, losingLabel, othersTick, failedLabel]
        )
        textStack.setCustomSpacing(14, after: losingLabel)
        textStack.setCustomSpacing(10, after: othersTick)
        textStack.setContentHuggingPriority(.defaultLow, for: .horizontal)
        textStack.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        titleLabel.pinHorizontal(to: textStack)
        losingLabel.pinHorizontal(to: textStack)
        othersTick.pinHorizontal(to: textStack)
        failedLabel.pinHorizontal(to: textStack)

        let topRow = MacHStackView(spacing: 14, alignment: .top, arrangedSubviews: [iconBadge, textStack])

        spinner.translatesAutoresizingMaskIntoConstraints = false
        spinner.style = .spinning
        spinner.controlSize = .small
        spinner.setAccessibilityLabel("Unpairing")

        let spacer = NSView()
        spacer.translatesAutoresizingMaskIntoConstraints = false
        spacer.setContentHuggingPriority(.defaultLow, for: .horizontal)

        cancelButton.onClick = { [weak self] in
            guard let self else { return }
            self.desk.press(self.question.cancel)
        }
        unpairButton.onClick = { [weak self] in
            guard let self else { return }
            self.desk.press(self.question.unpair)
        }

        let buttonRow = MacHStackView(
            spacing: 8,
            alignment: .centerY,
            arrangedSubviews: [spinner, spacer, cancelButton, unpairButton]
        )

        let root = MacVStackView(
            spacing: 18,
            alignment: .leading,
            insets: NSEdgeInsets(top: 20, left: 20, bottom: 20, right: 20),
            arrangedSubviews: [topRow, buttonRow]
        )
        addPinnedSubview(root)
        topRow.pinHorizontal(to: root, leading: 20, trailing: 20)
        buttonRow.pinHorizontal(to: root, leading: 20, trailing: 20)

        update(question: question)
        applyAppearance()
    }

    func update(question: UnpairQuestion) {
        self.question = question
        let name = PlaceNames.host(question.name)
        iconView.glyph = .icon(HostWords.symbol(question.platform))
        titleLabel.stringValue = "Unpair \(name)?"
        losingLabel.stringValue = losing(name)

        let othersOffer = question.othersToo ? question.turnOff : question.turnOn
        othersTick.update(
            what: .unpair,
            names: question.others,
            on: question.othersToo,
            enabled: othersOffer.ready != nil,
            help: othersOffer.why.map(ChatWords.why)
        )

        if let failed = question.failed {
            failedLabel.stringValue =
                switch failed {
                case .lost: "No answer came, so it may be unpaired already."
                case .notRunning, .said: "It’s still paired: \(NotTakenWords.why(failed))"
                }
            failedLabel.isHidden = false
        } else {
            failedLabel.isHidden = true
        }

        let working = question.unpair.working
        spinner.isHidden = !working
        if working {
            spinner.startAnimation(nil)
        } else {
            spinner.stopAnimation(nil)
        }

        cancelButton.isHidden = !question.cancel.shown
        cancelButton.isEnabled = question.cancel.ready != nil
        cancelButton.toolTip = question.cancel.why.map(ChatWords.why)

        unpairButton.title = question.failed == nil ? "Unpair" : "Try Again"
        unpairButton.isHidden = !question.unpair.shown
        unpairButton.isEnabled = question.unpair.ready != nil
        unpairButton.toolTip = question.unpair.why.map(ChatWords.why)
    }

    override func applyAppearance() {
        super.applyAppearance()
        layer?.backgroundColor = resolvedCGColor(Palette.nsRaised)
    }

    override func performKeyEquivalent(with event: NSEvent) -> Bool {
        let mods = event.modifierFlags.intersection(.deviceIndependentFlagsMask)
        if (event.keyCode == 53 && mods.isEmpty) || (mods == .command && event.charactersIgnoringModifiers == ".") {
            if question.cancel.ready != nil {
                desk.press(question.cancel)
                return true
            }
        }
        return super.performKeyEquivalent(with: event)
    }

    override func cancelOperation(_ sender: Any?) {
        if question.cancel.ready != nil {
            desk.press(question.cancel)
        }
    }

    /// What it takes away from the other device first.
    private func losing(_ name: String) -> String {
        let reach =
            HostWords.runsAgents(question.platform)
            ? "\(name) can no longer reach this Mac, and its agents leave your list."
            : "\(name) can no longer reach this Mac."
        return "\(reach) To undo this, pair again."
    }
}

/// Why something done to a device was not done, as a person reads it.
enum NotTakenWords {
    static func why(_ why: NotTaken) -> String {
        switch why {
        case .notRunning: "The device couldn’t be reached."
        case .lost: "The answer was lost, so it may have been done."
        case .said(let words): words
        }
    }
}
