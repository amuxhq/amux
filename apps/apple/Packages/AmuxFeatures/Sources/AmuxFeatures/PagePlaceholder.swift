import AmuxDesign
import UIKit

/// A pushed page whose content is not here: still on its way, there being
/// nothing to show, or the host not answering.
public final class PagePlaceholderView: AmuxView {
    public enum Showing: Equatable, Sendable {
        case waiting(String)
        case empty(title: String, detail: String)
        case failed(title: String, reason: String)
    }

    private let ground: GroundView
    private let container = UIView()

    public init(_ showing: Showing, identifier: String, design: Design = .app) {
        self.ground = GroundView(design: design)
        super.init(design: design)
        translatesAutoresizingMaskIntoConstraints = false
        addPinnedSubview(ground)
        container.translatesAutoresizingMaskIntoConstraints = false
        addSubview(container)
        NSLayoutConstraint.activate([
            container.topAnchor.constraint(equalTo: safeAreaLayoutGuide.topAnchor, constant: Space.l),
            container.leadingAnchor.constraint(equalTo: leadingAnchor, constant: design.metrics.gutter),
            container.trailingAnchor.constraint(equalTo: trailingAnchor, constant: -design.metrics.gutter),
        ])
        show(showing, identifier: identifier)
    }

    public func show(_ showing: Showing, identifier: String) {
        for subview in container.subviews { subview.removeFromSuperview() }
        switch showing {
        case .waiting(let what):
            let mark = StateMarkView(state: .working, design: design)
            let label = AmuxLabel(what, role: .bodyEmphasis, ink: design.ink, design: design)
            let row = HStackView(spacing: 10, alignment: .center, arrangedSubviews: [mark, label, UIView()])
            row.isAccessibilityElement = true
            row.accessibilityIdentifier = "\(identifier).waiting"
            row.accessibilityLabel = what
            row.accessibilityValue = what
            container.addPinnedSubview(row)
        case .empty(let title, let detail):
            let heading = AmuxLabel(title, role: .screenTitle, ink: design.ink, design: design)
            let explain = ExplainLabel(detail, design: design)
            let stack = VStackView(spacing: 8, arrangedSubviews: [heading, explain])
            stack.isAccessibilityElement = true
            stack.accessibilityIdentifier = "\(identifier).empty"
            stack.accessibilityLabel = "\(title), \(detail)"
            stack.accessibilityValue = detail
            container.addPinnedSubview(stack)
        case .failed(let title, let reason):
            let heading = AmuxLabel(title, role: .screenTitle, ink: design.ink, design: design)
            let body = AmuxLabel(reason, role: .detail, ink: design.removed, design: design)
            let stack = VStackView(spacing: 8, arrangedSubviews: [heading, body])
            stack.isAccessibilityElement = true
            stack.accessibilityIdentifier = "\(identifier).failure"
            stack.accessibilityLabel = "\(title), \(reason)"
            stack.accessibilityValue = reason
            container.addPinnedSubview(stack)
        }
    }
}

/// View controller wrapper around `PagePlaceholderView`.
public final class PagePlaceholderController: AmuxViewController {
    private let placeholder: PagePlaceholderView

    public init(_ showing: PagePlaceholderView.Showing, identifier: String, design: Design = .app) {
        self.placeholder = PagePlaceholderView(showing, identifier: identifier, design: design)
        super.init(design: design)
        navigationItem.largeTitleDisplayMode = .never
        navigationItem.backButtonDisplayMode = .minimal
    }

    public override func viewDidLoad() {
        super.viewDidLoad()
        view.addPinnedSubview(placeholder)
    }

    public func update(_ showing: PagePlaceholderView.Showing, identifier: String) {
        placeholder.show(showing, identifier: identifier)
    }
}
