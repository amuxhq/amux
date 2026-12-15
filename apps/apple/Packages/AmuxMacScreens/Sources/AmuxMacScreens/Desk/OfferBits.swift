import AmuxAppCore
import AmuxValues
import SwiftUI

extension Offer {
    /// What was asked for before is still on its way.
    var working: Bool {
        if case .disabled(.working) = self { true } else { false }
    }
}

extension DeskDoing {
    /// A switch or a tick as the core has it: on or off, and pressing it
    /// does the offer that turns it the other way.
    @MainActor func flip(_ on: Bool, _ turn: Offer) -> Binding<Bool> {
        Binding(get: { on }, set: { now in if now != on { press(turn) } })
    }

    /// A switch with one offer for each way.
    @MainActor func flip(_ on: Bool, on turnOn: Offer, off turnOff: Offer) -> Binding<Bool> {
        Binding(get: { on }, set: { now in if now != on { press(now ? turnOn : turnOff) } })
    }

    /// Shown while the core has something, put away by its offer when the
    /// person dismisses what shows it.
    @MainActor func shown(_ there: Bool, putAway: Offer?) -> Binding<Bool> {
        Binding(get: { there }, set: { now in if !now, there, let putAway { press(putAway) } })
    }
}
