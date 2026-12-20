import Foundation

/// What floats over content, in one of the two finishes this app uses.
///
/// Glass is for the controls and for the conversation's bottom chrome: the
/// pill, the round icon buttons, the changes chip, the tab bar, and the
/// composer with the strip of work above it.
///
/// A panel that carries content to be read — an ask, a card, a menu, the
/// home's groups of rows — is frosted material with a hairline rim instead.
///
/// UIKit implementations (`GroundView`, `FrostedView`, `SurfaceView`,
/// `HairlineView`) live in `UIKit/SurfaceView.swift`.
public enum Frost: Sendable {
    /// Liquid glass, for controls and the conversation's bottom chrome.
    case glass
    /// Frosted material with a hairline rim, for panels that carry content.
    case panel
}

public enum Glass {
    /// How much ground is washed in under the material.
    public static let wash: Double = 0.78
    /// How far back the content goes when something opens over it.
    public static let scrim: Double = 0.25
}
