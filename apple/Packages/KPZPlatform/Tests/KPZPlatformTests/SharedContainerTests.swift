// The app-group container (M6): migration of the older settings, the bookmark owner file,
// bookmarks another process can resolve, the recent list's shared fields, memory figures.

import Foundation
import Testing

@testable import KPZPlatform

@Test func sharedKeysCoverSettingsAndRecentList() {
    let keys = Set(SharedContainer.sharedKeys)
    for key in AppSettings.Key.allCases { #expect(keys.contains(key.rawValue)) }
    #expect(keys.contains("recentDatabases"))
    #expect(keys.contains("recentDatabases.enabled"))
}

@Test func migrationCopiesOnceAndKeepsWhatIsThere() {
    let old = freshDefaults()
    let shared = freshDefaults()
    old.set(3, forKey: "idleLockMinutes")
    old.set(Data([1, 2, 3]), forKey: "recentDatabases")
    old.set(false, forKey: "lockOnSleep")
    old.set("app only", forKey: "openTabs")
    shared.set(true, forKey: "lockOnSleep")  // already set here: kept

    let container = SharedContainer(groupIdentifier: "group.test", defaults: shared)
    #expect(container.migrate(from: old) == 2)
    #expect(shared.integer(forKey: "idleLockMinutes") == 3)
    #expect(shared.data(forKey: "recentDatabases") == Data([1, 2, 3]))
    #expect(shared.bool(forKey: "lockOnSleep"))
    #expect(shared.object(forKey: "openTabs") == nil)
    // The old values stay for an ad-hoc build.
    #expect(old.integer(forKey: "idleLockMinutes") == 3)

    // Once only: a later change in the old store is not copied again.
    old.set(9, forKey: "clipboardSeconds")
    #expect(container.migrate(from: old) == 0)
    #expect(shared.object(forKey: "clipboardSeconds") == nil)
}

@Test func noMigrationWithoutAGroup() {
    let old = freshDefaults()
    old.set(3, forKey: "idleLockMinutes")
    let other = freshDefaults()
    #expect(SharedContainer(groupIdentifier: nil, defaults: other).migrate(from: old) == 0)
    #expect(other.object(forKey: "idleLockMinutes") == nil)
}

/// The test process has no app-group entitlement: `current()` falls back to the standard
/// defaults and never touches a group container.
@Test func currentWithoutEntitlementIsNotShared() {
    #expect(SharedContainer.entitledAppGroup() == nil)
    let container = SharedContainer.current()
    #expect(!container.isShared)
    #expect(container.directory == nil)
    #expect(container.bookmarkOwnerFile() == nil)
}

@Test func bookmarkOwnerFileIsMadeOnce() throws {
    let dir = try makeTemporaryDirectory()
    defer { try? FileManager.default.removeItem(at: dir) }
    let container = SharedContainer(groupIdentifier: "group.test", defaults: freshDefaults(), directory: dir)
    let owner = try #require(container.bookmarkOwnerFile())
    #expect(FileManager.default.fileExists(atPath: owner.path))
    let contents = try Data(contentsOf: owner)
    #expect(container.bookmarkOwnerFile() == owner)
    #expect(try Data(contentsOf: owner) == contents)
}

@Test func sharedReferenceResolvesAndFallsBack() async throws {
    let dir = try makeTemporaryDirectory()
    defer { try? FileManager.default.removeItem(at: dir) }
    let file = dir.appending(path: "db.bin")
    try Data("hello".utf8).write(to: file)
    let owner = dir.appending(path: "owner.kpzanchor")
    try Data("x".utf8).write(to: owner)

    let store = BookmarkStore()
    let reference = try #require(store.makeSharedReference(for: file, readWrite: true, owner: owner))
    #expect(reference.plain != nil)
    let read = try await store.withSharedAccess(to: reference, owner: owner) { url in
        try Data(contentsOf: url)
    }
    #expect(read == Data("hello".utf8))

    // A document-scoped bookmark that does not resolve falls back to the plain one.
    let damaged = SharedFileReference(documentScoped: Data([0, 1, 2]), plain: reference.plain)
    let again = try await store.withSharedAccess(to: damaged, owner: owner) { url in
        try Data(contentsOf: url)
    }
    #expect(again == Data("hello".utf8))

    // Nothing that resolves: access denied, no path in the error.
    await #expect(throws: PlatformError.accessDenied) {
        try await store.withSharedAccess(to: SharedFileReference(plain: Data([9])), owner: owner) {
            _ in 0
        }
    }
}

@MainActor
@Test func recentListKeepsSharedBookmarksAndReadsOlderData() throws {
    let defaults = freshDefaults()
    // An entry as written before M6, without the shared fields.
    let old = #"[{"id":"7D3F0B4C-56A1-4E0B-9C7A-2D1F35A0B111","displayName":"Old","bookmark":"AQI=","lastOpened":0}]"#
    defaults.set(Data(old.utf8), forKey: "recentDatabases")
    let recents = RecentDatabases(defaults: defaults)
    let item = try #require(recents.items.first)
    #expect(item.displayName == "Old")
    #expect(item.shared == nil)

    let shared = SharedFileReference(documentScoped: Data([1]), plain: Data([2]))
    recents.updateShared(id: item.id, database: shared, keyFile: nil)
    let reread = RecentDatabases(defaults: defaults)
    #expect(reread.items.first?.shared == shared)
    #expect(reread.items.first?.sharedKeyFile == nil)
}

@Test func processMemoryIsReported() {
    let footprint = ProcessMemory.footprint()
    #expect((footprint ?? 0) > 0)
}
