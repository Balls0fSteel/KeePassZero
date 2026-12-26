// The KPZUI models against real fixtures through the core: unlock, cancel, library, search,
// smart lists, sort, reveal, copy, one-time codes, lock, quick unlock, tabs.

import Foundation
import KPZCore
import KPZPlatform
import Testing

@testable import KPZUI

@MainActor
private func row(_ library: LibraryModel, titled title: String) throws -> EntryRow {
    try #require(library.visibleEntries.first { $0.title == title })
}

// MARK: - Unlock

@MainActor
@Test func wrongPasswordSaysSoAndClearsThePassword() async {
    let t = TestApp()
    let session = t.app.open(url: fixtureURL(fastFixture))
    session.unlockForm.password = "not the password"
    await session.unlock()
    #expect(session.state == .locked)
    #expect(session.library == nil)
    #expect(session.unlockForm.password.isEmpty)
    #expect(session.unlockForm.failure == .wrongKey)
    let message = "Wrong password. If this database needs a key file or a hardware key, choose it below."
    #expect(session.unlockForm.errorMessage == message)
    #expect(!session.unlockForm.isBusy)
}

@MainActor
@Test func damagedAndForeignFilesSayWhatIsKnown() async {
    let t = TestApp()
    let session = t.app.open(url: fixtureURL("MANIFEST.md"))
    session.unlockForm.password = "x"
    await session.unlock()
    #expect(session.unlockForm.failure == .notKeePass)
    #expect(UnlockFailure.from(VaultError.Damaged) == .damaged)
    #expect(UnlockFailure.from(VaultError.Unsupported)?.message == "This format is not supported.")
    #expect(UnlockFailure.from(VaultError.Cancelled) == nil)
    #expect(UnlockFailure.from(PlatformError.cancelled) == nil)
}

@MainActor
@Test func cancelReturnsToTheFormWithoutError() async {
    let t = TestApp()
    t.files.setDelay(.milliseconds(300))
    let session = t.app.open(url: fixtureURL(fastFixture))
    session.unlockForm.password = fastPassword
    let running = Task { await session.unlock() }
    while session.state != .unlocking { await Task.yield() }
    #expect(session.unlockForm.isBusy)
    session.unlockForm.cancel()
    #expect(session.state == .locked)
    await running.value
    #expect(session.state == .locked)
    #expect(session.library == nil)
    #expect(session.unlockForm.errorMessage == nil)
    #expect(!session.unlockForm.isBusy)
}

@MainActor
@Test func unlockShowsTheLibrary() async throws {
    let t = TestApp()
    let session = await t.unlocked()
    #expect(session.state == .unlocked)
    let library = try #require(session.library)
    #expect(library.groups.count == 1)
    #expect(library.visibleEntries.map(\.title) == ["test entry"])
    let entry = try row(library, titled: "test entry")
    #expect(entry.userName == "jdoe")
    #expect(!entry.groupID.isEmpty)
    #expect(session.unlockForm.password.isEmpty)
}

@MainActor
@Test func keyFileUnlockAndRemember() async throws {
    let t = TestApp()
    let session = t.app.open(url: fixtureURL("k40_argon2d_aes_pw_keyfile_xmlv2.kdbx"))
    let keyFile = fixtureURL("keyfile_xmlv2_a.keyx")
    session.unlockForm.password = fastPassword
    session.unlockForm.keyFileURL = keyFile
    session.unlockForm.rememberKeyFile = true
    await session.unlock()
    #expect(session.state == .unlocked)
    #expect(session.keyFileBookmark == Data(keyFile.path.utf8))
    session.lock()
    // The remembered key file is filled in again; the password is not.
    #expect(session.unlockForm.keyFileURL == keyFile)
    #expect(session.unlockForm.password.isEmpty)
    #expect(t.app.restorableSessions.first?.keyFileBookmark == Data(keyFile.path.utf8))
}

// MARK: - Library

