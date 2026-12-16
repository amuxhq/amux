import AmuxAppCore
import AmuxCore
import Foundation

/// What the scripted App Store will answer, in the door's own words.
public struct StoreScript: Codable, Sendable, Equatable {
    public var selling = true
    public var purchase = "bought"
    public var restore = "nothingToRestore"
    public var reason = "the App Store could not complete this purchase"
    public var approve = false
    public var latencyMillis = 0

    public init() {}

    public init(from decoder: any Decoder) throws {
        let fields = try decoder.container(keyedBy: CodingKeys.self)
        selling = try fields.decodeIfPresent(Bool.self, forKey: .selling) ?? selling
        purchase = try fields.decodeIfPresent(String.self, forKey: .purchase) ?? purchase
        restore = try fields.decodeIfPresent(String.self, forKey: .restore) ?? restore
        reason = try fields.decodeIfPresent(String.self, forKey: .reason) ?? reason
        approve = try fields.decodeIfPresent(Bool.self, forKey: .approve) ?? approve
        latencyMillis = try fields.decodeIfPresent(Int.self, forKey: .latencyMillis)
            ?? latencyMillis
    }

    public static let offered: [StorePlan] = [
        StorePlan(product: AppStoreFront.monthlyID, yearly: false, price: "£7.99", saving: nil),
        StorePlan(product: AppStoreFront.yearlyID, yearly: true, price: "£79.99", saving: "2 months free"),
    ]

    public static let signedTransaction = "scripted.signed.transaction"
}

/// The App Store, scripted against `PhoneStoreClient` for journeys and tests.
public final class ScriptedPhoneStore: PhoneStoreClient, @unchecked Sendable {
    private let lock = NSLock()
    private var state: StoreScript
    private var recorded: [String] = []
    private var holding: [SignedPurchase] = []
    private var listeners: [AsyncStream<SignedPurchase>.Continuation] = []

    public init(script: StoreScript = StoreScript()) {
        self.state = script
    }

    public var calls: [String] { lock.withLock { recorded } }
    public var held: [SignedPurchase] { lock.withLock { holding } }

    public var script: StoreScript {
        get { lock.withLock { state } }
        set {
            let shouldApprove = lock.withLock { () -> Bool in
                state = newValue
                return newValue.approve
            }
            if shouldApprove { approve() }
        }
    }

    public func reset() {
        lock.withLock {
            recorded = []
            holding = []
        }
    }

    private func record(_ call: String) -> StoreScript {
        lock.withLock {
            recorded.append(call)
            return state
        }
    }

    private func wait(_ state: StoreScript) async {
        guard state.latencyMillis > 0 else { return }
        try? await Task.sleep(for: .milliseconds(state.latencyMillis))
    }

    public func plans() async -> StoreNews {
        let state = record("plans")
        await wait(state)
        return .plans(state.selling ? StoreScript.offered : [])
    }

    public func buy(product: String) async -> StoreNews {
        let state = record("buy \(product)")
        await wait(state)
        return outcome(state.purchase, product: product, reason: state.reason)
    }

    public func restore() async -> StoreNews {
        let state = record("restore")
        await wait(state)
        return outcome(state.restore, product: AppStoreFront.yearlyID, reason: state.reason)
    }

    public func finish(id: String) async {
        lock.withLock {
            recorded.append("finish \(id)")
            holding.removeAll { $0.id == id }
        }
    }

    public func unfinished() async -> [SignedPurchase] {
        lock.withLock {
            recorded.append("unfinished")
            return holding
        }
    }

    public func approvals() -> AsyncStream<SignedPurchase> {
        AsyncStream { continuation in
            lock.withLock { listeners.append(continuation) }
        }
    }

    public func approve(_ product: String = AppStoreFront.yearlyID) {
        let purchase = SignedPurchase(
            store: .appStore,
            id: "scripted-approval",
            product: product,
            signed: StoreScript.signedTransaction
        )
        let listening = lock.withLock { () -> [AsyncStream<SignedPurchase>.Continuation] in
            holding.append(purchase)
            return listeners
        }
        for listener in listening { listener.yield(purchase) }
    }

    private func outcome(_ declared: String, product: String, reason: String) -> StoreNews {
        switch declared {
        case "pending":
            return .pending
        case "cancelled":
            return .cancelled
        case "nothingToRestore":
            return .nothingToRestore
        case "fails":
            return .failed(reason)
        default:
            let purchase = SignedPurchase(
                store: .appStore,
                id: "scripted-transaction",
                product: product,
                signed: StoreScript.signedTransaction
            )
            lock.withLock { holding.append(purchase) }
            return .bought(purchase)
        }
    }
}
