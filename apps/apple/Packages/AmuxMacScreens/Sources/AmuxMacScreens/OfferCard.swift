import AmuxAppCore
import AmuxValues
import AmuxWords
import AppKit
import QuartzCore

/// What home offers next, one at a time at the foot of the agent list:
/// starting an agent from the phone just paired, then the trial. Each shows
/// what it gives on a phone, above its words. It goes for good with its
/// cross.
final class OfferCardView: MacView {
    private let desk: DeskDoing
    private var card: HomeCard
    private var pictured: Bool
    private var dismissOffer: Offer
    private var openTrialOffer: Offer

    private let surface = MacSurfaceView(
        fill: Palette.nsCard,
        border: Palette.nsLine,
        borderWidth: 1,
        cornerRadius: Radius.card,
        clipsToBounds: true
    )
    private let pictureSlot = NSView()
    private var pictureView: NSView?
    private let bodyStack = MacVStackView(spacing: 0, alignment: .leading)
    private var bodyTopConstraint: NSLayoutConstraint!
    private var titleTrailingConstraint: NSLayoutConstraint!

    private let titleLabel = MacLabel("", size: .body, weight: .semibold, color: Palette.nsText, lines: 0)
    private let detailLabel = MacLabel("", size: .meta, color: Palette.nsTextSecondary, lines: 0)
    private let trialButton = MacPillButton("", style: .prominent)
    private let chargedLabel = MacLabel(
        "Nothing is charged today.",
        size: .caption,
        color: Palette.nsTextTertiary,
        lines: 0,
        alignment: .center
    )
    private let dismissButton: MacButton

    init(card: HomeCard, pictured: Bool = true, dismiss: Offer, openTrial: Offer, desk: DeskDoing) {
        self.card = card
        self.pictured = pictured
        self.dismissOffer = dismiss
        self.openTrialOffer = openTrial
        self.desk = desk

        let closeIcon = MacIconView(.x, size: 12, tint: Palette.nsTextTertiary, optical: false)
        let closeHolder = NSView()
        closeHolder.translatesAutoresizingMaskIntoConstraints = false
        closeHolder.addSubview(closeIcon)
        closeIcon.center(in: closeHolder)
        self.dismissButton = MacButton(label: "Dismiss", help: "Dismiss", cornerRadius: 6, content: closeHolder)

        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false

        addPinnedSubview(surface)

        pictureSlot.translatesAutoresizingMaskIntoConstraints = false
        pictureSlot.setAccessibilityElement(false)

        let titleContainer = NSView()
        titleContainer.translatesAutoresizingMaskIntoConstraints = false
        titleContainer.addSubview(titleLabel)
        titleTrailingConstraint = titleLabel.trailingAnchor.constraint(equalTo: titleContainer.trailingAnchor)
        NSLayoutConstraint.activate([
            titleLabel.topAnchor.constraint(equalTo: titleContainer.topAnchor),
            titleLabel.leadingAnchor.constraint(equalTo: titleContainer.leadingAnchor),
            titleTrailingConstraint,
            titleLabel.bottomAnchor.constraint(equalTo: titleContainer.bottomAnchor),
        ])

        trialButton.onClick = { [weak self] in
            guard let self else { return }
            self.desk.press(self.openTrialOffer)
        }

        bodyStack.addArrangedSubview(titleContainer)
        bodyStack.addArrangedSubview(detailLabel)
        bodyStack.addArrangedSubview(trialButton)
        bodyStack.addArrangedSubview(chargedLabel)
        bodyStack.setCustomSpacing(4, after: titleContainer)
        bodyStack.setCustomSpacing(11, after: detailLabel)
        bodyStack.setCustomSpacing(7, after: trialButton)

        titleContainer.pinHorizontal(to: bodyStack)
        detailLabel.pinHorizontal(to: bodyStack)
        trialButton.pinHorizontal(to: bodyStack)
        chargedLabel.pinHorizontal(to: bodyStack)

        let bodyHolder = NSView()
        bodyHolder.translatesAutoresizingMaskIntoConstraints = false
        bodyHolder.addSubview(bodyStack)
        bodyTopConstraint = bodyStack.topAnchor.constraint(equalTo: bodyHolder.topAnchor, constant: pictured ? 8 : 11)
        NSLayoutConstraint.activate([
            bodyTopConstraint,
            bodyStack.leadingAnchor.constraint(equalTo: bodyHolder.leadingAnchor, constant: 12),
            bodyStack.trailingAnchor.constraint(equalTo: bodyHolder.trailingAnchor, constant: -12),
            bodyStack.bottomAnchor.constraint(equalTo: bodyHolder.bottomAnchor, constant: -12),
        ])

        let mainStack = MacVStackView(spacing: 0, alignment: .leading, arrangedSubviews: [pictureSlot, bodyHolder])
        surface.addPinnedSubview(mainStack)
        pictureSlot.pinHorizontal(to: mainStack)
        bodyHolder.pinHorizontal(to: mainStack)

        dismissButton.constrainSize(width: 22, height: 22)
        dismissButton.onClick = { [weak self] in
            guard let self else { return }
            self.desk.press(self.dismissOffer)
        }
        surface.addSubview(dismissButton)
        NSLayoutConstraint.activate([
            dismissButton.topAnchor.constraint(equalTo: surface.topAnchor, constant: 5),
            dismissButton.trailingAnchor.constraint(equalTo: surface.trailingAnchor, constant: -5),
        ])

        update(card: card, pictured: pictured, dismiss: dismiss, openTrial: openTrial)
    }

