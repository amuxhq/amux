import AmuxCore
import AmuxDesign
import UIKit

/// Why amux looks at the network this phone is on, said just before iOS asks.
final class LocalNetworkPrimerView: AmuxView {
    init(identifier: String, design: Design = .app, look: @escaping @MainActor () -> Void) {
        super.init(design: design)
        translatesAutoresizingMaskIntoConstraints = false
        let primer = ExplainLabel(
            String(localized: "amux looks for your devices on this network, so iOS asks for local network access next."),
            design: design
        )
        primer.isAccessibilityElement = true
        primer.accessibilityIdentifier = "\(identifier).primer"

        let button = ActionButton(
            String(localized: "Look for Devices"),
            kind: .primary,
            fill: false,
            identifier: "\(identifier).look",
            accessibilityLabel: String(localized: "Look for Devices"),
            design: design,
            action: look
        )
        let stack = VStackView(spacing: 10, alignment: .leading, arrangedSubviews: [primer, button])
        addPinnedSubview(stack)
    }
}

/// Why nothing on this network can be found, when the reason is that nobody
/// let this app look.
final class LocalNetworkRefusedView: AmuxView {
    init(
        heading: Bool,
        identifier: String,
        design: Design = .app,
        openSettings: @escaping @MainActor () -> Void
    ) {
        super.init(design: design)
        translatesAutoresizingMaskIntoConstraints = false
        let title = AmuxLabel(
            String(localized: "amux can’t see this network"),
            role: heading ? .screenTitle : .bodyEmphasis,
            ink: design.ink,
            design: design
        )
        let explain = ExplainLabel(
            String(localized: "Nobody let amux look at the network this phone is on, so no device on it can be found. Turn on Local Network for amux in Settings."),
            design: design
        )
        let button = ActionButton(
            String(localized: "Open Settings"),
            kind: .outline,
            fill: false,
            identifier: "\(identifier).settings",
            accessibilityLabel: String(localized: "Open Settings"),
            design: design,
            action: openSettings
        )
        let stack = VStackView(spacing: 10, alignment: .leading, arrangedSubviews: [title, explain, button])
        addPinnedSubview(stack)
        accessibilityIdentifier = "\(identifier).refused"
        accessibilityValue = String(localized: "amux can’t see this network")
    }
}
