import AmuxCore
import AmuxDesign
import UIKit

/// The words of the subscribe offer, apart from the view that draws them.
public enum SubscribeCopy {
    public static let headline = "Relayed connections need Pro"

    public static func detail(host: String?) -> String {
        guard let host else {
            return """
                Pro relays connections when this phone and this device aren’t on the same \
                network. Devices on this network connect without it.
                """
        }
        return """
            Pro relays connections when this phone and \(host) aren’t on the same \
            network. Devices on this network connect without it.
            """
    }
}

/// Reaching machines the relay can see and this account may not tunnel to.
public final class SubscribeCallToActionView: AmuxView {
    private let headlineLabel: AmuxLabel
    private let detailLabel: AmuxLabel
    private let buyButton: ActionButton

    public init(
        host: String?,
        identifier: String = "subscribe",
        design: Design = .app,
        subscribe: @escaping @MainActor () -> Void
    ) {
        let detail = SubscribeCopy.detail(host: host)
        self.headlineLabel = AmuxLabel(SubscribeCopy.headline, role: .bodyEmphasis, ink: design.ink, design: design)
        self.detailLabel = AmuxLabel(detail, role: .caption, ink: design.inkMuted, design: design)
        self.buyButton = ActionButton(
            String(localized: "Subscribe"),
            kind: .primary,
            fill: true,
            identifier: "\(identifier).buy",
            accessibilityLabel: String(localized: "Subscribe"),
            design: design,
            action: subscribe
        )
        super.init(design: design)
        translatesAutoresizingMaskIntoConstraints = false
        let words = VStackView(spacing: 3, arrangedSubviews: [headlineLabel, detailLabel])
        let stack = VStackView(spacing: 12, arrangedSubviews: [words, buyButton])
        addPinnedSubview(stack)
        isAccessibilityElement = false
        accessibilityIdentifier = identifier
        accessibilityLabel = SubscribeCopy.headline
        accessibilityValue = detail
    }
}
