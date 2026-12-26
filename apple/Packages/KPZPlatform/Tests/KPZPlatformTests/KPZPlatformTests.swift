// Settings, recent list, in-memory fakes and screen capture.

import Foundation
import Testing

@testable import KPZPlatform

#if os(macOS)
    import AppKit
#endif

// MARK: - Settings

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
    #expect(settings.quickUnlockMaxAge == 7 * 24 * 3600)
    #expect(!settings.searchProtected)
    #expect(!settings.blockScreenCapture)
    #expect(settings.quickUnlockDatabases.isEmpty)
    #expect(!settings.identityStoreEnabled)
    #expect(settings.detailPosition == .right)
}

@MainActor
@Test func settingsPersist() {
    let defaults = freshDefaults()
    let settings = AppSettings(defaults: defaults)
    settings.idleLockMinutes = 3
    settings.blockScreenCapture = true
    settings.clipboardSeconds = 0
    settings.detailPosition = .table
    let reread = AppSettings(defaults: defaults)
    #expect(reread.detailPosition == .table)
    #expect(reread.idleLockMinutes == 3)
    #expect(reread.blockScreenCapture)
    #expect(reread.clipboardClearAfter == nil)
}

@MainActor
@Test func anUnknownDetailPositionFallsBackToTheDefault() {
    let defaults = freshDefaults()
    defaults.set("elsewhere", forKey: AppSettings.Key.detailPosition.rawValue)
    #expect(AppSettings(defaults: defaults).detailPosition == .right)
}

@MainActor
@Test func identityStoreSettingPersistsUnderItsKeyAndReportsChanges() {
    let defaults = freshDefaults()
    let settings = AppSettings(defaults: defaults)
    var changed: [AppSettings.Key] = []
    settings.onChange = { changed.append($0) }
    settings.identityStoreEnabled = true
    #expect(changed == [.identityStoreEnabled])
    // The AutoFill extension reads this exact key.
    #expect(defaults.object(forKey: "identityStoreEnabled") as? Bool == true)
    #expect(AppSettings(defaults: defaults).identityStoreEnabled)
    settings.identityStoreEnabled = false
    #expect(!AppSettings(defaults: defaults).identityStoreEnabled)
    #expect(settings.storage === defaults)
}

@MainActor
@Test func settingsQuickUnlockPerDatabase() {
    let defaults = freshDefaults()
    let settings = AppSettings(defaults: defaults)
    let one = UUID()
    let two = UUID()
    #expect(!settings.quickUnlockEnabled(for: one))
    settings.setQuickUnlockEnabled(true, for: one)
    settings.setQuickUnlockEnabled(true, for: two)
    settings.setQuickUnlockEnabled(false, for: two)
    #expect(settings.quickUnlockEnabled(for: one))
    #expect(!settings.quickUnlockEnabled(for: two))
    let reread = AppSettings(defaults: defaults)
    #expect(reread.quickUnlockEnabled(for: one))
    #expect(!reread.quickUnlockEnabled(for: two))
}

/// One registry: the full-unlock dates and the on/off list share a key and agree, and
/// turning the feature off and on again does not renew the date (D20).
@MainActor
@Test func settingsQuickUnlockRegistryKeepsTheFullUnlockDate() {
    let defaults = freshDefaults()
    let settings = AppSettings(defaults: defaults)
    let id = UUID()
    let fullUnlock = Date(timeIntervalSince1970: 1_700_000_000)
    settings.setQuickUnlockEnabled(true, for: id)
    #expect(settings.quickUnlockFullUnlockDate(for: id) == nil)
    settings.markQuickUnlockStored(for: id, fullUnlock: fullUnlock)
    settings.setQuickUnlockEnabled(true, for: id)  // again: the date stays
    #expect(settings.quickUnlockFullUnlockDate(for: id) == fullUnlock)
    let reread = AppSettings(defaults: defaults)
    #expect(reread.quickUnlockEnabled(for: id))
    #expect(reread.quickUnlockFullUnlockDate(for: id) == fullUnlock)
    #expect(reread.quickUnlockDatabases == [id])
    reread.markQuickUnlockRemoved(for: id)
    #expect(reread.quickUnlockEnabled(for: id))
    #expect(reread.quickUnlockFullUnlockDate(for: id) == nil)
    reread.setQuickUnlockEnabled(false, for: id)
    #expect(!AppSettings(defaults: defaults).quickUnlockEnabled(for: id))
}

// MARK: - Recent list

@MainActor
private func recent(_ name: String, at seconds: TimeInterval) -> RecentDatabase {
    RecentDatabase(
        displayName: name, bookmark: Data(name.utf8),
        lastOpened: Date(timeIntervalSince1970: seconds))
}

