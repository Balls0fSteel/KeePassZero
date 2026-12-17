// Unlock attempts and what may outlive them: every attempt (password or Touch ID) has a
// generation; lock, cancel, turning quick unlock off and a newer attempt end it, and a
// result of an ended attempt is locked and dropped. Also the quick-unlock expiry (D20), the
// one quick-unlock registry, and what a deselected entry or a locked library still holds.

import Foundation
import KPZCore
import KPZPlatform
import Testing

@testable import KPZUI

@MainActor
private func select(_ title: String, in library: LibraryModel) throws -> EntryDetailModel {
    library.selectedEntryID = try #require(library.visibleEntries.first { $0.title == title }).id
    return try #require(library.detail)
}

// MARK: - Attempts

/// A lock while the library is being built locks the opened vault at once, not when the
/// build ends.
@MainActor
@Test func lockWhileTheLibraryLoadsLocksTheVaultAtOnce() async throws {
    let t = TestApp()
    let gate = SnapshotGate()
    t.app.services.loadSnapshot = gate.loader
    let session = t.app.open(url: fixtureURL(fastFixture))
    session.unlockForm.password = fastPassword
    let running = Task { await session.unlock() }
    let vault = try #require(await waitFor { gate.started })
    session.lock()
    #expect(vault.isLocked())
    gate.open()
    await running.value
    #expect(session.state == .locked)
    #expect(session.library == nil)
}

/// Building the library stops once its token is cancelled.
@Test func snapshotLoadingStopsWhenCancelled() throws {
    let vault = try Vault.open(
        bytes: Data(contentsOf: fixtureURL(fastFixture)),
        credentials: .password(fastPassword), cancel: nil)
    defer { vault.lock() }
    let token = CancelToken()
    token.cancel()
    #expect(throws: VaultError.self) { try LibrarySnapshot.load(from: vault, cancel: token) }
    #expect(try LibrarySnapshot.load(from: vault, cancel: CancelToken()).rows.count == 1)
}

/// Cancelling the task that called `unlock()` ends the attempt: the vault is locked and
/// never shown.
@MainActor
@Test func cancellingTheCallingTaskCancelsTheUnlock() async throws {
    let t = TestApp()
    let gate = SnapshotGate()
    t.app.services.loadSnapshot = gate.loader
    let session = t.app.open(url: fixtureURL(fastFixture))
    session.unlockForm.password = fastPassword
    let running = Task { await session.unlock() }
    let vault = try #require(await waitFor { gate.started })
    running.cancel()
    gate.open()
    await running.value
    #expect(session.state == .locked)
    #expect(session.library == nil)
    #expect(vault.isLocked())
    #expect(session.unlockForm.errorMessage == nil)
    // The next attempt works.
    t.app.services.loadSnapshot = { try LibrarySnapshot.load(from: $0, cancel: $1) }
    session.unlockForm.password = fastPassword
    await session.unlock()
    #expect(session.state == .unlocked)
}

/// Turning quick unlock off while a Touch ID attempt is opening the database ends it.
@MainActor
@Test func turningQuickUnlockOffStopsATouchIDAttempt() async throws {
    let t = TestApp()
    let session = await t.unlocked()
    #expect(session.setQuickUnlockEnabled(true))
    session.lock()
    let gate = SnapshotGate()
    t.app.services.loadSnapshot = gate.loader
    let running = Task { await session.quickUnlock() }
    let vault = try #require(await waitFor { gate.started })
    session.setQuickUnlockEnabled(false)
    gate.open()
    await running.value
    #expect(session.state == .locked)
    #expect(session.library == nil)
    #expect(vault.isLocked())
}

/// A Touch ID attempt that was cancelled and fails late does not delete the material a
/// newer password unlock stored.
@MainActor
@Test func aSupersededTouchIDAttemptLeavesNewMaterialAlone() async throws {
    let t = TestApp()
    let session = await t.unlocked()
    #expect(session.setQuickUnlockEnabled(true))
    session.lock()
    t.quickUnlockGate.close()
    let stale = Task { await session.quickUnlock() }
    #expect(await waitFor { t.quickUnlockGate.waiting > 0 ? true : nil } == true)
    session.cancelUnlock()
    session.unlockForm.password = fastPassword
    await session.unlock()
    #expect(session.state == .unlocked)
    let fresh = try await t.store.load(for: session.id, reason: "test")

    t.quickUnlockGate.open(failing: .notFound)
    await stale.value
    #expect(session.state == .unlocked)
    #expect(try await t.store.load(for: session.id, reason: "test") == fresh)
    #expect(t.app.settings.quickUnlockFullUnlockDate(for: session.id) != nil)
}

// MARK: - Quick-unlock expiry and registry

