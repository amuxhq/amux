import UIKit

/// Visual feedback style for `AmuxButton` under a thumb, matching the two
/// tactile roles from `Pressed.swift`: discrete controls give under press,
/// list rows light with an ink wash, and push rows stay quiet.
public enum AmuxPressStyle: Equatable, Sendable {
    case control
    case row(cornerRadius: CGFloat = 0)
    case push
}

/// Canonical tappable control for the iPhone app.
///
/// Enforces at compile time:
/// - `accessibilityIdentifier` and `accessibilityLabel` (required on init)
/// - At least a 44×44 pt touch target and accessibility frame via
///   `point(inside:with:)` and `accessibilityFrame`
/// - Tactile press feedback respecting `AmuxEnvironment.current.reducesMotion`
/// - Weak-self tap helpers so screens never introduce retain cycles
public final class AmuxButton: UIControl {
    public static let minimumTouchTarget: CGFloat = 44

    public let design: Design
    public var pressStyle: AmuxPressStyle {
        didSet { updatePressVisuals() }
    }
    public var enforceMinimumTouchTarget: Bool = true
    public var onTap: (@MainActor () -> Void)?

    private let contentContainer = UIView()
    private let highlightOverlay = UIView()

    public init(
        identifier: String,
        label: String,
        style: AmuxPressStyle = .control,
        design: Design = .app,
        content: UIView? = nil
    ) {
        self.design = design
        self.pressStyle = style
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        isAccessibilityElement = true
        accessibilityTraits = [.button]
        accessibilityIdentifier = identifier
        accessibilityLabel = label

        contentContainer.isUserInteractionEnabled = false
        addPinnedSubview(contentContainer)

        highlightOverlay.isUserInteractionEnabled = false
        highlightOverlay.alpha = 0
        highlightOverlay.layer.cornerCurve = .continuous
        addPinnedSubview(highlightOverlay)

        if let content {
            setContent(content)
        }

        addAction(UIAction { [weak self] _ in
            self?.fireTap()
        }, for: .touchUpInside)
        registerForTraitChanges([UITraitUserInterfaceStyle.self]) { (self: Self, _) in
            self.updatePressVisuals()
        }
        updatePressVisuals()
    }

    @available(*, unavailable)
    public required init?(coder: NSCoder) {
        fatalError("init(coder:) is not supported")
    }

    public func setContent(_ view: UIView, insets: UIEdgeInsets = .zero) {
        for subview in contentContainer.subviews {
            subview.removeFromSuperview()
        }
        contentContainer.addCenteredContent(view, insets: insets)
    }

    /// Binds a tap handler with a weak owner capture so call sites cannot
    /// accidentally create retain cycles.
    public func onTap<Owner: AnyObject>(
        owner: Owner, _ action: @escaping @MainActor (Owner) -> Void
    ) {
        onTap = { [weak owner] in
            guard let owner else { return }
            action(owner)
        }
    }

    public override var isHighlighted: Bool {
        didSet {
            if isHighlighted != oldValue { updatePressVisuals() }
        }
    }

    public override var isEnabled: Bool {
        didSet {
            if isEnabled != oldValue {
                if isEnabled {
                    accessibilityTraits.remove(.notEnabled)
                } else {
                    accessibilityTraits.insert(.notEnabled)
                }
                updatePressVisuals()
            }
        }
    }

    public override func point(inside point: CGPoint, with event: UIEvent?) -> Bool {
        guard enforceMinimumTouchTarget else {
            return super.point(inside: point, with: event)
        }
        return expandedHitBounds().contains(point)
    }

    public override var accessibilityFrame: CGRect {
        get {
            let base = super.accessibilityFrame
            let rect: CGRect
            if !base.isNull, !base.isEmpty {
                rect = base
            } else if window != nil {
                rect = UIAccessibility.convertToScreenCoordinates(bounds, in: self)
            } else {
                return base
            }
            guard enforceMinimumTouchTarget, !rect.isNull, !rect.isEmpty else { return rect }
            let dx = min(0, (rect.width - Self.minimumTouchTarget) / 2)
            let dy = min(0, (rect.height - Self.minimumTouchTarget) / 2)
            return rect.insetBy(dx: dx, dy: dy)
        }
        set {
            super.accessibilityFrame = newValue
        }
    }

