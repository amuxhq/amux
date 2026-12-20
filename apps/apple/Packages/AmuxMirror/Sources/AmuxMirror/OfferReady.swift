import AmuxAppCore

extension Offer {
    /// What doing it does, while it can be done.
    public var ready: Act? {
        if case .ready(let act) = self { act } else { nil }
    }
}
