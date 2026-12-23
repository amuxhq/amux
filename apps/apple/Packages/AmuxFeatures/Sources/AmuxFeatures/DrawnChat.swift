import UIKit

/// A chat's page drawn by the core's own toolkit rather than by views of
/// this package, with the app's bar around it and the field one writes in as
/// the one native view on it.
@MainActor
public struct DrawnChat {
    public let view: UIView
    /// Has a view stand where the page has room for the field.
    public let hasField: (UIView) -> Void
    /// How tall the field wants to be at the width it has.
    public let fieldTall: (CGFloat) -> Void
    /// The field took the keyboard, or let it go.
    public let fieldHasKeyboard: (Bool) -> Void

    public init(
        view: UIView,
        hasField: @escaping (UIView) -> Void,
        fieldTall: @escaping (CGFloat) -> Void,
        fieldHasKeyboard: @escaping (Bool) -> Void
    ) {
        self.view = view
        self.hasField = hasField
        self.fieldTall = fieldTall
        self.fieldHasKeyboard = fieldHasKeyboard
    }
}

/// What a drawn page has the screen around it do.
@MainActor
public protocol DrawnChatHost: AnyObject {
    /// Asks which photos, or else which files, go with the message.
    func pick(photos: Bool)
    /// Takes what is half written in the field as it is.
    func finishWriting()
    func leaveField()
}
