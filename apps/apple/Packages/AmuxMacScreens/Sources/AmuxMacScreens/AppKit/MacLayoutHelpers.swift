import AppKit

/// Concise Auto Layout helpers for AppKit views.
/// Every helper sets `translatesAutoresizingMaskIntoConstraints = false`.
public extension NSView {
    @discardableResult
    func pin(to other: NSView, insets: NSEdgeInsets = NSEdgeInsetsZero) -> [NSLayoutConstraint] {
        translatesAutoresizingMaskIntoConstraints = false
        let constraints = [
            topAnchor.constraint(equalTo: other.topAnchor, constant: insets.top),
            leadingAnchor.constraint(equalTo: other.leadingAnchor, constant: insets.left),
            trailingAnchor.constraint(equalTo: other.trailingAnchor, constant: -insets.right),
            bottomAnchor.constraint(equalTo: other.bottomAnchor, constant: -insets.bottom),
        ]
        NSLayoutConstraint.activate(constraints)
        return constraints
    }

    @discardableResult
    func pin(to other: NSView, inset: CGFloat) -> [NSLayoutConstraint] {
        pin(to: other, insets: NSEdgeInsets(top: inset, left: inset, bottom: inset, right: inset))
    }

    @discardableResult
    func addPinnedSubview(_ child: NSView, insets: NSEdgeInsets = NSEdgeInsetsZero) -> [NSLayoutConstraint] {
        addSubview(child)
        return child.pin(to: self, insets: insets)
    }

    @discardableResult
    func addPinnedSubview(_ child: NSView, inset: CGFloat) -> [NSLayoutConstraint] {
        addSubview(child)
        return child.pin(to: self, inset: inset)
    }

    @discardableResult
    func pinHorizontal(to other: NSView, leading: CGFloat = 0, trailing: CGFloat = 0) -> [NSLayoutConstraint] {
        translatesAutoresizingMaskIntoConstraints = false
        let constraints = [
            leadingAnchor.constraint(equalTo: other.leadingAnchor, constant: leading),
            trailingAnchor.constraint(equalTo: other.trailingAnchor, constant: -trailing),
        ]
        NSLayoutConstraint.activate(constraints)
        return constraints
    }

    @discardableResult
    func pinVertical(to other: NSView, top: CGFloat = 0, bottom: CGFloat = 0) -> [NSLayoutConstraint] {
        translatesAutoresizingMaskIntoConstraints = false
        let constraints = [
            topAnchor.constraint(equalTo: other.topAnchor, constant: top),
            bottomAnchor.constraint(equalTo: other.bottomAnchor, constant: -bottom),
        ]
        NSLayoutConstraint.activate(constraints)
        return constraints
    }

    @discardableResult
    func center(in other: NSView, offset: CGPoint = .zero) -> [NSLayoutConstraint] {
        translatesAutoresizingMaskIntoConstraints = false
        let constraints = [
            centerXAnchor.constraint(equalTo: other.centerXAnchor, constant: offset.x),
            centerYAnchor.constraint(equalTo: other.centerYAnchor, constant: offset.y),
        ]
        NSLayoutConstraint.activate(constraints)
        return constraints
    }

    @discardableResult
    func constrainSize(width: CGFloat? = nil, height: CGFloat? = nil) -> [NSLayoutConstraint] {
        translatesAutoresizingMaskIntoConstraints = false
        var constraints: [NSLayoutConstraint] = []
        if let width {
            constraints.append(widthAnchor.constraint(equalToConstant: width))
        }
        if let height {
            constraints.append(heightAnchor.constraint(equalToConstant: height))
        }
        NSLayoutConstraint.activate(constraints)
        return constraints
    }

    @discardableResult
    func constrainMinSize(width: CGFloat? = nil, height: CGFloat? = nil) -> [NSLayoutConstraint] {
        translatesAutoresizingMaskIntoConstraints = false
        var constraints: [NSLayoutConstraint] = []
        if let width {
            constraints.append(widthAnchor.constraint(greaterThanOrEqualToConstant: width))
        }
        if let height {
            constraints.append(heightAnchor.constraint(greaterThanOrEqualToConstant: height))
        }
        NSLayoutConstraint.activate(constraints)
        return constraints
    }

    /// Walks the view subtree and returns any views reporting ambiguous Auto
    /// Layout constraints.
    func ambiguousLayoutDescendants() -> [NSView] {
        var found: [NSView] = []
        if hasAmbiguousLayout {
            found.append(self)
        }
        for subview in subviews {
            found.append(contentsOf: subview.ambiguousLayoutDescendants())
        }
        return found
    }
}

/// Vertical `NSStackView` configured for top-to-bottom layout with Auto Layout.
open class MacVStackView: NSStackView {
    /// Whether every arranged view is as wide as the stack.
    private let fills: Bool

    /// `.width` stands each view across the whole stack, inside its insets.
    /// AppKit's own `.width` only makes the views as wide as one another,
    /// leaving where they stand and how wide they are both open.
    public init(
        spacing: CGFloat = 0,
        alignment: NSLayoutConstraint.Attribute = .leading,
        insets: NSEdgeInsets = NSEdgeInsetsZero,
        arrangedSubviews: [NSView] = []
    ) {
        fills = alignment == .width
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        orientation = .vertical
        self.spacing = spacing
        self.alignment = fills ? .leading : alignment
        self.edgeInsets = insets
        detachesHiddenViews = true
        for view in arrangedSubviews {
            addArrangedSubview(view)
        }
    }

    /// A hidden view is taken out of the stack and its constraints with it,
    /// so the width is held again each time a view is put back.
    open override func didAddSubview(_ subview: NSView) {
        super.didAddSubview(subview)
        guard fills else { return }
        let width = subview.widthAnchor.constraint(equalTo: widthAnchor, constant: -(edgeInsets.left + edgeInsets.right))
        width.identifier = Self.fill
        width.isActive = true
    }

    open override var edgeInsets: NSEdgeInsets {
        didSet {
            guard fills else { return }
            for constraint in constraints where constraint.identifier == Self.fill {
                constraint.constant = -(edgeInsets.left + edgeInsets.right)
            }
        }
    }

    private static let fill = "MacVStackView.fill"

    @available(*, unavailable)
    public required init?(coder: NSCoder) {
        fatalError("init(coder:) is not supported")
    }
}

/// Horizontal `NSStackView` configured for leading-to-trailing layout.
open class MacHStackView: NSStackView {
    public init(
        spacing: CGFloat = 0,
        alignment: NSLayoutConstraint.Attribute = .centerY,
        insets: NSEdgeInsets = NSEdgeInsetsZero,
        arrangedSubviews: [NSView] = []
    ) {
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        orientation = .horizontal
        self.spacing = spacing
        self.alignment = alignment
        self.edgeInsets = insets
        detachesHiddenViews = true
        for view in arrangedSubviews {
            addArrangedSubview(view)
        }
    }

    @available(*, unavailable)
    public required init?(coder: NSCoder) {
        fatalError("init(coder:) is not supported")
    }
}
