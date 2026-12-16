import AmuxAppCore

/// The phone app's screen as its views read it: a copy of the core's, kept
/// level by what the core hands over and changed by nothing else.
@MainActor
public final class PhoneMirror {
    public let frame: Parts<PhoneFrame>
    public let shared: SharedMirror

    /// Starts from the first thing the core hands over, which has the whole
    /// screen.
    public init(_ first: PhoneChanges) {
        guard let opened = first.opened else { preconditionFailure("a screen starts whole") }
        frame = Parts(opened.frame)
        shared = SharedMirror(opened.pages)
        apply(first)
    }

    /// Brings it level. What only the platform can do is left to whoever
    /// runs the core.
    public func apply(_ changes: PhoneChanges) {
        for part in changes.frame {
            switch part {
            case .tab(let now): frame.set(\.tab, now)
            case .tabs(let now): frame.set(\.tabs, now)
            case .stack(let now): frame.set(\.stack, now)
            case .back(let now): frame.set(\.back, now)
            case .sheet(let now): frame.set(\.sheet, now)
            case .offers(let now): frame.set(\.offers, now)
            case .waiting(let now): frame.set(\.waiting, now)
            case .notMade(let now): frame.set(\.notMade, now)
            case .gone(let now): frame.set(\.gone, now)
            case .keys(let now): frame.set(\.keys, now)
            case .accountOffer(let now): frame.set(\.offer, now)
            }
        }
        shared.apply(changes.shared)
    }

    /// A chat the core has open.
    public func chat(_ id: ChatId) -> ChatMirror? {
        shared.chats[id]
    }
}

extension PhoneOfferView {
    /// What pressing it asks of the core, while it is offered and can be done.
    public var intent: PhoneIntent? {
        if case .ready(let intent) = self { intent } else { nil }
    }
}