    func update(card: HomeCard, pictured: Bool, dismiss: Offer, openTrial: Offer) {
        let pictureKindChanged = (self.card != card) || (self.pictured != pictured) || pictureView == nil
        self.card = card
        self.pictured = pictured
        self.dismissOffer = dismiss
        self.openTrialOffer = openTrial

        bodyTopConstraint.constant = pictured ? 8 : 11
        titleTrailingConstraint.constant = pictured ? 0 : -18
        pictureSlot.isHidden = !pictured

        if pictured && pictureKindChanged {
            pictureView?.removeFromSuperview()
            let next: NSView = switch card {
            case .tryFromPhone: PhoneStartingAgentView()
            case .trial: PhoneNotifiedView()
            }
            pictureSlot.addPinnedSubview(next)
            pictureView = next
        } else if !pictured {
            pictureView?.removeFromSuperview()
            pictureView = nil
        }

        switch card {
        case .tryFromPhone(let phone):
            titleLabel.stringValue = "Start one from \(phone)"
            detailLabel.stringValue = "Open amux there and tap\u{a0}+. The agent shows up in this list."
            trialButton.isHidden = true
            chargedLabel.isHidden = true
        case .trial(let days):
            titleLabel.stringValue = "Take your agents with you"
            detailLabel.stringValue = "Check in from your phone on any network, and get a notification when one needs you."
            let showTrial = openTrial.shown
            trialButton.title = "Try Pro Free for \(days) Days"
            trialButton.isHidden = !showTrial
            trialButton.isEnabled = openTrial.ready != nil
            trialButton.toolTip = openTrial.why.map(ChatWords.why)
            chargedLabel.isHidden = !showTrial
        }

        dismissButton.isHidden = !dismiss.shown
        dismissButton.isEnabled = dismiss.ready != nil
        dismissButton.toolTip = dismiss.why.map(ChatWords.why) ?? "Dismiss"
    }
}

/// How the phones in the pictures are drawn: an outline, cut off where the
/// rest of the phone would be, with a vertical fade mask at the cut edge.
private final class PhoneOutlineView: MacView {
    enum Cut { case top, bottom }

    static let phoneWidth: CGFloat = 178
    static let viewportHeight: CGFloat = 88
    static let margin: CGFloat = 12

    private let cut: Cut
    private let fadeContainer = MacView()
    private let maskLayer = CAGradientLayer()
    private let phoneShell = MacSurfaceView(
        fill: Palette.nsContent,
        border: Palette.nsTextQuaternary,
        borderWidth: 1.5,
        cornerRadius: 24,
        clipsToBounds: true
    )

    init(cut: Cut, screen: NSView) {
        self.cut = cut
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        constrainSize(height: Self.viewportHeight)
        setAccessibilityElement(false)

        fadeContainer.translatesAutoresizingMaskIntoConstraints = false
        fadeContainer.layer?.masksToBounds = true
        addPinnedSubview(fadeContainer)

        phoneShell.constrainSize(width: Self.phoneWidth, height: 150)
        phoneShell.addPinnedSubview(screen)
        fadeContainer.addSubview(phoneShell)

        NSLayoutConstraint.activate([
            phoneShell.centerXAnchor.constraint(equalTo: fadeContainer.centerXAnchor),
            cut == .bottom
                ? phoneShell.topAnchor.constraint(equalTo: fadeContainer.topAnchor, constant: Self.margin)
                : phoneShell.bottomAnchor.constraint(equalTo: fadeContainer.bottomAnchor, constant: -Self.margin),
        ])

        maskLayer.colors = [NSColor.clear.cgColor, NSColor.black.cgColor]
        maskLayer.locations = [0.0, 0.32]
        // In flipped layer coordinates (y = 0 at top, y = 1 at bottom):
        // cut == .bottom fades out at the bottom (1 -> 0); cut == .top fades out at the top (0 -> 1).
        if cut == .bottom {
            maskLayer.startPoint = CGPoint(x: 0.5, y: 1)
            maskLayer.endPoint = CGPoint(x: 0.5, y: 0)
        } else {
            maskLayer.startPoint = CGPoint(x: 0.5, y: 0)
            maskLayer.endPoint = CGPoint(x: 0.5, y: 1)
        }
        fadeContainer.layer?.mask = maskLayer
    }

