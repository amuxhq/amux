import AmuxDesign
import UIKit

/// The terminal surface for a store the runtime cannot use.
public final class StoreFailureController: AmuxViewController {
    private let message: String
    private let relaunch: @MainActor () -> Void

    public init(
        message: String,
        design: Design = .app,
        relaunch: @escaping @MainActor () -> Void
    ) {
        self.message = message
        self.relaunch = relaunch
        super.init(design: design)
    }

    public override func viewDidLoad() {
        super.viewDidLoad()
        let ground = GroundView(design: design)
        view.addPinnedSubview(ground)
        view.accessibilityIdentifier = "store-failure"
        view.accessibilityValue = message

        let icon = AmuxIconView(.hardDrive, size: 39, tint: design.inkMuted.uiColor)
        let title = AmuxLabel(String(localized: "Store unavailable"), role: .screenTitle, ink: design.ink, design: design)
        title.accessibilityIdentifier = "store-failure.title"
        title.accessibilityValue = String(localized: "Store unavailable")

        let cause = AmuxLabel(
            String(localized: "amux stopped because it can’t use this account’s store."),
            role: .body, ink: design.inkMuted, design: design
        )
        cause.accessibilityIdentifier = "store-failure.cause"

        let remedy = AmuxLabel(message, role: .monoSmall, ink: design.inkFaint, design: design)
        remedy.accessibilityIdentifier = "store-failure.remedy"
        remedy.accessibilityValue = message

        let button = ActionButton(
            String(localized: "Relaunch"),
            kind: .primary,
            fill: true,
            identifier: "store-failure.relaunch",
            accessibilityLabel: String(localized: "Relaunch"),
            design: design,
            action: relaunch
        )

        let content = VStackView(spacing: 0, alignment: .leading, arrangedSubviews: [icon, title, cause, remedy])
        content.setCustomSpacing(18, after: icon)
        content.setCustomSpacing(8, after: title)
        content.setCustomSpacing(22, after: cause)

        view.addSubview(content)
        view.addSubview(button)
        NSLayoutConstraint.activate([
            content.topAnchor.constraint(equalTo: view.safeAreaLayoutGuide.topAnchor, constant: 72),
            content.leadingAnchor.constraint(equalTo: view.leadingAnchor, constant: design.metrics.gutter),
            content.trailingAnchor.constraint(equalTo: view.trailingAnchor, constant: -design.metrics.gutter),
            button.leadingAnchor.constraint(equalTo: view.leadingAnchor, constant: design.metrics.gutter),
            button.trailingAnchor.constraint(equalTo: view.trailingAnchor, constant: -design.metrics.gutter),
            button.bottomAnchor.constraint(equalTo: view.safeAreaLayoutGuide.bottomAnchor, constant: -24),
        ])
    }
}
