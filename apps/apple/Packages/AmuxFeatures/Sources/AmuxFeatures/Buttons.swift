import AmuxCore
import AmuxDesign
import AmuxWords
import UIKit

/// Four-weight action button matching `ActionLabel.Kind`.
public enum ActionKind: Sendable {
    case primary, destructive, quiet, outline, plain
}

/// Styled `AmuxButton` pill/filled button for primary, destructive, quiet,
/// outline, and plain actions.
public final class ActionButton: AmuxView {
    public let button: AmuxButton
    private let pill = UIView()
    private let titleLabel: AmuxLabel
    private var kind: ActionKind

    public init(
        _ title: String,
        kind: ActionKind = .primary,
        fill: Bool = false,
        identifier: String,
        accessibilityLabel: String? = nil,
        design: Design = .app,
        action: @escaping @MainActor () -> Void = {}
    ) {
        self.kind = kind
        self.titleLabel = AmuxLabel(title, role: .bodyEmphasis, ink: design.ink, lines: 1, alignment: .center, design: design)
        self.button = AmuxButton(
            identifier: identifier,
            label: accessibilityLabel ?? title,
            style: .control,
            design: design
        )
        super.init(design: design)
        translatesAutoresizingMaskIntoConstraints = false

        pill.translatesAutoresizingMaskIntoConstraints = false
        pill.layer.cornerRadius = design.metrics.controlRadius
        pill.layer.cornerCurve = .continuous
        pill.constrainMinSize(height: 44)
        pill.addPinnedSubview(titleLabel, insets: UIEdgeInsets(top: 11, left: 16, bottom: 11, right: 16))
        if !fill {
            setContentHuggingPriority(.required, for: .horizontal)
        }
        button.setContent(pill)
        button.onTap = action
        addPinnedSubview(button)
        applyAppearance()
    }

    public func setTitle(_ title: String, accessibilityLabel: String? = nil) {
        titleLabel.text = title
        button.accessibilityLabel = accessibilityLabel ?? title
    }

    public func setEnabled(_ enabled: Bool) {
        button.isEnabled = enabled
    }

    public func setKind(_ kind: ActionKind) {
        guard self.kind != kind else { return }
        self.kind = kind
        applyAppearance()
    }

    public override func applyAppearance() {
        super.applyAppearance()
        switch kind {
        case .primary:
            titleLabel.textColor = design.ground.uiColor
            pill.backgroundColor = design.ink.uiColor
            pill.layer.borderWidth = 0
        case .destructive:
            titleLabel.textColor = .white
            pill.backgroundColor = design.removed.uiColor
            pill.layer.borderWidth = 0
        case .quiet:
            titleLabel.textColor = design.ink.uiColor
            pill.backgroundColor = design.sunken.uiColor
            pill.layer.borderWidth = 0
        case .outline:
            titleLabel.textColor = design.ink.uiColor
            pill.backgroundColor = .clear
            pill.layer.borderWidth = 1
            pill.layer.borderColor = design.hairline.uiColor.resolvedColor(with: traitCollection).cgColor
        case .plain:
            titleLabel.textColor = design.accent.uiColor
            pill.backgroundColor = .clear
            pill.layer.borderWidth = 0
        }
    }
}

/// Pair of equal-width buttons that automatically stack vertically at
/// accessibility Dynamic Type sizes.
final class ButtonPairView: HStackView {
    init(_ buttons: [UIView]) {
        super.init(
            spacing: 10,
            alignment: .fill,
            distribution: .fillEqually,
            flipsAtAccessibilitySizes: true,
            accessibilityAlignment: .fill,
            accessibilitySpacing: 8,
            arrangedSubviews: buttons
        )
    }
}