    override func layout() {
        super.layout()
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        maskLayer.frame = fadeContainer.bounds
        CATransaction.commit()
    }
}

/// The top of a phone, the notification Pro sends arriving on it.
private final class PhoneNotifiedView: MacView {
    private let banner = MacSurfaceView(fill: Palette.nsWell, cornerRadius: 11)
    private var animatedIn = false

    override init(frame frameRect: NSRect = .zero) {
        super.init(frame: frameRect)
        translatesAutoresizingMaskIntoConstraints = false

        let notch = MacSurfaceView(fill: Palette.nsWell, cornerRadius: 4.5)
        notch.constrainSize(width: 38, height: 9)

        let icon = NSImageView()
        icon.translatesAutoresizingMaskIntoConstraints = false
        icon.image = Bundle.main.image(forResource: "AppIcon") ?? NSApplication.shared.applicationIconImage
        icon.imageScaling = .scaleProportionallyUpOrDown
        icon.constrainSize(width: 22, height: 22)

        let title = NSTextField(labelWithString: "An agent needs you")
        title.translatesAutoresizingMaskIntoConstraints = false
        title.font = NSFont.systemFont(ofSize: 10, weight: .semibold)
        title.textColor = Palette.nsText
        title.lineBreakMode = .byTruncatingTail

        let sub = NSTextField(labelWithString: "Tap to open its chat")
        sub.translatesAutoresizingMaskIntoConstraints = false
        sub.font = NSFont.systemFont(ofSize: 10, weight: .regular)
        sub.textColor = Palette.nsTextSecondary
        sub.lineBreakMode = .byTruncatingTail

        let textStack = MacVStackView(spacing: 1, alignment: .leading, arrangedSubviews: [title, sub])
        let row = MacHStackView(
            spacing: 7,
            alignment: .centerY,
            insets: NSEdgeInsets(top: 6, left: 7, bottom: 6, right: 7),
            arrangedSubviews: [icon, textStack]
        )
        banner.addPinnedSubview(row)

        let screen = MacView()
        screen.translatesAutoresizingMaskIntoConstraints = false
        let stack = MacVStackView(
            spacing: 8,
            alignment: .centerX,
            insets: NSEdgeInsets(top: 8, left: 8, bottom: 0, right: 8),
            arrangedSubviews: [notch, banner]
        )
        screen.addSubview(stack)
        NSLayoutConstraint.activate([
            stack.topAnchor.constraint(equalTo: screen.topAnchor),
            stack.leadingAnchor.constraint(equalTo: screen.leadingAnchor),
            stack.trailingAnchor.constraint(equalTo: screen.trailingAnchor),
            banner.leadingAnchor.constraint(equalTo: stack.leadingAnchor, constant: 8),
            banner.trailingAnchor.constraint(equalTo: stack.trailingAnchor, constant: -8),
        ])

        let outline = PhoneOutlineView(cut: .bottom, screen: screen)
        addPinnedSubview(outline)
    }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        guard window != nil, !animatedIn else { return }
        animatedIn = true
        guard !NSWorkspace.shared.accessibilityDisplayShouldReduceMotion, let bannerLayer = banner.layer else {
            return
        }
        let begin = CACurrentMediaTime() + 0.5

        let opacity = CABasicAnimation(keyPath: "opacity")
        opacity.fromValue = 0.0
        opacity.toValue = 1.0
        opacity.duration = 0.35
        opacity.beginTime = begin
        opacity.fillMode = .backwards

        let drop = CASpringAnimation(keyPath: "transform.translation.y")
        drop.fromValue = -18.0
        drop.toValue = 0.0
        drop.damping = 14
        drop.stiffness = 180
        drop.duration = 0.5
        drop.beginTime = begin
        drop.fillMode = .backwards

        let scale = CASpringAnimation(keyPath: "transform.scale")
        scale.fromValue = 0.92
        scale.toValue = 1.0
        scale.damping = 14
        scale.stiffness = 180
        scale.duration = 0.5
        scale.beginTime = begin
        scale.fillMode = .backwards

        bannerLayer.add(opacity, forKey: "amux.notify.opacity")
        bannerLayer.add(drop, forKey: "amux.notify.drop")
        bannerLayer.add(scale, forKey: "amux.notify.scale")
    }
}

