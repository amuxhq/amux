import UIKit

/// A chat's page drawn by the core's own toolkit rather than by views of
/// this package, with the app's bar around it and one native view at its
/// foot: what is written in and all that stands over it.
@MainActor
public struct DrawnChat {
    public let view: UIView
    /// Has a view stand at the page's foot, over the keyboard.
    public let standAtFoot: (UIView) -> Void
    /// How tall that view wants to be at the width it has.
    public let footTall: (CGFloat) -> Void

    public init(
        view: UIView,
        standAtFoot: @escaping (UIView) -> Void,
        footTall: @escaping (CGFloat) -> Void
    ) {
        self.view = view
        self.standAtFoot = standAtFoot
        self.footTall = footTall
    }
}