    /// The middle of the button as drawn. UIKit's own point for a frame
    /// widened past the view's bounds is one XCUITest cannot press.
    public override var accessibilityActivationPoint: CGPoint {
        get {
            guard window != nil else { return super.accessibilityActivationPoint }
            let drawn = UIAccessibility.convertToScreenCoordinates(bounds, in: self)
            return CGPoint(x: drawn.midX, y: drawn.midY)
        }
        set { super.accessibilityActivationPoint = newValue }
    }

    public override func accessibilityActivate() -> Bool {
        guard isEnabled else { return false }
        fireTap()
        return true
    }

    /// Bounds expanded to at least 44×44 pt around the button's center.
    public func expandedHitBounds() -> CGRect {
        let dx = min(0, (bounds.width - Self.minimumTouchTarget) / 2)
        let dy = min(0, (bounds.height - Self.minimumTouchTarget) / 2)
        return bounds.insetBy(dx: dx, dy: dy)
    }

    private func fireTap() {
        onTap?()
    }

    private func updatePressVisuals() {
        highlightOverlay.backgroundColor = design.ink.uiColor
        switch pressStyle {
        case .control:
            highlightOverlay.alpha = 0
            if isHighlighted {
                if AmuxEnvironment.current.reducesMotion {
                    contentContainer.transform = .identity
                    contentContainer.alpha = 0.55
                } else {
                    contentContainer.alpha = 1
                    contentContainer.transform = CGAffineTransform(scaleX: 0.96, y: 0.96)
                }
            } else {
                contentContainer.transform = .identity
                contentContainer.alpha = isEnabled ? 1 : 0.5
            }
        case .row(let cornerRadius):
            contentContainer.transform = .identity
            contentContainer.alpha = isEnabled ? 1 : 0.5
            highlightOverlay.layer.cornerRadius = cornerRadius
            highlightOverlay.alpha = isHighlighted ? 0.07 : 0
        case .push:
            contentContainer.transform = .identity
            contentContainer.alpha = isEnabled ? 1 : 0.5
            highlightOverlay.alpha = 0
        }
    }
}

/// Plain value description of one item in an `AmuxMenuButton`'s `UIMenu`.
public struct AmuxMenuItem {
    public let title: String
    public let image: UIImage?
    public let destructive: Bool
    public let selected: Bool
    public let disabled: Bool
    public let action: @MainActor () -> Void

    public init(
        title: String,
        image: UIImage? = nil,
        destructive: Bool = false,
        selected: Bool = false,
        disabled: Bool = false,
        action: @escaping @MainActor () -> Void
    ) {
        self.title = title
        self.image = image
        self.destructive = destructive
        self.selected = selected
        self.disabled = disabled
        self.action = action
    }

    @MainActor
    public func makeAction() -> UIAction {
        var attributes: UIMenuElement.Attributes = []
        if destructive { attributes.insert(.destructive) }
        if disabled { attributes.insert(.disabled) }
        let run = action
        return UIAction(
            title: title,
            image: image,
            attributes: attributes,
            state: selected ? .on : .off
        ) { _ in
            run()
        }
    }
}

/// Native `UIButton` that presents a `UIMenu` as its primary action, carries
/// its own VoiceOver name and identifier, and enforces a 44×44 pt touch target.
public final class AmuxMenuButton: UIButton {
    public let design: Design
    public var enforceMinimumTouchTarget: Bool = true
    private let contentContainer = UIView()

    public init(
        identifier: String,
        label: String,
        design: Design = .app,
        content: UIView? = nil
    ) {
        self.design = design
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        showsMenuAsPrimaryAction = true
        accessibilityIdentifier = identifier
        accessibilityLabel = label

        contentContainer.isUserInteractionEnabled = false
        addPinnedSubview(contentContainer)
        if let content {
            setContent(content)
        }
    }

