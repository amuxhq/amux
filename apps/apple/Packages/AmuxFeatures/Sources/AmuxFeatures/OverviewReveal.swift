import AmuxCore
import AmuxDesign
import AmuxValues
import AmuxWords
import UIKit

/// How far the overview has come in over the chat, from the right: none
/// while the chat is all there is, all of it once it is open, and between
/// while a finger drags it or it leans in to show it is there. It settles
/// open past a third of the way, or on a quick flick inward, and shut the
/// same way from open.
struct OverviewReveal: Equatable {
    /// How much of it a finger holds in view; nil at rest.
    var dragged: CGFloat?
    /// How much of it shows on its own while it leans in.
    var leaning: CGFloat = 0
    var open = false

    func shown(of whole: CGFloat) -> CGFloat {
        min(max(dragged ?? (open ? whole : leaning), 0), whole)
    }

    /// Where a drag ends, given how much of the card shows, whether it was
    /// open when the finger took it, and the finger's speed inward (toward
    /// the left): flung far enough either way, else by how far it got.
    static func settles(
        open shown: CGFloat, of whole: CGFloat, wasOpen: Bool, velocity: CGFloat
    ) -> Bool {
        if velocity > 350 { return true }
        if velocity < -350 { return false }
        return shown > whole * (wasOpen ? 0.62 : 0.38)
    }
}

/// How much of the overview is on the screen at this moment, the steps of an
/// animation among them, which the state it is animating to does not say.
final class OverviewPlace {
    var shown: CGFloat = 0
}

/// When the overview leans in on its own to show it is there. It is a
/// lesson, taught where there is something to see: the first time the tab
/// appears in a chat, in no more than three chats, and never again once the
/// person has opened the overview by any way in.
struct OverviewLesson {
    static let most = 3
    private static let learnedKey = "overview.learned"
    private static let chatsKey = "overview.lessons"

    let defaults: UserDefaults

    /// Whether to lean in now, in the chat of `agent`; a yes counts as one
    /// of the times it has.
    func begins(in agent: AgentKey?) -> Bool {
        guard let agent, !defaults.bool(forKey: Self.learnedKey) else { return false }
        var chats = defaults.stringArray(forKey: Self.chatsKey) ?? []
        guard chats.count < Self.most, !chats.contains(agent.description) else { return false }
        chats.append(agent.description)
        defaults.set(chats, forKey: Self.chatsKey)
        return true
    }

    func learned() {
        guard !defaults.bool(forKey: Self.learnedKey) else { return }
        defaults.set(true, forKey: Self.learnedKey)
        defaults.removeObject(forKey: Self.chatsKey)
    }
}

/// The overview's edge, showing while something is live in the chat: a tab
/// on the right edge of the screen, over the reply box, that a finger pulls
/// the card in by. It says what is live as it arrives, then shrinks to a
/// handle in the margin. Made as the card is, because it is the card's: it
/// rides on the card's edge as the card comes in.
///
/// It takes the accent only when the person's turn has come in one of the
/// agent's subagents, and keeps it at rest.
final class OverviewTabView: AmuxView, UIGestureRecognizerDelegate {
    static let height: CGFloat = 40
    static let handle: CGFloat = 15

    var onTap: (@MainActor () -> Void)?
    var onPanChanged: (@MainActor (CGFloat) -> Void)?
    var onPanEnded: (@MainActor (CGFloat, CGFloat) -> Void)?

    private let haloLayer = CAShapeLayer()
    private let fillLayer = CAShapeLayer()
    private let strokeLayer = CAShapeLayer()
    private let clipMask = CAShapeLayer()
    private let contentClip = UIView()
    private let handleCapsule = UIView()
    private let iconView: AmuxIconView
    private let wordsLabel: AmuxLabel
    private let wordsReportView = UIView()

    private var work: LiveWork?
    private var slim: Bool = true
    private var riding: Bool = false
    private var wordsWidth: CGFloat = OverviewTabView.handle

