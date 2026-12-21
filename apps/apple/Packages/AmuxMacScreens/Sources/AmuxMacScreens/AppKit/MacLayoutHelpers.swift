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

    /// The height the view needs at `width`, with its wrapped text as tall as
    /// that leaves it.
    ///
    /// AppKit gives no view a new width while the window is being laid out,
    /// so text in it that has not been laid out at `width` answers for the
    /// width before. A view measured then is a `WrappedTextHost`, told to
    /// measure again once the text has its width.
    func fittingHeight(forWidth width: CGFloat) -> CGFloat {
        let held = widthAnchor.constraint(equalToConstant: width)
        held.isActive = true
        defer { held.isActive = false }
        layoutSubtreeIfNeeded()
        return ceil(fittingSize.height)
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

/// A view that sizes something by hand from how tall its content is.
@MainActor
protocol WrappedTextHost: NSView {
    /// Text inside wrapped at another width, and may be another height.
    func wrappedTextChanged()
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
    ///
    /// Without `.width`, a view with no width of its own (a row with a
    /// spacer in it, a holder) would be left any width the stack allows; the
    /// weakest pull across the stack settles it as a vertical stack of rows
    /// reads, while a view with a width of its own keeps it. Likewise a
    /// spacer's height, pulled to none, leaves it the room the rest do not
    /// take.
    open override func didAddSubview(_ subview: NSView) {
        super.didAddSubview(subview)
        // A centred or trailing stack keeps its views as narrow as they are,
        // or a holder would stretch and leave what it holds off the line.
        let across = fills || alignment == .leading
        let width = across
            ? subview.widthAnchor.constraint(equalTo: widthAnchor, constant: -(edgeInsets.left + edgeInsets.right))
            : subview.widthAnchor.constraint(equalToConstant: 0)
        width.identifier = across ? Self.fill : nil
        width.priority = fills ? .required : NSLayoutConstraint.Priority(1)
        if across {
            width.isActive = true
        } else {
            subview.pullToNone(width, as: Self.noWidth)
        }
        let noHeight = subview.heightAnchor.constraint(equalToConstant: 0)
        noHeight.priority = NSLayoutConstraint.Priority(1)
        subview.pullToNone(noHeight, as: Self.noHeight)
    }

    open override var edgeInsets: NSEdgeInsets {
        didSet {
            for constraint in constraints where constraint.identifier == Self.fill {
                constraint.constant = -(edgeInsets.left + edgeInsets.right)
            }
        }
    }

    private static let fill = "MacVStackView.fill"
    private static let noWidth = "MacVStackView.noWidth"
    private static let noHeight = "MacVStackView.noHeight"

    @available(*, unavailable)
    public required init?(coder: NSCoder) {
        fatalError("init(coder:) is not supported")
    }
}

/// Horizontal `NSStackView` configured for leading-to-trailing layout.
open class MacHStackView: NSStackView {
    /// Whether every arranged view is as tall as the stack, inside its insets.
    private let fills: Bool

    public init(
        spacing: CGFloat = 0,
        alignment: NSLayoutConstraint.Attribute = .centerY,
        insets: NSEdgeInsets = NSEdgeInsetsZero,
        arrangedSubviews: [NSView] = []
    ) {
        fills = alignment == .height
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        orientation = .horizontal
        self.spacing = spacing
        self.alignment = fills ? .top : alignment
        self.edgeInsets = insets
        detachesHiddenViews = true
        for view in arrangedSubviews {
            addArrangedSubview(view)
        }
    }

    /// AppKit keeps a view within the stack's bounds but not within its
    /// insets, so a view taller than the rest grew into the insets instead of
    /// making the stack taller. Each view is held inside them, put back as
    /// often as a hidden view comes back.
    open override func didAddSubview(_ subview: NSView) {
        super.didAddSubview(subview)
        if fills {
            let height = subview.heightAnchor.constraint(
                equalTo: heightAnchor, constant: -(edgeInsets.top + edgeInsets.bottom))
            height.identifier = Self.fill
            height.priority = .init(999)
            height.isActive = true
        } else {
            let top = subview.topAnchor.constraint(greaterThanOrEqualTo: topAnchor, constant: edgeInsets.top)
            top.identifier = Self.top
            let bottom = subview.bottomAnchor.constraint(lessThanOrEqualTo: bottomAnchor, constant: -edgeInsets.bottom)
            bottom.identifier = Self.bottom
            NSLayoutConstraint.activate([top, bottom])
            let noHeight = subview.heightAnchor.constraint(equalToConstant: 0)
            noHeight.priority = NSLayoutConstraint.Priority(1)
            subview.pullToNone(noHeight, as: Self.noHeight)
        }
        // A spacer, or a holder with nothing in it, has no size of its own:
        // its width could trade with any other view's. The weakest pull to none
        // settles it without moving anything that has content, and leaves a
        // spacer the room the rest do not take.
        let noWidth = subview.widthAnchor.constraint(equalToConstant: 0)
        noWidth.priority = NSLayoutConstraint.Priority(
            subview.contentHuggingPriority(for: .horizontal) > .defaultLow ? 2 : 1)
        subview.pullToNone(noWidth, as: Self.noWidth)
    }

    open override var edgeInsets: NSEdgeInsets {
        didSet {
            for constraint in constraints {
                if constraint.identifier == Self.fill { constraint.constant = -(edgeInsets.top + edgeInsets.bottom) }
                if constraint.identifier == Self.top { constraint.constant = edgeInsets.top }
                if constraint.identifier == Self.bottom { constraint.constant = -edgeInsets.bottom }
            }
        }
    }

    private static let fill = "MacHStackView.fill"
    private static let top = "MacHStackView.top"
    private static let bottom = "MacHStackView.bottom"
    private static let noWidth = "MacHStackView.noWidth"
    private static let noHeight = "MacHStackView.noHeight"

    @available(*, unavailable)
    public required init?(coder: NSCoder) {
        fatalError("init(coder:) is not supported")
    }
}

extension NSView {
    /// A pull on the view's own size stays with the view when a stack takes
    /// it out (as it does a hidden view), so it is added once, however often
    /// the view is put back.
    fileprivate func pullToNone(_ pull: NSLayoutConstraint, as name: String) {
        guard !constraints.contains(where: { $0.identifier == name }) else { return }
        pull.identifier = name
        pull.isActive = true
    }
}
