import AmuxAppCore
import AmuxValues
import AmuxWords
import AppKit

/// The confirmation before an agent is deleted, as a sheet on the window.
///
/// It says what goes in the words the phone's confirmation uses. A system
/// dialog would not do: what it says changes once the agent's host has said
/// what the delete takes, and a dialog's words are fixed when it opens.
/// Until the answer comes the sheet says it is checking, with a spinner by
/// the buttons. When the answer is that uncommitted work goes, Delete is
/// drawn solid red.
public final class DeleteSheetView: MacView {
    private let desk: DeskDoing
    private var cancelOffer: Offer
    private var deleteOffer: Offer
    private var isChecking = false

    private let iconBadge = MacSurfaceView(
        fill: Palette.nsText.withAlphaComponent(0.065),
        cornerRadius: Radius.well
    )
    private let titleLabel = MacLabel("", size: .title, weight: .semibold, color: Palette.nsText, lines: 0)
    private let messageLabel = MacLabel("", size: .body, color: Palette.nsTextSecondary, lines: 0)
    private let spinner = NSProgressIndicator()
    private let cancelButton: MacPillButton
    private let deleteButton: MacPillButton

    public init(card: FleetCard, warning: DeleteWarning?, delete: Offer, cancel: Offer, desk: DeskDoing) {
        self.desk = desk
        self.deleteOffer = delete
        self.cancelOffer = cancel
        self.cancelButton = MacPillButton("Cancel", style: .quiet)
        self.deleteButton = MacPillButton("Delete", style: .prominentDestructive)
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        widthAnchor.constraint(equalToConstant: 440).isActive = true

        iconBadge.constrainSize(width: 36, height: 36)
        let iconView = MacIconView(.trash2, size: 18, tint: Palette.nsTextSecondary, optical: false)
        iconBadge.addSubview(iconView)
        iconView.center(in: iconBadge)

        messageLabel.setAccessibilityIdentifier("fleet.delete.message")

        let textStack = MacVStackView(spacing: 6, alignment: .leading, arrangedSubviews: [titleLabel, messageLabel])
        textStack.setContentHuggingPriority(.defaultLow, for: .horizontal)
        textStack.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        titleLabel.pinHorizontal(to: textStack)
        messageLabel.pinHorizontal(to: textStack)

        let topRow = MacHStackView(spacing: 14, alignment: .top, arrangedSubviews: [iconBadge, textStack])

        spinner.translatesAutoresizingMaskIntoConstraints = false
        spinner.style = .spinning
        spinner.controlSize = .small
        spinner.setAccessibilityLabel("Checking for uncommitted changes")

        let spacer = NSView()
        spacer.translatesAutoresizingMaskIntoConstraints = false
        spacer.setContentHuggingPriority(.defaultLow, for: .horizontal)

        cancelButton.onClick = { [weak self] in
            guard let self else { return }
            self.desk.press(self.cancelOffer)
        }
        deleteButton.onClick = { [weak self] in
            guard let self else { return }
            self.desk.press(self.deleteOffer)
        }

        let buttonRow = MacHStackView(
            spacing: 8,
            alignment: .centerY,
            arrangedSubviews: [spinner, spacer, cancelButton, deleteButton]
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

        update(card: card, warning: warning, delete: delete, cancel: cancel)
        applyAppearance()
    }

    public func update(card: FleetCard, warning: DeleteWarning?, delete: Offer, cancel: Offer) {
        deleteOffer = delete
        cancelOffer = cancel
        let checking = DeleteWords.awaitsAnswer(warning)
        isChecking = checking

        titleLabel.stringValue = "Delete \u{201C}\(card.name)\u{201D}?"
        messageLabel.attributedStringValue = Self.attributedMessage(card: card, warning: warning)

        spinner.isHidden = !checking
        if checking {
            spinner.startAnimation(nil)
        } else {
            spinner.stopAnimation(nil)
        }

        cancelButton.isHidden = !cancel.shown
        cancelButton.isEnabled = cancel.ready != nil

        deleteButton.isHidden = !delete.shown
        deleteButton.isEnabled = !checking && delete.ready != nil
        deleteButton.toolTip = checking ? "Checking what gets deleted…" : "Delete this agent"
    }

    public override func applyAppearance() {
        super.applyAppearance()
        layer?.backgroundColor = resolvedCGColor(Palette.nsRaised)
    }

    public override func performKeyEquivalent(with event: NSEvent) -> Bool {
        let mods = event.modifierFlags.intersection(.deviceIndependentFlagsMask)
        if (event.keyCode == 53 && mods.isEmpty) || (mods == .command && event.charactersIgnoringModifiers == ".") {
            if cancelOffer.ready != nil {
                desk.press(cancelOffer)
                return true
            }
        }
        return super.performKeyEquivalent(with: event)
    }

    public override func cancelOperation(_ sender: Any?) {
        if cancelOffer.ready != nil {
            desk.press(cancelOffer)
        }
    }

    /// The shared words, the branch's name in the monospaced face and
    /// kept on one line: a name like fix-scroll-jump otherwise breaks at
    /// its hyphens and reads as two words.
    private static func attributedMessage(card: FleetCard, warning: DeleteWarning?) -> NSAttributedString {
        let raw = DeleteWords.message(descendants: card.descendants, warning: warning)
        let base: [NSAttributedString.Key: Any] = [
            .font: Faces.ui(.body),
            .foregroundColor: Palette.nsTextSecondary,
        ]
        let out = NSMutableAttributedString(string: raw, attributes: base)
        guard let branch = branch(warning), !branch.isEmpty else { return out }
        let needle = "branch \(branch)"
        let nsRaw = raw as NSString
        let range = nsRaw.range(of: needle)
        guard range.location != NSNotFound else { return out }
        let prefixLength = ("branch " as NSString).length
        let branchRange = NSRange(location: range.location + prefixLength, length: range.length - prefixLength)
        let nonBreaking = branch.replacingOccurrences(of: "-", with: "\u{2011}")
        let mono = NSAttributedString(
            string: nonBreaking,
            attributes: [
                .font: Faces.mono(.callout),
                .foregroundColor: Palette.nsTextSecondary,
            ]
        )
        out.replaceCharacters(in: branchRange, with: mono)
        return out
    }

    private static func branch(_ warning: DeleteWarning?) -> String? {
        switch warning {
        case .goes(let goes)?: goes.branch
        case .checking?, .unknown?, nil: nil
        }
    }
}