/// The foot of a phone's agent list, its + pinging a few times: where to tap.
private final class PhoneStartingAgentView: MacView {
    private let plusBadge = MacSurfaceView(fill: Palette.nsPrimary, cornerRadius: 14)
    private let pingRing = CAShapeLayer()

    override init(frame frameRect: NSRect = .zero) {
        super.init(frame: frameRect)
        translatesAutoresizingMaskIntoConstraints = false

        let screen = MacView()
        screen.translatesAutoresizingMaskIntoConstraints = false

        let row1 = MacSurfaceView(fill: Palette.nsWell, cornerRadius: 7)
        let row2 = MacSurfaceView(fill: Palette.nsWell, cornerRadius: 7)
        let row3 = MacSurfaceView(fill: Palette.nsWell, cornerRadius: 7)
        row1.constrainSize(height: 24)
        row2.constrainSize(height: 24)
        row3.constrainSize(height: 24)

        let row3Holder = NSView()
        row3Holder.translatesAutoresizingMaskIntoConstraints = false
        row3Holder.addSubview(row3)
        NSLayoutConstraint.activate([
            row3.topAnchor.constraint(equalTo: row3Holder.topAnchor),
            row3.leadingAnchor.constraint(equalTo: row3Holder.leadingAnchor),
            row3.trailingAnchor.constraint(equalTo: row3Holder.trailingAnchor, constant: -48),
            row3.bottomAnchor.constraint(equalTo: row3Holder.bottomAnchor),
        ])

        let rows = MacVStackView(spacing: 6, alignment: .leading, arrangedSubviews: [row1, row2, row3Holder])
        screen.addSubview(rows)
        NSLayoutConstraint.activate([
            rows.leadingAnchor.constraint(equalTo: screen.leadingAnchor, constant: 10),
            rows.trailingAnchor.constraint(equalTo: screen.trailingAnchor, constant: -10),
            rows.bottomAnchor.constraint(equalTo: screen.bottomAnchor, constant: -20),
        ])
        row1.pinHorizontal(to: rows)
        row2.pinHorizontal(to: rows)
        row3Holder.pinHorizontal(to: rows)

        let plusHolder = MacView()
        plusHolder.translatesAutoresizingMaskIntoConstraints = false
        plusHolder.layer?.masksToBounds = false
        plusHolder.constrainSize(width: 28, height: 28)

        pingRing.fillColor = nil
        pingRing.lineWidth = 1.5
        pingRing.opacity = 0
        plusHolder.layer?.addSublayer(pingRing)

        plusBadge.constrainSize(width: 28, height: 28)
        let plusIcon = MacIconView(.plus, size: 15, tint: Palette.nsOnPrimary, optical: false)
        plusBadge.addSubview(plusIcon)
        plusIcon.center(in: plusBadge)
        plusHolder.addPinnedSubview(plusBadge)

        screen.addSubview(plusHolder)
        NSLayoutConstraint.activate([
            plusHolder.trailingAnchor.constraint(equalTo: screen.trailingAnchor, constant: -12),
            plusHolder.bottomAnchor.constraint(equalTo: screen.bottomAnchor, constant: -12),
        ])

        let outline = PhoneOutlineView(cut: .top, screen: screen)
        addPinnedSubview(outline)
        applyAppearance()
    }

    override func layout() {
        super.layout()
        let rect = CGRect(x: 0, y: 0, width: 28, height: 28)
        pingRing.frame = rect
        pingRing.path = CGPath(ellipseIn: rect.insetBy(dx: 0.75, dy: 0.75), transform: nil)
    }

    override func applyAppearance() {
        super.applyAppearance()
        pingRing.strokeColor = resolvedCGColor(Palette.nsPrimary)
    }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if window != nil {
            startPing()
        } else {
            pingRing.removeAllAnimations()
        }
    }

    private func startPing() {
        pingRing.removeAllAnimations()
        guard !NSWorkspace.shared.accessibilityDisplayShouldReduceMotion else { return }

        let scale = CABasicAnimation(keyPath: "transform.scale")
        scale.fromValue = 1.0
        scale.toValue = 1.8

        let opacity = CABasicAnimation(keyPath: "opacity")
        opacity.fromValue = 0.7
        opacity.toValue = 0.0

        let group = CAAnimationGroup()
        group.animations = [scale, opacity]
        group.duration = 1.6
        group.timingFunction = CAMediaTimingFunction(name: .easeOut)
        group.beginTime = CACurrentMediaTime() + 0.5
        group.repeatCount = 5
        pingRing.add(group, forKey: "amux.plus.ping")
    }
}
