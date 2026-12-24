import AmuxDesign
import AmuxWords
import UIKit

/// What the plus beside a message box offers.
public enum AttachChoice: String, Equatable, Sendable {
    case photo
    case file
}

/// The cards a photo or a file is picked from, over a screen and just above
/// its message box.
///
/// They cover the screen's view and are no part of its layout, so whoever
/// draws the box, it and the keyboard stay as they are while the cards come
/// and go. They do that in place, from their edge nearest the box, and never
/// reach over it. A touch anywhere else puts them away.
public final class AttachCards: AmuxView {
    /// Between the cards and the box.
    private static let gap: CGFloat = 8

    /// They are going, by a choice or without one: the box's plus turns back.
    public var onClose: @MainActor () -> Void = {}

    private let box: @MainActor () -> CGRect
    private let pick: @MainActor (AttachChoice) -> Void
    private let backdrop = UIControl()
    private let card: FrostedView
    private var first: UIView?
    private var closing = false

    /// Puts the cards up over `screen`.
    ///
    /// - Parameters:
    ///   - box: where the message box stands in `screen`. Asked again at each
    ///     layout.
    ///   - pick: called once the cards are gone, so that what it brings up,
    ///     and the keyboard it may put down, move nothing beside them.
    @discardableResult
    public static func show(
        over screen: UIView, above box: @escaping @MainActor () -> CGRect, design: Design = .app,
        pick: @escaping @MainActor (AttachChoice) -> Void
    ) -> AttachCards {
        let cards = AttachCards(above: box, design: design, pick: pick)
        screen.addPinnedSubview(cards)
        screen.layoutIfNeeded()
        cards.appear()
        return cards
    }

    private init(
        above box: @escaping @MainActor () -> CGRect, design: Design,
        pick: @escaping @MainActor (AttachChoice) -> Void
    ) {
        self.box = box
        self.pick = pick
        card = FrostedView(finish: .panel, cornerRadius: design.metrics.floatRadius, design: design)
        super.init(design: design, frame: .zero)
        accessibilityViewIsModal = true

        backdrop.addAction(UIAction { [weak self] _ in self?.close() }, for: .touchDown)
        addPinnedSubview(backdrop)

        let photo = tile(String(localized: "Photo"), icon: .image, choice: .photo)
        let file = tile(String(localized: "File"), icon: .file, choice: .file)
        first = photo
        let tiles = HStackView(
            spacing: 10, alignment: .fill, distribution: .fillEqually, arrangedSubviews: [photo, file])
        card.contentView.addPinnedSubview(tiles, insets: UIEdgeInsets(top: 10, left: 10, bottom: 10, right: 10))
        // Placed by hand: it is scaled about its lower edge.
        card.translatesAutoresizingMaskIntoConstraints = true
        card.layer.anchorPoint = CGPoint(x: 0.5, y: 1)
        card.setAmuxReport("chat.plus")
        addSubview(card)
    }

    public override func layoutSubviews() {
        super.layoutSubviews()
        // Going, they stay where they were, whatever the box does next.
        guard !closing else { return }
        let box = box()
        let size = card.systemLayoutSizeFitting(
            CGSize(width: box.width, height: 0),
            withHorizontalFittingPriority: .required, verticalFittingPriority: .fittingSizeLevel)
        card.bounds = CGRect(x: 0, y: 0, width: box.width, height: size.height)
        card.center = CGPoint(x: box.midX, y: box.minY - Self.gap)
    }

    /// Puts the cards away with nothing picked.
    public func close() { close {} }

    public override func accessibilityPerformEscape() -> Bool {
        close()
        return true
    }

    private func appear() {
        card.alpha = 0
        card.transform = Self.away
        Motion.animateQuick {
            self.card.alpha = 1
            self.card.transform = .identity
        }
        UIAccessibility.post(notification: .screenChanged, argument: first)
    }

    private func close(then done: @escaping @MainActor () -> Void) {
        guard !closing else { return }
        closing = true
        isUserInteractionEnabled = false
        accessibilityViewIsModal = false
        onClose()
        Motion.animateQuick({
            self.card.alpha = 0
            self.card.transform = Self.away
        }, completion: { _ in
            self.removeFromSuperview()
            done()
        })
    }

    private static var away: CGAffineTransform {
        AmuxEnvironment.current.reducesMotion ? .identity : CGAffineTransform(scaleX: 0.96, y: 0.96)
    }

    private func tile(_ title: String, icon: AmuxIcon, choice: AttachChoice) -> UIView {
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
        content.topAnchor.constraint(greaterThanOrEqualTo: box.topAnchor, constant: 12).isActive = true

        let button = AmuxButton(
            identifier: "chat.attach.\(choice.rawValue)", label: title, style: .control, design: design, content: box)
        button.onTap = { [weak self] in
            guard let self else { return }
            let pick = pick
            close { pick(choice) }
        }
        return button
    }
}