@MainActor
@Test func smartListsAndGroups() async throws {
    let t = TestApp()
    let session = await t.unlocked(otpFixture, password: otpPassword)
    let library = try #require(session.library)
    #expect(library.visibleEntries.count == 6)
    library.selection = .smart(.oneTimeCodes)
    #expect(library.visibleEntries.count == 5)
    #expect(library.visibleEntries.allSatisfy { $0.hasOneTimeCode })
    #expect(!library.visibleEntries.contains { $0.title == "Reference" })
    let root = try #require(library.groups.first)
    let codes = try #require(root.children?.first { $0.name == "Codes" })
    library.selection = .group(codes.id)
    #expect(library.visibleEntries.count == 5)
    library.selection = .group(root.id)
    #expect(library.visibleEntries.map(\.title) == ["Reference"])
    library.selection = .smart(.recycleBin)
    #expect(library.visibleEntries.isEmpty)
}

@MainActor
@Test func recycleBinIsItsOwnList() async throws {
    let t = TestApp()
    let session = await t.unlocked(binFixture, password: fastPassword)
    let library = try #require(session.library)
    #expect(library.visibleEntries.count == 2)
    #expect(!library.visibleEntries.contains { $0.title == "deleted entry" })
    // The recycle bin group is not in the tree.
    #expect(library.groups.first?.children == nil)
    library.selection = .smart(.recycleBin)
    #expect(library.visibleEntries.map(\.title) == ["deleted entry"])
}

@MainActor
@Test func expiringAndTagsOverRows() {
    let now = Date.now
    let library = LibraryModel(entries: [
        EntryRow(id: "a", title: "Soon", expires: now.addingTimeInterval(3 * 86_400), tags: ["work"]),
        EntryRow(id: "b", title: "Past", expires: now.addingTimeInterval(-86_400)),
        EntryRow(id: "c", title: "Later", expires: now.addingTimeInterval(90 * 86_400), tags: ["work", "home"]),
        EntryRow(id: "d", title: "Binned", tags: ["work"], inRecycleBin: true),
    ])
    #expect(library.tags == ["home", "work"])
    #expect(library.tagCounts == ["home": 1, "work": 2])
    library.selection = .smart(.expiring)
    #expect(Set(library.visibleEntries.map(\.id)) == ["a", "b"])
    library.selection = .tag("work")
    #expect(Set(library.visibleEntries.map(\.id)) == ["a", "c"])
}

@MainActor
@Test func findWalksOnlyCurrentMatchesInTableOrder() async {
    let library = LibraryModel(entries: [
        EntryRow(id: "a", title: "Match A"),
        EntryRow(id: "b", title: "Match B"),
        EntryRow(id: "c", title: "Other"),
    ])
    #expect(!library.canNavigateMatches)
    library.searchText = "Match"
    await library.refreshSearch()
    library.sortOrder = [KeyPathComparator(\EntryRow.title, order: .reverse)]
    library.navigateMatches(backwards: false)
    #expect(library.selectedEntryID == "b")
    library.navigateMatches(backwards: true)
    #expect(library.selectedEntryID == "a")
    library.navigateMatches(backwards: false)
    #expect(library.selectedEntryID == "b")
    library.selectedEntryID = nil
    library.navigateMatches(backwards: true)
    #expect(library.selectedEntryID == "a")
    library.editingEntryID = "a"
    #expect(!library.canNavigateMatches)
    library.editingEntryID = nil
    library.searchText = "absent"
    #expect(!library.canNavigateMatches)
    await library.refreshSearch()
    #expect(!library.canNavigateMatches)
    library.searchText = ""
    #expect(!library.canNavigateMatches)
}

