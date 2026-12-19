// The optional support purchase (D26): tips and a support subscription through Apple's
// in-app purchase. They unlock nothing. This file is the whole StoreKit surface; nothing
// here runs until the user has opened the Support pane (D1: the app opens no connection of
// its own, StoreKit talks to Apple through the system). Nothing about purchases is stored
// or logged.

import Foundation
import StoreKit

/// What a support product is.
public enum SupportProductKind: Sendable, Equatable {
    /// A one-time tip.
    case consumable
    /// An auto-renewable support subscription.
    case subscription
}

/// A support product as the store describes it: Apple's own name and price text.
public struct SupportProduct: Sendable, Equatable, Identifiable {
    public let id: String
    public let displayName: String
    public let displayPrice: String
    public let price: Decimal
    public let kind: SupportProductKind

    public init(id: String, displayName: String, displayPrice: String, price: Decimal, kind: SupportProductKind) {
        self.id = id
        self.displayName = displayName
        self.displayPrice = displayPrice
        self.price = price
        self.kind = kind
    }
}

/// How a purchase ended. Pending (Ask to Buy) and cancelled are not errors.
public enum SupportPurchaseOutcome: Sendable, Equatable {
    case purchased
    case pending
    case cancelled
}

/// The purchase service behind the Support pane. A fake drives the tests.
public protocol SupportStore: Sendable {
    /// Asks the store for these products. Unknown IDs are left out.
    func loadProducts(ids: [String]) async throws -> [SupportProduct]
    /// Buys one product and finishes the verified transaction.
    func purchase(id: String) async throws -> SupportPurchaseOutcome
    /// The IDs of subscriptions that are active now (verified entitlements).
    func activeSubscriptionIDs() async -> Set<String>
    /// Starts watching for transaction updates (renewals, purchases finished elsewhere) and
    /// finishes each verified one. Idempotent. Called only after the pane was opened once.
    func startListening() async
    /// Syncs purchases with the App Store; only on the user's click.
    func restore() async throws
}

/// The product IDs the build was given (`KPZ_SUPPORT_PRODUCTS`, space-separated, in Info.plist
/// as `KPZSupportProducts`). Empty: the Support pane is not offered.
public enum SupportConfiguration {
    public static let infoKey = "KPZSupportProducts"

    public static func productIDs(from bundle: Bundle = .main) -> [String] {
        parse(bundle.object(forInfoDictionaryKey: infoKey) as? String)
    }

    /// Splits the setting on white space; an unexpanded `$(...)` placeholder counts as empty.
    public static func parse(_ value: String?) -> [String] {
        guard let value else { return [] }
        var seen = Set<String>()
        return value.split(whereSeparator: \.isWhitespace).map(String.init)
            .filter { !$0.hasPrefix("$(") && seen.insert($0).inserted }
    }
}

public enum SupportStoreError: Error, Sendable {
    case unverified
}

/// StoreKit 2 behind `SupportStore`.
public actor StoreKitSupportStore: SupportStore {
    private var products: [String: Product] = [:]
    private var listener: Task<Void, Never>?

    public init() {}

    public func loadProducts(ids: [String]) async throws -> [SupportProduct] {
        let loaded = try await Product.products(for: ids)
        products = Dictionary(uniqueKeysWithValues: loaded.map { ($0.id, $0) })
        return loaded.compactMap { product in
            let kind: SupportProductKind
            switch product.type {
            case .consumable: kind = .consumable
            case .autoRenewable: kind = .subscription
            default: return nil
            }
            return SupportProduct(
                id: product.id, displayName: product.displayName,
                displayPrice: product.displayPrice, price: product.price, kind: kind)
        }
    }

    public func purchase(id: String) async throws -> SupportPurchaseOutcome {
        guard let product = products[id] else { throw SupportStoreError.unverified }
        switch try await product.purchase() {
        case .success(let verification):
            guard case .verified(let transaction) = verification else { throw SupportStoreError.unverified }
            await transaction.finish()
            return .purchased
        case .pending: return .pending
        case .userCancelled: return .cancelled
        @unknown default: return .cancelled
        }
    }

    public func activeSubscriptionIDs() async -> Set<String> {
        var active = Set<String>()
        for await entitlement in Transaction.currentEntitlements {
            if case .verified(let transaction) = entitlement, transaction.productType == .autoRenewable,
                transaction.revocationDate == nil
            {
                active.insert(transaction.productID)
            }
        }
        return active
    }

    public func startListening() {
        guard listener == nil else { return }
        listener = Task.detached {
            for await update in Transaction.updates {
                if case .verified(let transaction) = update { await transaction.finish() }
            }
        }
    }

    public func restore() async throws {
        try await AppStore.sync()
    }
}
