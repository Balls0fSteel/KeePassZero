import Foundation
import KPZPlatform
import Testing

@testable import KPZUI

actor FakeSupportStore: SupportStore {
    var listening = false
    var loadCalls = 0
    var restores = 0
    var outcome: SupportPurchaseOutcome = .purchased
    var failPurchase = false
    var active: Set<String> = []
    let products: [SupportProduct]

    init(products: [SupportProduct] = FakeSupportStore.demo) { self.products = products }

    static let demo = [
        SupportProduct(id: "t.large", displayName: "Large tip", displayPrice: "$4.99", price: 4.99, kind: .consumable),
        SupportProduct(id: "m.monthly", displayName: "Monthly support", displayPrice: "$2.99", price: 2.99, kind: .subscription),
        SupportProduct(id: "t.small", displayName: "Small tip", displayPrice: "$1.99", price: 1.99, kind: .consumable),
    ]

    func set(outcome: SupportPurchaseOutcome) { self.outcome = outcome }
    func set(failPurchase: Bool) { self.failPurchase = failPurchase }
    func loadProducts(ids: [String]) async throws -> [SupportProduct] { loadCalls += 1; return products }
    func purchase(id: String) async throws -> SupportPurchaseOutcome {
        if failPurchase { throw SupportStoreError.unverified }
        if outcome == .purchased, id == "m.monthly" { active.insert(id) }
        return outcome
    }
    func activeSubscriptionIDs() async -> Set<String> { active }
    func startListening() async { listening = true }
    func restore() async throws { restores += 1 }
}

@MainActor
private func make(_ store: FakeSupportStore, ids: [String] = ["t.small"]) -> (SupportModel, UserDefaults) {
    let defaults = UserDefaults(suiteName: "support-\(UUID().uuidString)")!
    return (SupportModel(store: store, productIDs: ids, defaults: defaults), defaults)
}

@MainActor
@Test func nothingHappensBeforeTheUserOpensThePane() async {
    let store = FakeSupportStore()
    let (model, _) = make(store)
    await model.resume()
    #expect(await !store.listening)
    #expect(await store.loadCalls == 0)
    #expect(model.products.isEmpty)
}

@MainActor
@Test func openingLoadsSortedProductsAndStartsTheListener() async {
    let store = FakeSupportStore()
    let (model, defaults) = make(store)
    await model.open()
    #expect(model.products.map(\.id) == ["t.small", "m.monthly", "t.large"])
    #expect(await store.listening)
    #expect(defaults.bool(forKey: SupportModel.openedKey))
}

@MainActor
@Test func listenerResumesAtLaunchOnlyAfterAnEarlierOpen() async {
    let store = FakeSupportStore()
    let (model, defaults) = make(store)
    defaults.set(true, forKey: SupportModel.openedKey)
    await model.resume()
    #expect(await store.listening)
    #expect(await store.loadCalls == 0)
}

@MainActor
@Test func noProductIDsMeansNoPaneAndNoStoreWork() async {
    let store = FakeSupportStore()
    let (model, defaults) = make(store, ids: [])
    #expect(!model.isAvailable)
    await model.open()
    #expect(await !store.listening)
    #expect(await store.loadCalls == 0)
    #expect(!defaults.bool(forKey: SupportModel.openedKey))
}

@MainActor
@Test func purchaseThanksAndSubscriptionIsRemembered() async {
    let store = FakeSupportStore()
    let (model, _) = make(store)
    await model.open()
    await model.buy(model.products[0])
    #expect(model.notice == .thanks)
    #expect(!model.hasActiveSubscription)
    await model.buy(model.products[1])
    #expect(model.hasActiveSubscription)
}

@MainActor
@Test func pendingAndCancelledAreQuiet() async {
    let store = FakeSupportStore()
    let (model, _) = make(store)
    await model.open()
    await store.set(outcome: .pending)
    await model.buy(model.products[0])
    #expect(model.notice == nil)
    await store.set(outcome: .cancelled)
    await model.buy(model.products[0])
    #expect(model.notice == nil)
}

@MainActor
@Test func failedPurchaseShowsTheError() async {
    let store = FakeSupportStore()
    let (model, _) = make(store)
    await model.open()
    await store.set(failPurchase: true)
    await model.buy(model.products[0])
    #expect(model.notice == .error)
    #expect(model.purchasing == nil)
}

@MainActor
@Test func restoreOnlyWhenAsked() async {
    let store = FakeSupportStore()
    let (model, _) = make(store)
    await model.open()
    #expect(await store.restores == 0)
    await model.restore()
    #expect(await store.restores == 1)
}
