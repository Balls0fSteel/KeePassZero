// The Support pane's model (D26). Everything here waits for the user: the store is not
// touched before `open()`, and nothing is stored but one flag saying the pane was opened.

import Foundation
import KPZPlatform
import Observation

@MainActor
@Observable
public final class SupportModel {
    /// What the pane shows after a purchase attempt.
    public enum Notice: Equatable, Sendable {
        case thanks
        case error
    }

    public private(set) var products: [SupportProduct] = []
    public private(set) var isLoading = false
    public private(set) var loadFailed = false
    public private(set) var purchasing: String?
    public private(set) var notice: Notice?
    public private(set) var activeSubscriptions: Set<String> = []

    public var hasActiveSubscription: Bool { !activeSubscriptions.isEmpty }

    /// The product IDs this build offers; empty hides the pane.
    public let productIDs: [String]
    public var isAvailable: Bool { !productIDs.isEmpty }

    static let openedKey = "supportPaneOpened"
    private let store: any SupportStore
    private let defaults: UserDefaults

    public init(store: any SupportStore, productIDs: [String], defaults: UserDefaults) {
        self.store = store
        self.productIDs = productIDs
        self.defaults = defaults
    }

    /// At launch: only a user who opened the pane before gets the transaction listener
    /// (it finishes renewals); products are not loaded.
    public func resume() async {
        guard isAvailable, defaults.bool(forKey: Self.openedKey) else { return }
        await store.startListening()
    }

    /// The user opened the Support pane: remember it, start the listener, load products.
    public func open() async {
        guard isAvailable else { return }
        defaults.set(true, forKey: Self.openedKey)
        await store.startListening()
        guard !isLoading else { return }
        isLoading = true
        defer { isLoading = false }
        do {
            let loaded = try await store.loadProducts(ids: productIDs)
            products = loaded.sorted { ($0.price, $0.id) < ($1.price, $1.id) }
            loadFailed = false
        } catch {
            loadFailed = true
        }
        activeSubscriptions = await store.activeSubscriptionIDs()
    }

    public func buy(_ product: SupportProduct) async {
        guard purchasing == nil else { return }
        purchasing = product.id
        notice = nil
        defer { purchasing = nil }
        do {
            switch try await store.purchase(id: product.id) {
            case .purchased:
                notice = .thanks
                activeSubscriptions = await store.activeSubscriptionIDs()
            case .pending, .cancelled:
                break  // quiet
            }
        } catch {
            notice = .error
        }
    }

    /// The user clicked Restore (subscriptions only).
    public func restore() async {
        notice = nil
        do {
            try await store.restore()
            activeSubscriptions = await store.activeSubscriptionIDs()
        } catch {
            notice = .error
        }
    }
}
