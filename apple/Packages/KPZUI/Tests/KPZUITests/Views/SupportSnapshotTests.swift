import SwiftUI
import Testing

@testable import KPZUI

@MainActor
@Test func supportPaneSnapshot() async throws {
    let store = FakeSupportStore()
    await store.set(outcome: .purchased)
    let defaults = UserDefaults(suiteName: "support-snap-\(UUID().uuidString)")!
    let model = SupportModel(store: store, productIDs: ["x"], defaults: defaults)
    await model.open()
    await model.buy(model.products[1])  // subscription: thanks + manage
    for (scheme, suffix) in [(ColorScheme.light, "light"), (.dark, "dark")] {
        let url = try Snapshot.write(
            SupportSettings(model: model), name: "Support-\(suffix)", size: CGSize(width: 480, height: 580),
            colorScheme: scheme, mode: .hostingView)
        #expect(FileManager.default.fileExists(atPath: url.path))
    }
}