@MainActor
@Test func searchAsYouType() async throws {
    let t = TestApp()
    let session = await t.unlocked(otpFixture, password: otpPassword)
    let library = try #require(session.library)
    library.searchText = "SHA-256"
    await library.refreshSearch()
    #expect(library.visibleEntries.map(\.title) == ["RFC 6238 SHA-256"])
    // Search covers the whole database whatever group is selected.
    library.selection = .group(try #require(library.groups.first?.id))
    #expect(library.visibleEntries.map(\.title) == ["RFC 6238 SHA-256"])
    // Protected values only when the setting says so.
    library.searchText = "sentinel-pw-7Q2x"
    await library.refreshSearch()
    #expect(library.visibleEntries.isEmpty)
    t.app.settings.searchProtected = true
    await library.refreshSearch()
    #expect(library.visibleEntries.contains { $0.title == "RFC 6238 SHA-1" })
    library.searchText = ""
    await library.refreshSearch()
    #expect(library.visibleEntries.map(\.title) == ["Reference"])
}

@MainActor
@Test func sortFollowsTheTable() async throws {
    let t = TestApp()
    let session = await t.unlocked(otpFixture, password: otpPassword)
    let library = try #require(session.library)
    let ascending = library.visibleEntries.map(\.title)
    #expect(ascending == ascending.sorted { $0.localizedStandardCompare($1) == .orderedAscending })
    library.sortOrder = [KeyPathComparator(\EntryRow.title, order: .reverse)]
    #expect(library.visibleEntries.map(\.title) == ascending.reversed())
    library.sortOrder = [KeyPathComparator(\EntryRow.userName), KeyPathComparator(\EntryRow.title)]
    #expect(library.visibleEntries.last?.userName == "alice@example.com")
}

// MARK: - Detail

@MainActor
@Test func revealIsDroppedOnSelectionChangeAndLock() async throws {
    let t = TestApp()
    let session = await t.unlocked()
    let library = try #require(session.library)
    library.selectedEntryID = try row(library, titled: "test entry").id
    let detail = try #require(library.detail)
    #expect(detail.title == "test entry")
    let password = try #require(detail.fields.first { $0.id == "Password" })
    #expect(password.isConcealed)
    #expect(password.value == nil)
    #expect(detail.fields.first { $0.id == "UserName" }?.value == "jdoe")

    detail.reveal("Password")
    #expect(detail.fields.first { $0.id == "Password" }?.value == "hunter2")
    detail.reveal("Password")
    #expect(detail.fields.first { $0.id == "Password" }?.value == nil)

    detail.reveal("Password")
    library.selectedEntryID = nil
    #expect(library.detail == nil)
    #expect(detail.revealed.isEmpty)
    #expect(detail.fields.first { $0.id == "Password" }?.value == nil)

    library.selectedEntryID = try row(library, titled: "test entry").id
    let again = try #require(library.detail)
    again.reveal("Password")
    session.lock()
    #expect(again.revealed.isEmpty)
    #expect(again.fields.allSatisfy { !$0.isConcealed || $0.value == nil })
}

@MainActor
@Test func copyUsesTheClipboardRules() async throws {
    let t = TestApp()
    t.app.settings.clipboardSeconds = 12
    let session = await t.unlocked()
    let library = try #require(session.library)
    library.selectedEntryID = try row(library, titled: "test entry").id
    let detail = try #require(library.detail)
    detail.copyPassword()
    #expect(t.clipboard.contents == "hunter2")
    #expect(t.clipboard.lastClearAfter == .seconds(12))
    #expect(detail.lastCopy?.label == "Password")
    #expect(detail.lastCopy?.clearsAt == t.clock.now.addingTimeInterval(12))
    detail.copyUserName()
    #expect(t.clipboard.contents == "jdoe")
    t.app.settings.clipboardSeconds = 0
    detail.copyPassword()
    #expect(t.clipboard.lastClearAfter == nil)
    #expect(detail.lastCopy?.clearsAt == nil)
    // Locking clears our copy and the notice.
    session.lock()
    #expect(t.clipboard.contents == nil)
    #expect(detail.lastCopy == nil)
}

@MainActor
@Test func oneTimeCodeAtAFixedClock() async throws {
    let t = TestApp(now: Date(unixSeconds: 59))
    let session = await t.unlocked(otpFixture, password: otpPassword)
    let library = try #require(session.library)
    library.selectedEntryID = try row(library, titled: "RFC 6238 SHA-1").id
    let detail = try #require(library.detail)
    #expect(detail.hasOneTimeCode)
    #expect(detail.oneTimeCode == "94287082")
    #expect(detail.secondsLeft == 1)
    #expect(detail.oneTimeCodePeriod == 30)
    // The seed is not a row; the code stands for it.
    #expect(!detail.fields.contains { $0.id == "otp" })
    detail.copyOneTimeCode()
    #expect(t.clipboard.contents == "94287082")
    t.clock.set(Date(unixSeconds: 60))
    detail.refreshOneTimeCode()
    #expect(detail.secondsLeft == 30)
    #expect(detail.oneTimeCode != "94287082")
    detail.startOneTimeCodeUpdates()
    session.lock()
    #expect(detail.oneTimeCode == nil)
    #expect(detail.secondsLeft == nil)
}

@MainActor
@Test func referencesResolveOnCopy() async throws {
    let t = TestApp()
    let session = await t.unlocked(otpFixture, password: otpPassword)
    let library = try #require(session.library)
    library.selectedEntryID = try row(library, titled: "Reference").id
    try #require(library.detail).copyPassword()
    #expect(t.clipboard.contents == "sentinel-pw-7Q2x")
}

/// Show gives what Copy gives; the edit form and the history keep what is stored.
@MainActor
@Test func referencesResolveWhenShownAndSurviveAnEdit() async throws {
    let t = TestApp()
    let session = await t.unlocked(otpFixture, password: otpPassword)
    defer { session.lock() }
    t.app.settings.autoSave = false
    let library = try #require(session.library)
    let editor = try #require(session.editor)
    let id = try row(library, titled: "Reference").id
    let stored = try editor.vault.revealString(id: id, field: "Password")
    #expect(stored.hasPrefix("{REF:"))
    try editor.apply(.editEntry(entryId: id, changes: [
        .setField(name: "Extra", value: stored, protect: true),
    ]))
    library.selectedEntryID = nil
    library.selectedEntryID = id
    let detail = try #require(library.detail)
    for field in ["Password", "Extra"] {
        detail.reveal(field)
        #expect(detail.fields.first { $0.id == field }?.value == "sentinel-pw-7Q2x")
        detail.reveal(field)
        #expect(detail.fields.first { $0.id == field }?.value == nil)
    }

    t.clock.advance(days: 1)
    let form = try #require(EntryEditorModel(editor: editor, entryID: id))
    #expect(form.draft.password == stored)
    form.draft.title = "Reference renamed"
    #expect(form.save())
    #expect(try editor.vault.revealString(id: id, field: "Password") == stored)
    #expect(try editor.vault.revealString(id: id, field: "Extra") == stored)

    let history = try #require(EntryHistoryModel(editor: editor, entryID: id))
    history.reveal("Password")
    #expect(history.fields.first { $0.id == "Password" }?.value == stored)
    history.discard()
}

// MARK: - Lock

@MainActor
@Test func lockDropsEverything() async throws {
    let t = TestApp()
    let session = await t.unlocked()
    let library = try #require(session.library)
    library.selectedEntryID = try row(library, titled: "test entry").id
    session.lock()
    #expect(session.state == .locked)
    #expect(session.library == nil)
    #expect(library.visibleEntries.isEmpty)
    #expect(library.groups.isEmpty)
    #expect(library.detail == nil)
    #expect(t.app.sessions.count == 1)  // the tab stays
    // And it unlocks again.
    session.unlockForm.password = fastPassword
    await session.unlock()
    #expect(session.state == .unlocked)
}

@MainActor
@Test func lockResumesGroupWithoutPersistingWhenRecentsAreOff() async throws {
    let t = TestApp()
    t.app.settings.recentListEnabled = false
    let session = await t.unlocked()
    let library = try #require(session.library)
    let entry = try #require(library.visibleEntries.first)
    library.selection = .group(entry.groupID)
    library.selectedEntryID = entry.id
    session.lock()
    #expect(t.defaults.object(forKey: AppModel.positionsKey) == nil)
    session.unlockForm.password = fastPassword
    await session.unlock()
    #expect(session.library?.selection == .group(entry.groupID))
    #expect(session.library?.selectedEntryID == entry.id)
    t.app.close(session)
    let fresh = await t.unlocked()
    #expect(fresh.library?.selection == .smart(.allEntries))
    #expect(fresh.library?.selectedEntryID == nil)
}

@MainActor
@Test func staleGroupCannotSelectAnotherAccountAfterUnlock() async throws {
    let t = TestApp()
    let session = await t.unlocked()
    let entry = try #require(session.library?.visibleEntries.first)
    session.lock()
    session.position = .init(group: "removed", entry: entry.id, expanded: ["removed"])
    session.unlockForm.password = fastPassword
    await session.unlock()
    let library = try #require(session.library)
    #expect(library.selection == .smart(.allEntries))
    #expect(library.expandedGroups.isEmpty)
    #expect(library.selectedEntryID == nil)
}

@MainActor
@Test func lockTriggersFollowTheSettings() async {
    let t = TestApp()
    let session = await t.unlocked()
    t.app.settings.lockOnSleep = false
    t.app.handle(.sleep)
    #expect(session.state == .unlocked)
    t.app.settings.lockOnSleep = true
    let triggers = LockTriggers()
    t.app.observe(triggers)
    triggers.fire(.sleep)
    while session.state != .locked { await Task.yield() }
    #expect(session.library == nil)
    t.app.stopObserving()
}

// MARK: - Quick unlock

@MainActor
@Test func quickUnlockFlow() async throws {
    let t = TestApp()
    let session = await t.unlocked()
    #expect(!session.unlockForm.canQuickUnlock)
    #expect(session.setQuickUnlockEnabled(true))
    session.lock()
    #expect(session.unlockForm.canQuickUnlock)

    await session.quickUnlock()
    #expect(session.state == .unlocked)
    #expect(session.library?.visibleEntries.count == 1)

    // Expired: back to the form with a message; the material is gone.
    session.lock()
    t.clock.advance(days: 8)
    #expect(session.unlockForm.canQuickUnlock)
    session.refreshQuickUnlockButton()
    #expect(!session.unlockForm.canQuickUnlock)
    session.unlockForm.canQuickUnlock = true  // the button was still showing
    await session.quickUnlock()
    #expect(session.state == .locked)
    #expect(session.unlockForm.failure == .quickUnlockExpired)
    await #expect(throws: PlatformError.notFound) {
        try await t.store.load(for: session.id, reason: "test")
    }

    // A full unlock stores it again (still turned on).
    session.unlockForm.password = fastPassword
    await session.unlock()
    session.lock()
    #expect(session.unlockForm.canQuickUnlock)

    // Turned off: removed.
    session.setQuickUnlockEnabled(false)
    #expect(!session.unlockForm.canQuickUnlock)
    #expect(!session.isQuickUnlockEnabled)
}

