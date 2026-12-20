import UIKit

/// Concise, unambiguous Auto Layout helpers for UIKit screens and primitives.
/// Every helper sets `translatesAutoresizingMaskIntoConstraints = false`.
public extension UIView {
    @discardableResult
    func pin(to other: UIView, insets: UIEdgeInsets = .zero) -> [NSLayoutConstraint] {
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
    func pin(to guide: UILayoutGuide, insets: UIEdgeInsets = .zero) -> [NSLayoutConstraint] {
        translatesAutoresizingMaskIntoConstraints = false
        let constraints = [
            topAnchor.constraint(equalTo: guide.topAnchor, constant: insets.top),
            leadingAnchor.constraint(equalTo: guide.leadingAnchor, constant: insets.left),
            trailingAnchor.constraint(equalTo: guide.trailingAnchor, constant: -insets.right),
            bottomAnchor.constraint(equalTo: guide.bottomAnchor, constant: -insets.bottom),
        ]
        NSLayoutConstraint.activate(constraints)
        return constraints
    }

    @discardableResult
    func pin(to other: UIView, inset: CGFloat) -> [NSLayoutConstraint] {
        pin(to: other, insets: UIEdgeInsets(top: inset, left: inset, bottom: inset, right: inset))
    }

    @discardableResult
    func addPinnedSubview(_ child: UIView, insets: UIEdgeInsets = .zero) -> [NSLayoutConstraint] {
        addSubview(child)
        return child.pin(to: self, insets: insets)
    }

    @discardableResult
    func addPinnedSubview(_ child: UIView, inset: CGFloat) -> [NSLayoutConstraint] {
        addSubview(child)
        return child.pin(to: self, inset: inset)
    }

    @discardableResult
    func pinHorizontal(to other: UIView, leading: CGFloat = 0, trailing: CGFloat = 0) -> [NSLayoutConstraint] {
        translatesAutoresizingMaskIntoConstraints = false
        let constraints = [
            leadingAnchor.constraint(equalTo: other.leadingAnchor, constant: leading),
            trailingAnchor.constraint(equalTo: other.trailingAnchor, constant: -trailing),
        ]
        NSLayoutConstraint.activate(constraints)
        return constraints
    }

    @discardableResult
    func pinVertical(to other: UIView, top: CGFloat = 0, bottom: CGFloat = 0) -> [NSLayoutConstraint] {
        translatesAutoresizingMaskIntoConstraints = false
        let constraints = [
            topAnchor.constraint(equalTo: other.topAnchor, constant: top),
            bottomAnchor.constraint(equalTo: other.bottomAnchor, constant: -bottom),
        ]
        NSLayoutConstraint.activate(constraints)
        return constraints
    }

    @discardableResult
    func center(in other: UIView, offset: CGPoint = .zero) -> [NSLayoutConstraint] {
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

    /// Walks the view subtree and returns any views reporting ambiguous
    /// Auto Layout constraints, for use in mounted-window UI tests.
    func ambiguousLayoutDescendants() -> [UIView] {
        var found: [UIView] = []
        if hasAmbiguousLayout {
            found.append(self)
        }
        for subview in subviews {
            found.append(contentsOf: subview.ambiguousLayoutDescendants())
        }
        return found
    }
}

public extension UIView {
    /// Runs `rebuild`, which may take the field being typed into out of the
    /// window and put it back. UIKit ends editing as a field leaves the
    /// window, which drops the keyboard mid-word; the field is handed the
    /// keyboard and its caret again if it is back on screen.
    func keepingFocus(_ rebuild: () -> Void) {
        let focused = firstResponderInside
        let caret = (focused as? UITextInput)?.selectedTextRange
        rebuild()
        guard let focused, focused.window != nil, !focused.isFirstResponder else { return }
        focused.becomeFirstResponder()
        if let caret, let input = focused as? UITextInput { input.selectedTextRange = caret }
    }

    private var firstResponderInside: UIView? {
        isFirstResponder ? self : subviews.lazy.compactMap(\.firstResponderInside).first
    }
}