/// The expiry counts from the last full unlock: neither a quick unlock nor turning the
/// feature off and on again renews it (D20).
@MainActor
@Test func quickUnlockNeverRenewsTheFullUnlockDate() async throws {
    let t = TestApp()
    let fullUnlock = t.clock.now
    let session = await t.unlocked()
    t.clock.advance(days: 1)
    #expect(session.setQuickUnlockEnabled(true))
    #expect(t.app.settings.quickUnlockFullUnlockDate(for: session.id) == fullUnlock)
    session.lock()

    t.clock.advance(days: 3)
    await session.quickUnlock()
    #expect(session.state == .unlocked)
    session.setQuickUnlockEnabled(false)
    #expect(session.setQuickUnlockEnabled(true))
    let blob = try await t.store.load(for: session.id, reason: "test")
    #expect(QuickUnlockEnvelope(blob)?.storedAt == fullUnlock)
    #expect(t.app.settings.quickUnlockFullUnlockDate(for: session.id) == fullUnlock)

    // Seven days after the full unlock, Touch ID is gone.
    session.lock()
    t.clock.advance(days: 3.5)
    session.refreshQuickUnlockButton()
    #expect(!session.unlockForm.canQuickUnlock)
}

/// The settings API and the sessions read and write one registry.
@MainActor
@Test func settingsAndSessionsShareOneQuickUnlockRegistry() async throws {
    let t = TestApp()
    let session = await t.unlocked()
    #expect(session.setQuickUnlockEnabled(true))
    #expect(t.app.settings.quickUnlockEnabled(for: session.id))
    #expect(t.app.settings.quickUnlockDatabases == [session.id])

    // Writing another database through the settings keeps this one's record.
    t.app.settings.setQuickUnlockEnabled(true, for: UUID())
    session.lock()
    #expect(session.unlockForm.canQuickUnlock)
    let reread = AppSettings(defaults: t.defaults)
    #expect(reread.quickUnlockEnabled(for: session.id))
    #expect(reread.quickUnlockFullUnlockDate(for: session.id) == t.clock.now)

    // Turned off through the settings: the session sees it.
    t.app.settings.setQuickUnlockEnabled(false, for: session.id)
    #expect(!session.isQuickUnlockEnabled)
    session.refreshQuickUnlockButton()
    #expect(!session.unlockForm.canQuickUnlock)
}

// MARK: - The unlock form

/// A key file the user chose not to remember is not filled in again after a lock.
@MainActor
@Test func anUnrememberedKeyFileIsForgottenOnLock() async throws {
    let t = TestApp()
    let session = t.app.open(url: fixtureURL("k40_argon2d_aes_pw_keyfile_xmlv2.kdbx"))
    session.unlockForm.password = fastPassword
    session.unlockForm.keyFileURL = fixtureURL("keyfile_xmlv2_a.keyx")
    session.unlockForm.rememberKeyFile = false
    await session.unlock()
    #expect(session.state == .unlocked)
    session.lock()
    #expect(session.unlockForm.keyFileURL == nil)
    #expect(!session.unlockForm.rememberKeyFile)
    #expect(session.keyFileBookmark == nil)
}

// MARK: - What the library and a detail still hold

/// An entry that leaves the visible rows (search, sidebar) is deselected: no detail, no
/// revealed value, no copy.
@MainActor
@Test func aHiddenEntryLosesItsDetail() async throws {
    let t = TestApp()
    let session = await t.unlocked()
    let library = try #require(session.library)
    let detail = try select("test entry", in: library)
    detail.reveal("Password")
    library.searchText = "no such entry anywhere"
    await library.refreshSearch()
    #expect(library.selectedEntryID == nil)
    #expect(library.detail == nil)
    #expect(detail.revealed.isEmpty)

    library.searchText = ""
    await library.refreshSearch()
    _ = try select("test entry", in: library)
    library.selection = .smart(.recycleBin)
    #expect(library.selectedEntryID == nil)
    #expect(library.detail == nil)
}

/// A detail kept after its entry was deselected, or a library kept after a lock, reads and
/// copies nothing.
@MainActor
@Test func discardedModelsHoldNothing() async throws {
    let t = TestApp()
    let session = await t.unlocked()
    let library = try #require(session.library)
    let detail = try select("test entry", in: library)
    library.selectedEntryID = nil
    detail.copyPassword()
    detail.copyUserName()
    detail.reveal("Password")
    #expect(t.clipboard.contents == nil)
    #expect(detail.title.isEmpty)
    #expect(detail.fields.isEmpty)
    #expect(detail.tags.isEmpty)
    #expect(detail.attachments.isEmpty)
    #expect(detail.groupPath.isEmpty)

    let id = try #require(library.visibleEntries.first).id
    session.lock()
    library.select(entry: id)
    #expect(library.detail == nil)
}

/// Concealed values are never selectable as text, revealed or not; plain ones are.
@MainActor
@Test func concealedValuesAreNotSelectable() async throws {
    let t = TestApp()
    let session = await t.unlocked()
    let detail = try select("test entry", in: try #require(session.library))
    detail.reveal("Password")
    let password = try #require(detail.fields.first { $0.id == "Password" })
    #expect(password.value == "hunter2")
    #expect(!password.isSelectable)
    #expect(try #require(detail.fields.first { $0.id == "UserName" }).isSelectable)
    #expect(FieldRow(id: "Notes", label: "Notes", value: "n", isConcealed: false).isSelectable)
}