/// The real core client (D20): the fast path on the same file; after another app saves with
/// a renewed KDF seed, the composite key still opens it and the material is refreshed
/// without moving the date of the last full unlock.
@MainActor
@Test func quickUnlockThroughTheCore() async throws {
    let dir = FileManager.default.temporaryDirectory
        .appending(path: "KPZUITests-\(UUID().uuidString)")
    try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
    defer { try? FileManager.default.removeItem(at: dir) }
    let url = dir.appending(path: "copy.kdbx")
    try FileManager.default.copyItem(at: fixtureURL(fastFixture), to: url)

    let t = TestApp(quickUnlockClient: CoreQuickUnlockClient())
    let session = t.app.open(url: url)
    session.unlockForm.password = fastPassword
    await session.unlock()
    #expect(session.setQuickUnlockEnabled(true))
    let first = try await t.store.load(for: session.id, reason: "test")
    session.lock()

    await session.quickUnlock()
    #expect(session.state == .unlocked)
    #expect(try await t.store.load(for: session.id, reason: "test") == first)

    let other = try Vault.open(
        bytes: Data(contentsOf: url), credentials: .password(fastPassword), cancel: nil)
    try other.save(options: SaveOptions(allowUpgrade: true, renewKdfSeed: true), cancel: nil)
        .write(to: url)
    other.lock()
    session.lock()
    t.clock.advance(days: 1)
    await session.quickUnlock()
    #expect(session.state == .unlocked)
    let second = try await t.store.load(for: session.id, reason: "test")
    #expect(second != first)
    #expect(second.prefix(9) == first.prefix(9))  // envelope version and full-unlock date
}

