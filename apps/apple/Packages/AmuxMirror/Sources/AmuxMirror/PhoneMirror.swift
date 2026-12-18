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

    private init(frame: PhoneFrame, pages: Pages) {
        self.frame = Parts(frame)
        self.shared = SharedMirror(pages)
    }

    /// Empty mirror shown while the embedded runtime starts in the background,
    /// so the SwiftUI shell can mount and warm up in parallel with `phoneStart`,
    /// then hydrate in place via `adopt(_:)`.
    public static func starting() -> PhoneMirror {
        PhoneMirror(
            frame: PhoneFrame(
                tab: .agents,
                tabs: [],
                stack: [],
                back: .hidden,
                sheet: nil,
                offers: PhoneOffers(newAgent: .hidden, settings: .hidden, accounts: .hidden),
                waiting: nil,
                notMade: nil,
                gone: nil,
                keys: nil,
                offer: false
            ),
            pages: Pages(
                fleet: nil,
                newAgent: nil,
                devices: nil,
                setup: nil,
                usage: nil,
                accounts: nil,
                settings: nil,
                appearance: nil,
                pro: nil,
                account: nil,
                devicesAround: DevicesAround(asks: [], failed: [], new: false, allCurrent: false),
                agents: nil,
                crashes: nil,
                report: nil,
                export: nil,
                update: nil,
                network: nil,
                notifications: nil,
                keys: nil
            )
        )
    }

    /// Hydrates a `starting()` mirror in place from the core's first snapshot,
    /// notifying only the parts that changed so already-mounted views keep
    /// their identity.
    public func adopt(_ first: PhoneChanges) {
        if let opened = first.opened {
            frame.setIfChanged(\.tab, opened.frame.tab)
            frame.setIfChanged(\.tabs, opened.frame.tabs)
            frame.setIfChanged(\.stack, opened.frame.stack)
            frame.setIfChanged(\.back, opened.frame.back)
            frame.setIfChanged(\.sheet, opened.frame.sheet)
            frame.setIfChanged(\.offers, opened.frame.offers)
            frame.setIfChanged(\.waiting, opened.frame.waiting)
            frame.setIfChanged(\.notMade, opened.frame.notMade)
            frame.setIfChanged(\.gone, opened.frame.gone)
            frame.setIfChanged(\.keys, opened.frame.keys)
            frame.setIfChanged(\.offer, opened.frame.offer)
            shared.adopt(opened.pages)
        }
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