    @available(*, unavailable)
    public required init?(coder: NSCoder) {
        fatalError("init(coder:) is not supported")
    }

    public func setContent(_ view: UIView, insets: UIEdgeInsets = .zero) {
        for subview in contentContainer.subviews {
            subview.removeFromSuperview()
        }
        contentContainer.addCenteredContent(view, insets: insets)
    }

    public func setItems(_ items: [AmuxMenuItem]) {
        menu = UIMenu(children: items.map { $0.makeAction() })
    }

    public func setSections(_ sections: [[AmuxMenuItem]]) {
        let menus = sections.filter { !$0.isEmpty }.map { group in
            UIMenu(options: .displayInline, children: group.map { $0.makeAction() })
        }
        menu = UIMenu(children: menus)
    }

    public override var isHighlighted: Bool {
        didSet {
            if isHighlighted {
                if AmuxEnvironment.current.reducesMotion {
                    contentContainer.transform = .identity
                    contentContainer.alpha = 0.55
                } else {
                    contentContainer.alpha = 1
                    contentContainer.transform = CGAffineTransform(scaleX: 0.96, y: 0.96)
                }
            } else {
                contentContainer.transform = .identity
                contentContainer.alpha = isEnabled ? 1 : 0.5
            }
        }
    }

    public override var isEnabled: Bool {
        didSet {
            contentContainer.alpha = isEnabled ? 1 : 0.5
        }
    }

    public override func point(inside point: CGPoint, with event: UIEvent?) -> Bool {
        guard enforceMinimumTouchTarget else {
            return super.point(inside: point, with: event)
        }
        let dx = min(0, (bounds.width - AmuxButton.minimumTouchTarget) / 2)
        let dy = min(0, (bounds.height - AmuxButton.minimumTouchTarget) / 2)
        return bounds.insetBy(dx: dx, dy: dy).contains(point)
    }

    public override func accessibilityActivate() -> Bool {
        guard isEnabled else { return false }
        performPrimaryAction()
        return true
    }

    public override var accessibilityFrame: CGRect {
        get {
            let base = super.accessibilityFrame
            guard enforceMinimumTouchTarget, !base.isNull, !base.isEmpty else { return base }
            let dx = min(0, (base.width - AmuxButton.minimumTouchTarget) / 2)
            let dy = min(0, (base.height - AmuxButton.minimumTouchTarget) / 2)
            return base.insetBy(dx: dx, dy: dy)
        }
        set {
            super.accessibilityFrame = newValue
        }
    }
}

extension UIView {
    /// Content fills the button, except content of a fixed size (an icon
    /// in a larger touch target), which keeps its size and sits centred.
    fileprivate func addCenteredContent(_ view: UIView, insets: UIEdgeInsets) {
        view.translatesAutoresizingMaskIntoConstraints = false
        addSubview(view)
        let edges = [
            view.topAnchor.constraint(equalTo: topAnchor, constant: insets.top),
            view.leadingAnchor.constraint(equalTo: leadingAnchor, constant: insets.left),
            view.bottomAnchor.constraint(equalTo: bottomAnchor, constant: -insets.bottom),
            view.trailingAnchor.constraint(equalTo: trailingAnchor, constant: -insets.right),
        ]
        for edge in edges { edge.priority = .init(999) }
        NSLayoutConstraint.activate(edges + [
            view.topAnchor.constraint(greaterThanOrEqualTo: topAnchor, constant: insets.top),
            view.leadingAnchor.constraint(greaterThanOrEqualTo: leadingAnchor, constant: insets.left),
            view.centerXAnchor.constraint(
                equalTo: centerXAnchor, constant: (insets.left - insets.right) / 2),
            view.centerYAnchor.constraint(
                equalTo: centerYAnchor, constant: (insets.top - insets.bottom) / 2),
        ])
    }
}