@MainActor
@Test func recentRecordMovesToTopTrimsAndPersists() {
    let defaults = freshDefaults()
    let list = RecentDatabases(defaults: defaults, limit: 3)
    let a = recent("a", at: 1)
    let b = recent("b", at: 2)
    let c = recent("c", at: 3)
    let d = recent("d", at: 4)
    list.record(a)
    list.record(b)
    list.record(c)
    var again = a
    again.lastOpened = Date(timeIntervalSince1970: 5)
    #expect(list.record(again).isEmpty)
    #expect(list.items.map(\.displayName) == ["a", "c", "b"])
    // The one trimmed off the end is reported, for the caller to forget.
    #expect(list.record(d) == [b.id])
    #expect(list.items.map(\.displayName) == ["d", "a", "c"])
    #expect(list.contains(id: d.id) && !list.contains(id: b.id))

    let reread = RecentDatabases(defaults: defaults, limit: 3)
    #expect(reread.items == list.items)
    #expect(reread.item(id: a.id)?.lastOpened == Date(timeIntervalSince1970: 5))
}

@MainActor
@Test func recentRemoveClearAndUpdateBookmark() {
    let defaults = freshDefaults()
    let list = RecentDatabases(defaults: defaults)
    let a = recent("a", at: 1)
    let b = recent("b", at: 2)
    list.record(a)
    list.record(b)
    list.updateBookmark(id: a.id, bookmark: Data([9]))
    #expect(list.items.map(\.displayName) == ["b", "a"])
    #expect(RecentDatabases(defaults: defaults).item(id: a.id)?.bookmark == Data([9]))
    list.remove(id: b.id)
    #expect(RecentDatabases(defaults: defaults).items.map(\.id) == [a.id])
    list.clear()
    #expect(list.items.isEmpty)
    #expect(RecentDatabases(defaults: defaults).items.isEmpty)
}

@MainActor
@Test func recentDisablingClearsAndStopsRecording() {
    let defaults = freshDefaults()
    let list = RecentDatabases(defaults: defaults)
    list.record(recent("a", at: 1))
    list.isEnabled = false
    #expect(list.items.isEmpty)
    #expect(defaults.data(forKey: "recentDatabases") == nil)
    list.record(recent("b", at: 2))
    #expect(list.items.isEmpty)
    #expect(defaults.data(forKey: "recentDatabases") == nil)
    // The choice is stored and wins over the initialiser's default.
    let reread = RecentDatabases(defaults: defaults, isEnabled: true)
    #expect(!reread.isEnabled)
    reread.isEnabled = true
    reread.record(recent("c", at: 3))
    #expect(RecentDatabases(defaults: defaults).items.map(\.displayName) == ["c"])
}

@MainActor
@Test func recentDropsUndecodableData() {
    let defaults = freshDefaults()
    defaults.set(Data("not json".utf8), forKey: "recentDatabases")
    let list = RecentDatabases(defaults: defaults)
    #expect(list.items.isEmpty)
    list.record(recent("a", at: 1))
    #expect(RecentDatabases(defaults: defaults).items.count == 1)
}

// MARK: - Quick unlock (in memory)

@Test func inMemoryQuickUnlock() async throws {
    let store = InMemoryQuickUnlockStore()
    let id = UUID()
    await #expect(throws: PlatformError.notFound) { try await store.load(for: id, reason: "") }
    try store.store(blob: Data([1, 2, 3]), for: id)
    #expect(try await store.load(for: id, reason: "") == Data([1, 2, 3]))
    try store.remove(for: id)
    #expect(try store.storedDate(for: id) == nil)
    store.setAvailable(false)
    #expect(!store.isAvailable)
    #expect(throws: PlatformError.unavailable) { try store.store(blob: Data(), for: id) }
}

@Test func quickUnlockExpiry() throws {
    let stored = Date(timeIntervalSince1970: 1_000_000)
    let store = InMemoryQuickUnlockStore(now: { stored })
    let id = UUID()
    let week: TimeInterval = 7 * 24 * 3600
    #expect(!store.isExpired(for: id, maxAge: week, now: stored))
    try store.store(blob: Data([1]), for: id)
    #expect(try store.storedDate(for: id) == stored)
    #expect(!store.isExpired(for: id, maxAge: week, now: stored.addingTimeInterval(week - 1)))
    #expect(store.isExpired(for: id, maxAge: week, now: stored.addingTimeInterval(week + 1)))
    // A stored date well in the future (clock set back) counts as expired.
    #expect(store.isExpired(for: id, maxAge: week, now: stored.addingTimeInterval(-3600)))
}

// MARK: - Screen capture

#if os(macOS)
    @MainActor
    @Test func screenCaptureBlockSetsSharingType() {
        let window = NSWindow(
            contentRect: NSRect(x: 0, y: 0, width: 10, height: 10), styleMask: [.titled],
            backing: .buffered, defer: true)
        window.isReleasedWhenClosed = false
        ScreenCapture.setBlocked(true, for: window)
        #expect(window.sharingType == .none)
        ScreenCapture.setBlocked(false, for: window)
        #expect(window.sharingType == .readOnly)
    }
#endif
