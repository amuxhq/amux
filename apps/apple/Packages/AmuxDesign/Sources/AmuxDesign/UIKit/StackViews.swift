import UIKit

/// Vertical `UIStackView` with declarative spacing, alignment, and optional
/// layout margins.
open class VStackView: UIStackView {
    public init(
        spacing: CGFloat = 0,
        alignment: UIStackView.Alignment = .fill,
        distribution: UIStackView.Distribution = .fill,
        insets: UIEdgeInsets? = nil,
        arrangedSubviews: [UIView] = []
    ) {
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        axis = .vertical
        self.spacing = spacing
        self.alignment = alignment
        self.distribution = distribution
        if let insets {
            isLayoutMarginsRelativeArrangement = true
            directionalLayoutMargins = NSDirectionalEdgeInsets(
                top: insets.top, leading: insets.left, bottom: insets.bottom, trailing: insets.right)
        }
        for view in arrangedSubviews {
            addArrangedSubview(view)
        }
    }

    @available(*, unavailable)
    public required init(coder: NSCoder) {
        fatalError("init(coder:) is not supported")
    }
}

/// Horizontal `UIStackView` with optional automatic switch to `.vertical` at
/// accessibility Dynamic Type sizes (`flipsAtAccessibilitySizes`).
open class HStackView: UIStackView {
    public let flipsAtAccessibilitySizes: Bool
    private let regularAlignment: UIStackView.Alignment
    private let accessibilityAlignment: UIStackView.Alignment
    private let regularSpacing: CGFloat
    private let accessibilitySpacing: CGFloat

    public init(
        spacing: CGFloat = 0,
        alignment: UIStackView.Alignment = .center,
        distribution: UIStackView.Distribution = .fill,
        insets: UIEdgeInsets? = nil,
        flipsAtAccessibilitySizes: Bool = false,
        accessibilityAlignment: UIStackView.Alignment = .leading,
        accessibilitySpacing: CGFloat? = nil,
        arrangedSubviews: [UIView] = []
    ) {
        self.flipsAtAccessibilitySizes = flipsAtAccessibilitySizes
        self.regularAlignment = alignment
        self.accessibilityAlignment = accessibilityAlignment
        self.regularSpacing = spacing
        self.accessibilitySpacing = accessibilitySpacing ?? spacing
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        axis = .horizontal
        self.spacing = spacing
        self.alignment = alignment
        self.distribution = distribution
        if let insets {
            isLayoutMarginsRelativeArrangement = true
            directionalLayoutMargins = NSDirectionalEdgeInsets(
                top: insets.top, leading: insets.left, bottom: insets.bottom, trailing: insets.right)
        }
        for view in arrangedSubviews {
            addArrangedSubview(view)
        }
        if flipsAtAccessibilitySizes {
            registerForTraitChanges([UITraitPreferredContentSizeCategory.self]) { (self: Self, _) in
                self.updateAxisForTraits()
            }
            updateAxisForTraits()
        }
    }

    @available(*, unavailable)
    public required init(coder: NSCoder) {
        fatalError("init(coder:) is not supported")
    }

    private func updateAxisForTraits() {
        let accessible = traitCollection.preferredContentSizeCategory.isAccessibilityCategory
        axis = accessible ? .vertical : .horizontal
        alignment = accessible ? accessibilityAlignment : regularAlignment
        spacing = accessible ? accessibilitySpacing : regularSpacing
    }
}

/// Groups vertical rows with 0.5 pt hairline dividers inset by `dividerInset`
/// inside a `SurfaceView`.
public final class RowGroupView: AmuxView {
    private let surface: SurfaceView
    private let stack = VStackView(spacing: 0)
    private let dividerInset: CGFloat

    public init(
        dividerInset: CGFloat = Space.l,
        alwaysCard: Bool = false,
        design: Design = .app
    ) {
        self.dividerInset = dividerInset
        self.surface = SurfaceView(always: alwaysCard, design: design)
        super.init(design: design)
        translatesAutoresizingMaskIntoConstraints = false
        addPinnedSubview(surface)
        surface.contentView.addPinnedSubview(stack)
    }

    public func setRows(_ rows: [UIView]) {
        for view in stack.arrangedSubviews {
            stack.removeArrangedSubview(view)
            view.removeFromSuperview()
        }
        for (index, row) in rows.enumerated() {
            stack.addArrangedSubview(row)
            if index < rows.count - 1 {
                let wrapper = UIView()
                wrapper.translatesAutoresizingMaskIntoConstraints = false
                let hairline = HairlineView(axis: .horizontal, design: design)
                wrapper.addSubview(hairline)
                NSLayoutConstraint.activate([
                    hairline.leadingAnchor.constraint(equalTo: wrapper.leadingAnchor, constant: dividerInset),
                    hairline.trailingAnchor.constraint(equalTo: wrapper.trailingAnchor),
                    hairline.topAnchor.constraint(equalTo: wrapper.topAnchor),
                    hairline.bottomAnchor.constraint(equalTo: wrapper.bottomAnchor),
                ])
                stack.addArrangedSubview(wrapper)
            }
        }
    }
}
