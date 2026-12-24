import AmuxAppCore
import Foundation
import StoreKit

/// StoreKit abstraction used by the iPhone app, so driven builds can plug in
/// a scripted store without touching StoreKit.
public protocol PhoneStoreClient: Sendable {
    func plans() async -> StoreNews
    func buy(product: String) async -> StoreNews
    func restore() async -> StoreNews
    func finish(id: String) async
    func unfinished() async -> [AmuxAppCore.SignedPurchase]
    func approvals() -> AsyncStream<AmuxAppCore.SignedPurchase>
}

/// The App Store, as this app uses it.
///
/// Everything StoreKit is here and nowhere else. Each method returns the
/// `AmuxAppCore.StoreNews` / `SignedPurchase` values the Rust core expects.
public struct AppStoreFront: PhoneStoreClient {
    public static let monthlyID = "amux_pro_monthly"
    public static let yearlyID = "amux_pro_yearly"
    public static let identifiers = [monthlyID, yearlyID]

    private let identifiers: [String]

    public init(identifiers: [String] = AppStoreFront.identifiers) {
        self.identifiers = identifiers
    }

    public func plans() async -> StoreNews {
        let products: [Product]
        do {
            products = try await Product.products(for: identifiers)
        } catch {
            return .closed(error.localizedDescription)
        }
        var plans = products.compactMap(Self.plan)
        if let year = plans.firstIndex(where: \.yearly) {
            plans[year].saving = await Self.firstYear(products) ?? Self.monthsFree(products)
        }
        return .plans(plans.sorted { !$0.yearly && $1.yearly })
    }

    public func buy(product productID: String) async -> StoreNews {
        let products: [Product]
        do {
            products = try await Product.products(for: [productID])
        } catch {
            return .closed(error.localizedDescription)
        }
        guard let product = products.first else {
            return .closed("the App Store has no such subscription")
        }
        let result: Product.PurchaseResult
        do {
            result = try await product.purchase()
        } catch {
            return .failed(error.localizedDescription)
        }
        switch result {
        case .success(let verification):
            return Self.purchase(verification).map(StoreNews.bought)
                ?? .failed("the App Store could not verify that purchase")
        case .userCancelled: return .cancelled
        case .pending: return .pending
        @unknown default:
            return .failed("the App Store answered in a way this app does not know")
        }
    }

    public func restore() async -> StoreNews {
        do {
            try await AppStore.sync()
        } catch {
            if case .userCancelled? = error as? StoreKitError { return .cancelled }
            return .failed(error.localizedDescription)
        }
        for await entitlement in Transaction.currentEntitlements {
            guard let purchase = Self.purchase(entitlement) else { continue }
            if identifiers.contains(purchase.product) { return .bought(purchase) }
        }
        return .nothingToRestore
    }

    public func finish(id: String) async {
        for await unfinished in Transaction.unfinished {
            guard case .verified(let transaction) = unfinished else { continue }
            guard String(transaction.id) == id else { continue }
            await transaction.finish()
            return
        }
    }

    public func unfinished() async -> [AmuxAppCore.SignedPurchase] {
        var held: [AmuxAppCore.SignedPurchase] = []
        for await result in Transaction.unfinished {
            guard let purchase = Self.purchase(result) else { continue }
            if identifiers.contains(purchase.product) { held.append(purchase) }
        }
        return held
    }

    public func approvals() -> AsyncStream<AmuxAppCore.SignedPurchase> {
        AsyncStream { continuation in
            let listening = Task {
                for await result in Transaction.updates {
                    guard let purchase = Self.purchase(result) else { continue }
                    if identifiers.contains(purchase.product) { continuation.yield(purchase) }
                }
                continuation.finish()
            }
            continuation.onTermination = { _ in listening.cancel() }
        }
    }

    private static func purchase(_ result: VerificationResult<Transaction>) -> AmuxAppCore.SignedPurchase? {
        guard case .verified(let transaction) = result else { return nil }
        return AmuxAppCore.SignedPurchase(
            store: .appStore,
            id: String(transaction.id),
            product: transaction.productID,
            signed: result.jwsRepresentation
        )
    }

    /// The yearly plan's discounted first year, where the App Store would
    /// still give this Apple Account one.
    private static func firstYear(_ products: [Product]) async -> String? {
        guard let subscription = products.first(where: { $0.id == yearlyID })?.subscription,
              let offer = subscription.introductoryOffer,
              offer.paymentMode == .payUpFront,
              await subscription.isEligibleForIntroOffer
        else { return nil }
        return "First year \(offer.displayPrice)"
    }

    private static func monthsFree(_ products: [Product]) -> String? {
        guard let monthly = products.first(where: { $0.id == monthlyID })?.price,
              let yearly = products.first(where: { $0.id == yearlyID })?.price,
              monthly > 0
        else { return nil }
        let year = (yearly as NSDecimalNumber).doubleValue
        let month = (monthly as NSDecimalNumber).doubleValue
        let free = Int((12 - year / month).rounded())
        guard free >= 1 else { return nil }
        return free == 1 ? "1 month free" : "\(free) months free"
    }

    private static func plan(_ product: Product) -> StorePlan? {
        guard let subscription = product.subscription else { return nil }
        let yearly: Bool
        switch (subscription.subscriptionPeriod.unit, subscription.subscriptionPeriod.value) {
        case (.month, 1): yearly = false
        case (.year, 1): yearly = true
        default: return nil
        }
        return StorePlan(product: product.id, yearly: yearly, price: product.displayPrice, saving: nil)
    }
}
