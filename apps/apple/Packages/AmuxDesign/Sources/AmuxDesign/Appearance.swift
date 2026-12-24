import UIKit

/// The two appearances every screen is drawn and captured in.
public enum Appearance: String, Sendable, CaseIterable, Codable {
    case light
    case dark
}

public extension Appearance {
    var uiInterfaceStyle: UIUserInterfaceStyle {
        switch self {
        case .light: .light
        case .dark: .dark
        }
    }
}