@MainActor
@Test func quickUnlockWithStaleMaterialFallsBack() async throws {
    let t = TestApp(quickUnlockPassword: "changed elsewhere")
    let session = await t.unlocked()
    session.setQuickUnlockEnabled(true)
    session.lock()
    await session.quickUnlock()
    #expect(session.state == .locked)
    #expect(session.unlockForm.failure == .quickUnlockFailed)
    #expect(!session.unlockForm.canQuickUnlock)
    #expect(session.isQuickUnlockEnabled)
}

@MainActor
@Test func quickUnlockUnavailableStaysOff() async {
    let t = TestApp(quickUnlockAvailable: false)
    let session = await t.unlocked()
    #expect(!session.quickUnlockPossible)
    #expect(!session.setQuickUnlockEnabled(true))
    session.lock()
    #expect(!session.unlockForm.canQuickUnlock)
}

@Test func quickUnlockEnvelopeRoundTrip() throws {
    let stamp = Date(unixSeconds: 1_700_000_000)
    let envelope = QuickUnlockEnvelope(storedAt: stamp, material: Data([1, 2, 3]))
    let back = try #require(QuickUnlockEnvelope(envelope.blob))
    #expect(back == envelope)
    #expect(!back.isExpired(at: stamp.addingTimeInterval(6 * 86_400), days: 7))
    #expect(back.isExpired(at: stamp.addingTimeInterval(7 * 86_400), days: 7))
    #expect(back.isExpired(at: stamp, days: 0))
    #expect(QuickUnlockEnvelope(Data([9, 0])) == nil)
}

