import AmuxAppCore
import SwiftUI

/// A button that does what the core offers: not there while it is hidden,
/// and not pressed while it is disabled.
public struct OfferButton<Label: View>: View {
    private let offer: Offer
    private let act: (Act) -> Void
    private let label: Label

    public init(_ offer: Offer, act: @escaping (Act) -> Void, @ViewBuilder label: () -> Label) {
        self.offer = offer
        self.act = act
        self.label = label()
    }

    public var body: some View {
        if offer != .hidden {
            Button {
                if let ready = offer.ready { act(ready) }
            } label: {
                label
            }
            .disabled(offer.ready == nil)
        }
    }
}

extension Offer {
    /// What doing it does, while it can be done.
    public var ready: Act? {
        if case .ready(let act) = self { act } else { nil }
    }
}
