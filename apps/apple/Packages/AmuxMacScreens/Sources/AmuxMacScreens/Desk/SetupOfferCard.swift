import AmuxAppCore
import AmuxMirror
import AmuxValues
import AmuxWords
import AppKit

/// What setting up offers once its run is over, for the foot of the agent
/// list: finishing what was put off, where the first agent a phone started
/// came from, and the latest card of what to try next.
public final class SetupOfferCardView: MacView {
    private let mirror: DeskMirror
    private let desk: DeskDoing

    /// The list is tall enough for a card's picture and a few agents.
    public var pictured: Bool {
        didSet {
            if pictured != oldValue {
                setNeedsUpdateProperties()
            }
        }
    }

    private let stack = MacVStackView(spacing: 8, alignment: .leading)
    private var finishRow: FinishSettingUpRow?
    private let startedLabel = MacLabel("", size: .meta, color: Palette.nsTextSecondary, lines: 0)
    private let startedHolder = NSView()
    private var offerCard: OfferCardView?
    private var shownCardKind: HomeCard?

    public init(mirror: DeskMirror, desk: DeskDoing, pictured: Bool = true) {
        self.mirror = mirror
        self.desk = desk
        self.pictured = pictured
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false

        startedHolder.translatesAutoresizingMaskIntoConstraints = false
        startedHolder.addSubview(startedLabel)
        NSLayoutConstraint.activate([
            startedLabel.topAnchor.constraint(equalTo: startedHolder.topAnchor),
            startedLabel.leadingAnchor.constraint(equalTo: startedHolder.leadingAnchor, constant: 10),
            startedLabel.trailingAnchor.constraint(equalTo: startedHolder.trailingAnchor, constant: -10),
            startedLabel.bottomAnchor.constraint(equalTo: startedHolder.bottomAnchor),
        ])
        startedHolder.isHidden = true

        stack.addArrangedSubview(startedHolder)
        startedHolder.pinHorizontal(to: stack)

        addPinnedSubview(stack)
    }

    public override func updateProperties() {
        let pages = mirror.shared.pages
        guard let home = pages.setup?.home else {
            finishRow?.isHidden = true
            startedHolder.isHidden = true
            offerCard?.isHidden = true
            shownCardKind = nil
            return
        }

        // From the view it stands in, since this one grows and shrinks with
        // its cards.
        if home.cards.last?.card != shownCardKind { (superview ?? self).crossFade() }

        if let finish = home.finish {
            if let finishRow {
                finishRow.isHidden = false
                finishRow.update(finish: finish)
            } else {
                let row = FinishSettingUpRow(finish: finish, desk: desk)
                finishRow = row
                stack.insertArrangedSubview(row, at: 0)
                row.pinHorizontal(to: stack)
            }
        } else {
            finishRow?.isHidden = true
        }

        if let started = home.started {
            startedLabel.stringValue = "Started from \(started.device)"
            startedHolder.isHidden = false
        } else {
            startedHolder.isHidden = true
        }

        // The trial comes last and is what shows once it is offered, so leaving
        // the phone's card alone never keeps it away.
        if let card = home.cards.last {
            let openTrial = pages.account?.account.getPro ?? .hidden
            if let existing = offerCard, shownCardKind == card.card {
                existing.isHidden = false
                existing.update(card: card.card, pictured: pictured, dismiss: card.dismiss, openTrial: openTrial)
            } else {
                if let existing = offerCard {
                    stack.removeArrangedSubview(existing)
                    existing.removeFromSuperview()
                }
                let created = OfferCardView(
                    card: card.card,
                    pictured: pictured,
                    dismiss: card.dismiss,
                    openTrial: openTrial,
                    desk: desk
                )
                offerCard = created
                shownCardKind = card.card
                stack.addArrangedSubview(created)
                created.pinHorizontal(to: stack)
            }
        } else {
            offerCard?.isHidden = true
            shownCardKind = nil
        }
    }
}

/// "Finish setting up", with the steps left, until they are done or it is
/// dismissed: an ordinary row, its dismiss shown under the pointer.
private final class FinishSettingUpRow: MacView {
    private let desk: DeskDoing
    private var finish: SetupFinish
    private var isHovered = false

    private let button: MacButton
    private let stepsLabel = MacLabel("", size: .meta, color: Palette.nsTextTertiary, lines: 0)
    private let dismissButton: MacBarButton

    init(finish: SetupFinish, desk: DeskDoing) {
        self.finish = finish
        self.desk = desk

        let iconBox = NSView()
        iconBox.translatesAutoresizingMaskIntoConstraints = false
        iconBox.constrainSize(width: 18, height: 18)
        let icon = MacIconView(.listChecks, size: 15, tint: Palette.nsTextSecondary, optical: false)
        iconBox.addSubview(icon)
        icon.center(in: iconBox)

        let title = MacLabel("Finish setting up", size: .row, color: Palette.nsText, lines: 1)

        let words = MacVStackView(spacing: 1, alignment: .leading, arrangedSubviews: [title, stepsLabel])
        stepsLabel.pinHorizontal(to: words)

        // The right inset is where the dismiss shows.
        let row = MacHStackView(
            spacing: 8,
            alignment: .centerY,
            insets: NSEdgeInsets(top: 6, left: 10, bottom: 6, right: 30),
            arrangedSubviews: [iconBox, words]
        )

        self.button = MacButton(label: "Finish setting up", cornerRadius: Radius.row, content: row)
        self.dismissButton = MacBarButton(symbol: .x, help: "Don’t show again", size: 12)

        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false

        button.onClick = { [weak self] in
            guard let self else { return }
            self.desk.press(self.finish.finish)
        }
        button.onHoverChanged = { [weak self] hovered in
            guard let self else { return }
            self.isHovered = hovered
            self.syncHoverAccessories()
        }
        addPinnedSubview(button)

        dismissButton.onClick = { [weak self] in
            guard let self, let dismiss = self.finish.dismiss.ready else { return }
            self.desk.act(dismiss)
        }
        addSubview(dismissButton)
        NSLayoutConstraint.activate([
            dismissButton.trailingAnchor.constraint(equalTo: trailingAnchor, constant: -2),
            dismissButton.centerYAnchor.constraint(equalTo: centerYAnchor),
        ])

        update(finish: finish)
    }

    func update(finish: SetupFinish) {
        self.finish = finish
        let left = finish.steps.map(Self.stepLeft).joined(separator: ", ")
        stepsLabel.stringValue = left.prefix(1).uppercased() + left.dropFirst()
        button.isEnabled = finish.finish.ready != nil
        button.toolTip = finish.finish.why.map(ChatWords.why)
        syncHoverAccessories()
    }

    /// A step still to do, as the offer to finish lists it.
    private static func stepLeft(_ step: SetupStep) -> String {
        switch step {
        case .welcome: "welcome"
        case .pairPhone: "your phone"
        case .keepReachable: "staying reachable"
        case .signIn: "your account"
        case .repositories: "folders"
        case .firstAgent: "a first agent"
        }
    }

    private func syncHoverAccessories() {
        let canDismiss = finish.dismiss.ready != nil
        dismissButton.isHidden = !(isHovered && canDismiss)
    }
}