// MARK: - Tabs

@MainActor
@Test func openingTheSameFileTwiceSelectsItsTab() async {
    let t = TestApp()
    let first = t.app.open(url: fixtureURL(fastFixture))
    let viaOtherPath = fixtureURL(fastFixture).deletingLastPathComponent()
        .appending(path: "../fixtures/\(fastFixture)")
    let second = t.app.open(url: viaOtherPath)
    #expect(first === second)
    #expect(t.app.sessions.count == 1)
    t.app.open(url: fixtureURL(otpFixture))
    #expect(t.app.sessions.count == 2)
}

@MainActor
@Test func restoreCreatesLockedSessions() async {
    let t = TestApp()
    let session = await t.unlocked()
    let saved = t.app.restorableSessions
    #expect(saved.map(\.id) == [session.id])
    #expect(saved.first?.bookmark == Data(fixtureURL(fastFixture).path.utf8))

    let other = TestApp()
    other.app.restore(saved)
    other.app.restore(saved)  // twice: no duplicate
    #expect(other.app.sessions.count == 1)
    let restored = other.app.sessions[0]
    #expect(restored.state == .locked)
    #expect(restored.id == session.id)
    restored.unlockForm.password = fastPassword
    await restored.unlock()
    #expect(restored.state == .unlocked)
}