    override init(design: Design = .app, frame: CGRect = .zero) {
        self.iconView = AmuxIconView(.info, size: 16, fixed: false, tint: design.inkMuted.uiColor)
        self.wordsLabel = AmuxLabel(
            "", role: .detail, ink: design.ink, weight: .medium, monospacedDigits: true, lines: 1, design: design)
        super.init(design: design, frame: frame)
        translatesAutoresizingMaskIntoConstraints = true
        backgroundColor = .clear
        maximumContentSizeCategory = .extraExtraLarge

        haloLayer.fillColor = nil
        haloLayer.lineWidth = 5
        layer.addSublayer(haloLayer)

        layer.addSublayer(fillLayer)

        strokeLayer.fillColor = nil
        layer.addSublayer(strokeLayer)

        contentClip.backgroundColor = .clear
        contentClip.isUserInteractionEnabled = false
        contentClip.layer.mask = clipMask
        addSubview(contentClip)

        handleCapsule.layer.cornerRadius = 1.5
        handleCapsule.isUserInteractionEnabled = false
        contentClip.addSubview(handleCapsule)

        iconView.translatesAutoresizingMaskIntoConstraints = true
        iconView.isUserInteractionEnabled = false
        contentClip.addSubview(iconView)

        wordsLabel.translatesAutoresizingMaskIntoConstraints = true
        wordsLabel.lineBreakMode = .byTruncatingMiddle
        wordsLabel.isUserInteractionEnabled = false
        wordsLabel.maximumContentSizeCategory = .extraExtraLarge
        contentClip.addSubview(wordsLabel)

        wordsReportView.isHidden = false
        wordsReportView.isUserInteractionEnabled = false
        wordsReportView.backgroundColor = .clear
        addSubview(wordsReportView)

        isAccessibilityElement = true
        accessibilityTraits = [.button]
        accessibilityIdentifier = "chat.tab"
        accessibilityLabel = String(localized: "Overview")

        let tap = UITapGestureRecognizer(target: self, action: #selector(handleTap))
        addGestureRecognizer(tap)

        let pan = UIPanGestureRecognizer(target: self, action: #selector(handlePan(_:)))
        pan.delegate = self
        addGestureRecognizer(pan)
    }

    var targetWidth: CGFloat {
        slim ? Self.handle : max(wordsWidth, Self.handle)
    }

    func update(work: LiveWork, slim: Bool, riding: Bool) {
        let changed = self.work != work || self.slim != slim || self.riding != riding
        self.work = work
        self.slim = slim
        self.riding = riding

        iconView.icon = work.icon
        wordsLabel.text = work.words
        accessibilityValue = work.words
        if !slim {
            wordsReportView.setAmuxReport("chat.tab.words", label: work.words)
        } else {
            wordsReportView.amuxReport = nil
        }

        // Measure the full width of the tab with words capped at 250 pt.
        let iconSide: CGFloat = 16
        let measured = wordsLabel.sizeThatFits(CGSize(width: 250 - 22 - 13 - iconSide - 7, height: Self.height))
        wordsWidth = min(250, ceil(22 + iconSide + 7 + measured.width + 13))

        applyAppearance()
        if changed { setNeedsLayout() }
    }

    override func applyAppearance() {
        super.applyAppearance()
        guard let work else { return }
        let needsYou = work.needsYou
        let fillColor = (needsYou ? design.accent : design.raised).uiColor.resolvedColor(with: traitCollection)
        let groundColor = design.ground.uiColor.resolvedColor(with: traitCollection)
        let hairlineColor = design.hairline.uiColor.resolvedColor(with: traitCollection)

        CATransaction.begin()
        CATransaction.setDisableActions(true)
        haloLayer.isHidden = riding
        haloLayer.strokeColor = groundColor.cgColor
        fillLayer.fillColor = fillColor.cgColor
        strokeLayer.isHidden = needsYou
        strokeLayer.strokeColor = hairlineColor.cgColor
        strokeLayer.lineWidth = 2 * design.metrics.hairline
        CATransaction.commit()

        handleCapsule.backgroundColor = needsYou
            ? design.onAccent.uiColor.withAlphaComponent(0.65)
            : design.inkFaint.uiColor.withAlphaComponent(0.75)
        iconView.tintColor = (needsYou ? design.onAccent : design.inkMuted).uiColor
        wordsLabel.textColor = (needsYou ? design.onAccent : design.ink).uiColor
        iconView.alpha = slim ? 0 : 1
        wordsLabel.alpha = slim ? 0 : 1
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        let rect = bounds
        let closedPath = Self.outlinePath(in: rect, closed: true).cgPath
        let openPath = Self.outlinePath(in: rect, closed: false).cgPath
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        haloLayer.frame = rect
        haloLayer.path = closedPath
        fillLayer.frame = rect
        fillLayer.path = closedPath
        strokeLayer.frame = rect
        strokeLayer.path = openPath
        clipMask.frame = rect
        clipMask.path = closedPath
        CATransaction.commit()

        contentClip.frame = rect
        wordsReportView.frame = rect
        handleCapsule.frame = CGRect(x: 6, y: (rect.height - 16) / 2, width: 3, height: 16)
        let iconSide: CGFloat = 16
        iconView.frame = CGRect(x: 22, y: (rect.height - iconSide) / 2, width: iconSide, height: iconSide)
        let labelX = iconView.frame.maxX + 7
        let labelW = max(0, wordsWidth - labelX - 13)
        let labelH = ceil(wordsLabel.font.lineHeight)
        wordsLabel.frame = CGRect(x: labelX, y: (rect.height - labelH) / 2, width: labelW, height: labelH)
    }

    /// Expanded touch target reaching left 29 pt, top 16 pt, bottom 8 pt so a
    /// finger finds the slim handle cleanly.
    private var expandedHitRect: CGRect {
        CGRect(
            x: bounds.minX - 29,
            y: bounds.minY - 16,
            width: bounds.width + 29,
            height: bounds.height + 24
        )
    }

    override func point(inside point: CGPoint, with event: UIEvent?) -> Bool {
        expandedHitRect.contains(point)
    }

    override var accessibilityFrame: CGRect {
        get {
            guard window != nil else { return super.accessibilityFrame }
            return UIAccessibility.convertToScreenCoordinates(expandedHitRect, in: self)
        }
        set { super.accessibilityFrame = newValue }
    }

    override func accessibilityActivate() -> Bool {
        onTap?()
        return true
    }

    @objc private func handleTap() {
        onTap?()
    }

    @objc private func handlePan(_ recognizer: UIPanGestureRecognizer) {
        let translation = recognizer.translation(in: superview ?? self)
        let velocity = recognizer.velocity(in: superview ?? self)
        let inward = -translation.x
        let inwardVelocity = -velocity.x
        switch recognizer.state {
        case .began, .changed:
            onPanChanged?(inward)
        case .ended, .cancelled:
            onPanEnded?(inward, inwardVelocity)
        default:
            break
        }
    }

    override func gestureRecognizerShouldBegin(_ gestureRecognizer: UIGestureRecognizer) -> Bool {
        guard let pan = gestureRecognizer as? UIPanGestureRecognizer else { return true }
        let v = pan.velocity(in: superview ?? self)
        return abs(v.x) > abs(v.y) && v.x < 0
    }

    private static func outlinePath(in rect: CGRect, closed: Bool) -> UIBezierPath {
        let radius = min(13, rect.height / 2)
        let path = UIBezierPath()
        path.move(to: CGPoint(x: rect.maxX, y: rect.minY))
        path.addLine(to: CGPoint(x: rect.minX + radius, y: rect.minY))
        path.addArc(
            withCenter: CGPoint(x: rect.minX + radius, y: rect.minY + radius),
            radius: radius, startAngle: -.pi / 2, endAngle: .pi, clockwise: false)
        path.addLine(to: CGPoint(x: rect.minX, y: rect.maxY - radius))
        path.addArc(
            withCenter: CGPoint(x: rect.minX + radius, y: rect.maxY - radius),
            radius: radius, startAngle: .pi, endAngle: .pi / 2, clockwise: false)
        path.addLine(to: CGPoint(x: rect.maxX, y: rect.maxY))
        if closed { path.close() }
        return path
    }
}

/// Pure UIKit drawer overlay hosting the dimming scrim, the `OverviewCardView`
/// sliding in from the right, and the `OverviewTabView` riding its edge.
final class OverviewDrawerView: AmuxView, UIGestureRecognizerDelegate {
    static var inset: CGFloat { 12 }
    static var foot: CGFloat { 10 }

    let place = OverviewPlace()
    let tabView: OverviewTabView
    var onClose: (@MainActor () -> Void)?
    var onDismissPanChanged: (@MainActor (CGFloat) -> Void)?
    var onDismissPanEnded: (@MainActor (CGFloat, CGFloat) -> Void)?

    private let scrimView = UIControl()
    private let cardHolder = UIView()
    private var cardView: UIView?
    private var dismissPan: UIPanGestureRecognizer!

    private var shown: CGFloat = 0
    private var whole: CGFloat = 358
    private var isOpen: Bool = false
    private var cardWidth: CGFloat = 346
    private var tabHeight: CGFloat = 80
    private var tabHidden: Bool = true
    /// Slides still moving the card.
    private var slides = 0

    override init(design: Design = .app, frame: CGRect = .zero) {
        self.tabView = OverviewTabView(design: design)
        super.init(design: design, frame: frame)
        translatesAutoresizingMaskIntoConstraints = false
        backgroundColor = .clear

        scrimView.backgroundColor = .black
        scrimView.alpha = 0
        scrimView.isAccessibilityElement = false
        scrimView.addAction(UIAction { [weak self] _ in
            self?.onClose?()
        }, for: .touchUpInside)
        addSubview(scrimView)

        cardHolder.backgroundColor = .clear
        cardHolder.isHidden = true
        addSubview(cardHolder)

        addSubview(tabView)
        tabView.isHidden = true

        dismissPan = UIPanGestureRecognizer(target: self, action: #selector(handleDismissPan(_:)))
        dismissPan.delegate = self
        addGestureRecognizer(dismissPan)
    }

    func setCard(_ view: UIView?) {
        guard cardView !== view else { return }
        cardView?.removeFromSuperview()
        cardView = view
        if let view {
            view.translatesAutoresizingMaskIntoConstraints = true
            cardHolder.addSubview(view)
            setNeedsLayout()
        }
    }

    /// Reads the visual `shown` offset currently on screen (including mid-animation)
    /// so a finger picking up a leaning card takes it from where it actually is.
    var liveShown: CGFloat {
        if let presentation = cardHolder.layer.presentation(), !cardHolder.isHidden {
            let offsetX = presentation.frame.minX - (bounds.width - Self.inset - cardWidth)
            return min(max(whole - offsetX, 0), whole)
        }
        return place.shown
    }

    func update(
        shown: CGFloat,
        whole: CGFloat,
        open: Bool,
        cardWidth: CGFloat,
        tabHeight: CGFloat,
        live: LiveWork?,
        tabVisible: Bool,
        tabSlim: Bool,
        animated: Bool,
        duration: TimeInterval = 0.3,
        damping: CGFloat = 0.92
    ) {
        self.whole = max(1, whole)
        self.isOpen = open
        self.cardWidth = cardWidth
        self.tabHeight = tabHeight
        let shown = min(max(shown, 0), self.whole)
        if shown > 0, cardHolder.isHidden { standCardShut() }
        self.shown = shown
        self.place.shown = shown

        let showTab = tabVisible && live != nil
        self.tabHidden = !showTab
        if let live, showTab {
            tabView.isHidden = false
            tabView.update(work: live, slim: tabSlim, riding: self.shown > 0)
        } else {
            tabView.isHidden = true
        }

        // Modal on both: the card hides the drawer's scrim and tab, the drawer
        // hides the chat's feed and composer beside it.
        accessibilityViewIsModal = open
        cardHolder.accessibilityViewIsModal = open
        cardHolder.accessibilityElementsHidden = !open
        scrimView.isUserInteractionEnabled = open
        cardHolder.isUserInteractionEnabled = open
        dismissPan.isEnabled = open

        let shouldShowCard = self.shown > 0
        if shouldShowCard {
            cardHolder.isHidden = false
        }

        let applyLayout = {
            self.positionSubviews()
        }
        // The chat updates again while the card slides away, and only the end
        // of the slide may hide it.
        let finish = {
            if self.shown <= 0, self.slides == 0 {
                self.cardHolder.isHidden = true
            }
        }

        if animated && !AmuxEnvironment.current.motionDisabled {
            slides += 1
            UIView.animate(
                withDuration: duration,
                delay: 0,
                usingSpringWithDamping: damping,
                initialSpringVelocity: 0,
                options: [.allowUserInteraction, .beginFromCurrentState],
                animations: applyLayout,
                completion: { _ in
                    self.slides -= 1
                    finish()
                }
            )
        } else {
            applyLayout()
            finish()
        }
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        positionSubviews()
    }

    /// Lays the card out off the right edge, so a slide moves it in from
    /// there whole. A card just made has no frame, and one that was away
    /// may have changed height; animated from that, it grows out of the
    /// screen's top corner instead.
    private func standCardShut() {
        UIView.performWithoutAnimation {
            shown = 0
            positionSubviews()
            cardHolder.layoutIfNeeded()
        }
    }

    private func positionSubviews() {
        let w = bounds.width
        let h = bounds.height
        guard w > 0, h > 0 else { return }

        scrimView.frame = bounds
        scrimView.alpha = whole > 0 ? Glass.scrim * (shown / whole) : 0

        let bottomSafe = safeAreaInsets.bottom
        let maxCardHeight = max(0, h - safeAreaInsets.top - bottomSafe - 18)
        var cardHeight: CGFloat = 0
        if let cardView {
            let fitted = cardView.systemLayoutSizeFitting(
                CGSize(width: cardWidth, height: maxCardHeight),
                withHorizontalFittingPriority: .required,
                verticalFittingPriority: .fittingSizeLevel
            )
            cardHeight = min(maxCardHeight, max(44, fitted.height))
            let cardX = w - Self.inset - cardWidth + (whole - shown)
            let cardY = h - bottomSafe - Self.foot - cardHeight
            cardHolder.frame = CGRect(x: cardX, y: cardY, width: cardWidth, height: cardHeight)
            cardView.frame = cardHolder.bounds
        }

        let tabW = tabView.targetWidth
        let tabH = OverviewTabView.height
        let foot = tabFoot(cardHeight: cardHeight)
        let tabX = w - tabW - max(0, shown - 0.5)
        let tabY = h - bottomSafe - foot - tabH
        tabView.frame = CGRect(x: tabX, y: tabY, width: tabW, height: tabH)
    }

    /// The tab stays on the card's straight edge even beside a card shorter
    /// than what stands at the chat's foot.
    private func tabFoot(cardHeight: CGFloat) -> CGFloat {
        guard shown > 0, cardHeight > 0 else { return tabHeight }
        let most = Self.foot + max(0, cardHeight - OverviewTabView.height - 26)
        return tabHeight + (min(tabHeight, most) - tabHeight) * min(1, shown / 60)
    }

    override func hitTest(_ point: CGPoint, with event: UIEvent?) -> UIView? {
        if !tabView.isHidden {
            let inTab = tabView.convert(point, from: self)
            if tabView.point(inside: inTab, with: event) {
                return tabView.hitTest(inTab, with: event) ?? tabView
            }
        }
        guard isOpen else { return nil }
        return super.hitTest(point, with: event)
    }

    override func accessibilityPerformEscape() -> Bool {
        guard isOpen else { return false }
        onClose?()
        return true
    }

    @objc private func handleDismissPan(_ recognizer: UIPanGestureRecognizer) {
        let translation = recognizer.translation(in: self)
        let velocity = recognizer.velocity(in: self)
        // Outward swipe is positive x; pass negative inward delta to match OverviewReveal.
        let inwardDelta = -translation.x
        let inwardVelocity = -velocity.x
        switch recognizer.state {
        case .began, .changed:
            onDismissPanChanged?(inwardDelta)
        case .ended, .cancelled:
            onDismissPanEnded?(inwardDelta, inwardVelocity)
        default:
            break
        }
    }

    override func gestureRecognizerShouldBegin(_ gestureRecognizer: UIGestureRecognizer) -> Bool {
        guard gestureRecognizer === dismissPan else { return true }
        guard isOpen else { return false }
        let v = dismissPan.velocity(in: self)
        return abs(v.x) > abs(v.y) && v.x > 0
    }
}
