// Wave-0 checks: the public API exists and the in-memory fakes and settings behave.
// TODO(wave1): tests for bookmarks, coordinated reads, recent list, lock triggers, clipboard.

import Foundation
import Testing

@testable import KPZPlatform

@MainActor
private func freshDefaults() -> UserDefaults {
    let name = "KPZPlatformTests.\(UUID().uuidString)"
    let defaults = UserDefaults(suiteName: name)!
    defaults.removePersistentDomain(forName: name)
    return defaults
}

@MainActor
@Test func settingsDefaults() {
    let settings = AppSettings(defaults: freshDefaults())
    #expect(settings.idleLockMinutes == 10)
    #expect(settings.lockOnSleep)
    #expect(settings.lockOnScreenLock)
    #expect(settings.lockOnUserSwitch)
    #expect(settings.clipboardSeconds == 30)
    #expect(settings.clipboardClearAfter == .seconds(30))
    #expect(settings.recentListEnabled)
    #expect(settings.quickUnlockDays == 7)
    #expect(!settings.searchProtected)
    #expect(!settings.blockScreenCapture)
}

@MainActor
@Test func settingsPersist() {
    let defaults = freshDefaults()
    let settings = AppSettings(defaults: defaults)
    settings.idleLockMinutes = 3
    settings.blockScreenCapture = true
    let reread = AppSettings(defaults: defaults)
    #expect(reread.idleLockMinutes == 3)
    #expect(reread.blockScreenCapture)
}

@Test func inMemoryQuickUnlock() async throws {
    let store = InMemoryQuickUnlockStore()
    let id = UUID()
    await #expect(throws: PlatformError.notFound) { try await store.load(for: id, reason: "") }
    try store.store(blob: Data([1, 2, 3]), for: id)
    #expect(try await store.load(for: id, reason: "") == Data([1, 2, 3]))
    try store.remove(for: id)
    store.setAvailable(false)
    #expect(!store.isAvailable)
    #expect(throws: PlatformError.unavailable) { try store.store(blob: Data(), for: id) }
}

@MainActor
@Test func lockTriggersFire() async {
    let triggers = LockTriggers()
    triggers.fire(.quit)
    var iterator = triggers.reasons.makeAsyncIterator()
    #expect(await iterator.next() == .quit)
}

@MainActor
@Test func inMemoryClipboard() {
    let clipboard = InMemoryClipboard()
    clipboard.copy(secret: Data("sentinel".utf8), clearAfter: .seconds(5))
    #expect(clipboard.contents == "sentinel")
    clipboard.clearIfOurs()
    #expect(clipboard.contents == nil)
}
