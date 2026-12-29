// Editing and saving through the session (M5, D11): an edit reaches the file, a file
// changed elsewhere is merged before writing, and a lock never drops an edit.

import Foundation
import KPZCore
import KPZPlatform
import Testing

@testable import KPZUI

/// A copy of the fast fixture in a fresh folder, and a backup store beside it.
private func scratchCopy() throws -> (url: URL, backups: BackupStore) {
    let dir = FileManager.default.temporaryDirectory
        .appending(path: "KPZUISave-\(UUID().uuidString)")
    try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
    let url = dir.appending(path: "db.kdbx")
    try FileManager.default.copyItem(at: fixtureURL(fastFixture), to: url)
    return (url, BackupStore(root: dir.appending(path: "Backups")))
}

@MainActor
private func openCopy(_ t: TestApp, _ url: URL, backups: BackupStore) async throws -> DatabaseSession {
    t.app.services.backupStore = { backups }
    t.app.settings.autoSave = false
    let session = t.app.open(url: url)
    session.unlockForm.password = fastPassword
    await session.unlock()
    #expect(session.state == .unlocked)
    return session
}

private func titles(in url: URL) throws -> [String] {
    let vault = try Vault.open(
        bytes: Data(contentsOf: url), credentials: .password(fastPassword), cancel: nil)
    defer { vault.lock() }
    return try vault.entries(matching: "").compactMap(\.title)
}

@MainActor
private func addEntry(_ editor: DatabaseEditor, title: String) throws {
    let root = try #require(try editor.vault.groups().first).id
    let id = try #require(try editor.apply(.addEntry(groupId: root)).createdId)
    try editor.apply(.editEntry(entryId: id, changes: [
        .setField(name: "Title", value: title, protect: nil)
    ]))
}

@MainActor
@Test func anEditReachesTheFileWithABackup() async throws {
    let (url, backups) = try scratchCopy()
    let t = TestApp()
    let session = try await openCopy(t, url, backups: backups)
    let editor = try #require(session.editor)
    try addEntry(editor, title: "Saved Entry")
    #expect(editor.hasUnsavedChanges)
    #expect(await editor.save())
    #expect(!editor.hasUnsavedChanges)
    #expect(try titles(in: url).contains("Saved Entry"))
    #expect(try backups.list(key: session.id.uuidString).count == 1)
    // The library shows the new entry.
    let shown = await waitFor { session.library?.visibleEntries.contains { $0.title == "Saved Entry" } == true ? true : nil }
    #expect(shown == true)
    session.lock()
}

@MainActor
@Test func autoSaveWritesAfterAPause() async throws {
    let (url, backups) = try scratchCopy()
    let t = TestApp()
    let session = try await openCopy(t, url, backups: backups)
    t.app.settings.autoSave = true
    let editor = try #require(session.editor)
    editor.autoSaveDelay = .milliseconds(50)
    try addEntry(editor, title: "Auto Saved")
    let done = await waitFor { editor.hasUnsavedChanges ? nil : true }
    #expect(done == true)
    #expect(try titles(in: url).contains("Auto Saved"))
    session.lock()
}

@MainActor
@Test func aFileChangedElsewhereIsMergedBeforeSaving() async throws {
    let (url, backups) = try scratchCopy()
    let t = TestApp()
    let session = try await openCopy(t, url, backups: backups)
    let editor = try #require(session.editor)

    // Another app adds an entry and saves the file.
    let other = try Vault.open(
        bytes: Data(contentsOf: url), credentials: .password(fastPassword), cancel: nil)
    let root = try #require(try other.groups().first).id
    let id = try #require(try other.apply(.addEntry(groupId: root)).createdId)
    try other.apply(.editEntry(entryId: id, changes: [.setField(name: "Title", value: "From Elsewhere", protect: nil)]))
    let bytes = try other.save(options: SaveOptions(), cancel: nil)
    other.lock()
    try bytes.write(to: url)

    try addEntry(editor, title: "From Here")
    #expect(await editor.save())
    let names = try titles(in: url)
    #expect(names.contains("From Elsewhere"))
    #expect(names.contains("From Here"))
    session.lock()
}

@MainActor
@Test func twoOfflineSavesConvergeAfterAnExternalReplacement() async throws {
    let (a, backupsA) = try scratchCopy()
    let (b, backupsB) = try scratchCopy()
    defer {
        try? FileManager.default.removeItem(at: a.deletingLastPathComponent())
        try? FileManager.default.removeItem(at: b.deletingLastPathComponent())
    }
    let first = TestApp()
    let second = TestApp()
    let left = try await openCopy(first, a, backups: backupsA)
    let right = try await openCopy(second, b, backups: backupsB)
    let local = try #require(left.editor)
    let remote = try #require(right.editor)
    try addEntry(local, title: "Left")
    try addEntry(remote, title: "Right")
    #expect(await local.save())
    #expect(await remote.save())
    // Both editors are clean when the sync client delivers the sibling file.
    let incoming = try Data(contentsOf: b)
    try incoming.write(to: a, options: .atomic)
    await local.fileChangedElsewhere()
    let union = try Data(contentsOf: a)
    try union.write(to: b, options: .atomic)
    await remote.fileChangedElsewhere()
    for url in [a, b] {
        let names = try titles(in: url)
        #expect(names.contains("Left") && names.contains("Right"))
        #expect(try Data(contentsOf: url) == union) // no endless rewrites
    }
    let key = left.id.uuidString
    let backup = try #require(try backupsA.list(key: key).first)
    let restored = a.deletingLastPathComponent().appending(path: "restored.kdbx")
    try backupsA.restore(backup, key: key).write(to: restored)
    #expect(try Data(contentsOf: restored) == incoming)
    #expect(try titles(in: restored).contains("Right"))
    left.lock()
    right.lock()
}

@MainActor
@Test func aLockKeepsChangesTheFileCannotTake() async throws {
    let (url, backups) = try scratchCopy()
    let t = TestApp()
    let session = try await openCopy(t, url, backups: backups)
    let editor = try #require(session.editor)
    try addEntry(editor, title: "Kept")
    try FileManager.default.removeItem(at: url)
    await session.lockSavingFirst()
    #expect(session.state == .locked)
    let kept = try backups.list(key: DatabaseEditor.unsavedKey(session.id.uuidString))
    #expect(kept.count == 1)
    // The kept bytes open with the database's password and hold the edit.
    let data = try backups.restore(try #require(kept.first), key: DatabaseEditor.unsavedKey(session.id.uuidString))
    let dir = url.deletingLastPathComponent().appending(path: "kept.kdbx")
    try data.write(to: dir)
    #expect(try titles(in: dir).contains("Kept"))
}

@MainActor
@Test func undoAndRedoGoThroughTheEditor() async throws {
    let (url, backups) = try scratchCopy()
    let t = TestApp()
    let session = try await openCopy(t, url, backups: backups)
    let editor = try #require(session.editor)
    try addEntry(editor, title: "Undone")
    #expect(editor.canUndo)
    try editor.undo()
    try editor.undo()
    #expect(!editor.canUndo)
    #expect(editor.canRedo)
    #expect(await editor.save())
    #expect(try !titles(in: url).contains("Undone"))
    session.lock()
}

@MainActor
@Test func keptChangesAreOfferedAndMergedAtTheNextUnlock() async throws {
    let (url, backups) = try scratchCopy()
    let original = try Data(contentsOf: url)
    let t = TestApp()
    let session = try await openCopy(t, url, backups: backups)
    let editor = try #require(session.editor)
    try addEntry(editor, title: "Kept Then Merged")
    try FileManager.default.removeItem(at: url)
    await session.lockSavingFirst()
    try original.write(to: url)  // the file is back, without the edit

    session.unlockForm.password = fastPassword
    await session.unlock()
    let again = try #require(session.editor)
    #expect(again.keptChanges.count == 1)
    await again.mergeKeptChanges()
    #expect(again.keptChanges.isEmpty)
    #expect(try titles(in: url).contains("Kept Then Merged"))
    #expect(try backups.list(key: DatabaseEditor.unsavedKey(session.id.uuidString)).isEmpty)
    session.lock()
}

@MainActor
@Test func missingRecoveryItemDoesNotDiscardOtherCopies() async throws {
    let (url, backups) = try scratchCopy()
    defer { try? FileManager.default.removeItem(at: url.deletingLastPathComponent()) }
    let original = try Data(contentsOf: url)
    let t = TestApp()
    let session = try await openCopy(t, url, backups: backups)
    let editor = try #require(session.editor)
    let key = DatabaseEditor.unsavedKey(session.id.uuidString)
    try backups.add(original, key: key, keep: 3)
    try backups.add(original, key: key, keep: 3)
    editor.findKeptChanges()
    let missing = try #require(editor.keptChanges.last)
    try backups.remove(missing, key: key)
    await editor.mergeKeptChanges()
    #expect(editor.lastFailure == .cannotMerge)
    #expect(try backups.list(key: key).count == 1)
    #expect(try Data(contentsOf: url) == original)
    session.lock()
}

@MainActor
@Test func aLockThatCanNeitherSaveNorKeepLeavesTheDatabaseOpen() async throws {
    let (url, backups) = try scratchCopy()
    let t = TestApp()
    let session = try await openCopy(t, url, backups: backups)
    t.app.services.backupStore = { nil }  // nowhere to keep anything
    let editor = try #require(session.editor)
    try addEntry(editor, title: "Must Survive")
    try FileManager.default.removeItem(at: url)
    let locked = await session.lockSavingFirst()
    #expect(!locked)
    #expect(session.state == .unlocked)
    // Backups are on but have nowhere to go: the save stops before the file.
    #expect(editor.lastFailure == .writeFailed)
    #expect(editor.hasUnsavedChanges)
    #expect(!editor.isClosing)  // edits work again
    try addEntry(editor, title: "Still Editable")
    session.lock()
}

@MainActor
@Test func editsAreRefusedWhileALockSaves() async throws {
    let (url, backups) = try scratchCopy()
    let t = TestApp()
    let session = try await openCopy(t, url, backups: backups)
    let editor = try #require(session.editor)
    try addEntry(editor, title: "Before Lock")
    editor.beginClosing()
    #expect(throws: EditorError.self) { try addEntry(editor, title: "Too Late") }
    #expect(await session.lockSavingFirst())
    #expect(try titles(in: url).contains("Before Lock"))
}

@MainActor
@Test func touchIDStillOpensAfterASaveAndAKeyChange() async throws {
    let (url, backups) = try scratchCopy()
    let t = TestApp(quickUnlockClient: CoreQuickUnlockClient())
    let session = try await openCopy(t, url, backups: backups)
    #expect(session.setQuickUnlockEnabled(true))
    let editor = try #require(session.editor)

    // A save draws a new KDF seed: the material follows it.
    try addEntry(editor, title: "After Save")
    #expect(await editor.save())
    session.lock()
    await session.quickUnlock()
    #expect(session.state == .unlocked)

    // A new master key: the material follows it too.
    let again = try #require(session.editor)
    try again.apply(.changeCredentials(credentials: .password("new-pass-for-test")))
    #expect(await again.save())
    session.lock()
    await session.quickUnlock()
    #expect(session.state == .unlocked)
    session.lock()
}

@MainActor
@Test func discardOnlyRemovesRecoveryCopiesTheUserSaw() async throws {
    let (url, backups) = try scratchCopy()
    defer { try? FileManager.default.removeItem(at: url.deletingLastPathComponent()) }
    let original = try Data(contentsOf: url)
    let t = TestApp()
    let session = try await openCopy(t, url, backups: backups)
    let editor = try #require(session.editor)
    let key = DatabaseEditor.unsavedKey(session.id.uuidString)
    try backups.add(original, key: key, keep: .max)
    editor.findKeptChanges()
    let first = try #require(editor.keptChanges.first)
    try backups.add(original, key: key, keep: .max)
    editor.discardKeptChanges()
    #expect(editor.keptChanges.count == 1)
    #expect(!editor.keptChanges.contains(first))
    let copy = try #require(editor.keptChanges.first)
    let recovered = url.deletingLastPathComponent().appending(path: "recovered.kdbx")
    try await backups.exportCopy(copy, key: key, to: recovered)
    #expect(try titles(in: recovered) == titles(in: url))
    try Data([1]).write(to: recovered)
    await #expect(throws: (any Error).self) {
        try await backups.exportCopy(copy, key: key, to: recovered)
    }
    #expect(try Data(contentsOf: recovered) == Data([1]))
    #expect(try backups.restore(copy, key: key) == original)
    session.lock()
}

@MainActor
@Test func aReadOnlyGrantIsShownAtUnlockAndChoosingTheFileAgainSaves() async throws {
    let (url, backups) = try scratchCopy()
    let t = TestApp()
    t.app.services.backupStore = { backups }
    t.app.settings.autoSave = false
    let session = t.app.open(url: url)
    // As a bookmark kept from the read-only M4 build: readable, not writable.
    t.files.grantReadOnly(url)
    session.unlockForm.password = fastPassword
    await session.unlock()
    let editor = try #require(session.editor)
    #expect(editor.lastFailure == .noWriteAccess)  // said at once, before any edit

    try addEntry(editor, title: "Waiting Entry")
    #expect(!(await editor.save()))
    #expect(editor.lastFailure == .noWriteAccess)
    #expect(!(try titles(in: url).contains("Waiting Entry")))

    // Another file is refused and changes nothing.
    let other = url.deletingLastPathComponent().appending(path: "other.kdbx")
    try FileManager.default.copyItem(at: url, to: other)
    #expect(editor.grantWriteAccess?(other) == false)
    #expect(editor.lastFailure == .noWriteAccess)

    // File > Open on the same file renews the bookmark and saves what waits.
    #expect(t.app.open(url: url) === session)
    let saved = await waitFor { editor.hasUnsavedChanges ? nil : true }
    #expect(saved == true)
    #expect(editor.lastFailure == nil)
    #expect(try titles(in: url).contains("Waiting Entry"))
    session.lock()
}

@MainActor
@Test func aLockedFileIsReadOnlyNotAMissingGrant() async throws {
    let (url, backups) = try scratchCopy()
    let t = TestApp()
    let session = try await openCopy(t, url, backups: backups)
    let editor = try #require(session.editor)
    #expect(editor.lastFailure == nil)
    try FileManager.default.setAttributes([.immutable: true], ofItemAtPath: url.path)
    defer { try? FileManager.default.setAttributes([.immutable: false], ofItemAtPath: url.path) }
    try addEntry(editor, title: "Refused")
    #expect(!(await editor.save()))
    #expect(editor.lastFailure == .readOnly)
    session.lock()
}

/// A Mac that locks by itself: an open entry window's edits are not in the file, which nobody
/// asked for, but come back after the next unlock (D43).
@MainActor
@Test func anAutomaticLockKeepsTheEditsOfOpenEntryWindows() async throws {
    let (url, backups) = try scratchCopy()
    defer { try? FileManager.default.removeItem(at: url.deletingLastPathComponent()) }
    let t = TestApp()
    let session = try await openCopy(t, url, backups: backups)
    let editor = try #require(session.editor)
    try addEntry(editor, title: "Second")
    #expect(await editor.save())
    let original = try Data(contentsOf: url)
    let windows = try #require(session.library?.entryWindows)
    let entries = try editor.vault.entries(matching: "", options: SearchOptions(hasOtp: false))
    let ids = entries.prefix(2).map(\.id)
    try #require(ids.count == 2)
    let good = try #require(windows.window(for: ids[0], editor: editor))
    let unfinished = try #require(windows.window(for: ids[1], editor: editor))
    good.model.draft.title = "Typed Before Lunch"
    _ = unfinished.model.addField()
    #expect(!unfinished.model.canSave)

    t.app.lockAll()
    // A form that cannot be saved never keeps the database open.
    for _ in 0..<200 where session.state != .locked { try await Task.sleep(for: .milliseconds(20)) }
    #expect(session.state == .locked)
    #expect(good.model.isClosed && unfinished.model.isClosed)
    #expect(try Data(contentsOf: url) == original)

    session.unlockForm.password = fastPassword
    await session.unlock()
    let again = try #require(session.editor)
    #expect(again.keptChanges.count == 1)
    #expect(!again.recoveryOnly)
    await again.mergeKeptChanges()
    #expect(try titles(in: url).contains("Typed Before Lunch"))
    #expect(again.keptChanges.isEmpty)
    session.lock()
}

@MainActor
@Test func anAutomaticLockStillLocksWhenEditsCannotBeKept() async throws {
    let (url, backups) = try scratchCopy()
    defer { try? FileManager.default.removeItem(at: url.deletingLastPathComponent()) }
    let original = try Data(contentsOf: url)
    let t = TestApp()
    let session = try await openCopy(t, url, backups: backups)
    t.app.services.backupStore = { nil }
    let editor = try #require(session.editor)
    let id = try #require(try editor.vault.entries(matching: "", options: SearchOptions(hasOtp: false)).first?.id)
    let window = try #require(session.library?.entryWindows.window(for: id, editor: editor))
    window.model.draft.title = "Not Kept"
    #expect(await session.lockSavingFirst())
    #expect(session.state == .locked)
    #expect(try Data(contentsOf: url) == original)
}

/// Adds an entry that cannot be saved, closes the tab (the edit is kept), opens the file again
/// and returns how many kept copies are offered.
@MainActor
private func keptAfterReopening(
    _ t: TestApp, _ url: URL, backups: BackupStore, between: () throws -> Void = {}
) async throws -> Int {
    let session = try await openCopy(t, url, backups: backups)
    try addEntry(try #require(session.editor), title: "Kept Entry")
    let original = try Data(contentsOf: url)
    try FileManager.default.removeItem(at: url)
    #expect(await session.closeSavingFirst())
    t.app.close(session)
    try original.write(to: url)
    try between()
    let again = try await openCopy(t, url, backups: backups)
    defer { again.lock() }
    return try #require(again.editor).keptChanges.count
}

@MainActor
@Test func keptChangesOfAReadOnlyFileAreOfferedAfterReopening() async throws {
    let (url, backups) = try scratchCopy()
    let t = TestApp()
    t.files.refuseReadWriteBookmark(url)
    #expect(try await keptAfterReopening(t, url, backups: backups) == 1)
    #expect(t.app.recents.items.count == 1)
}

@MainActor
@Test func keptChangesAreOfferedAlsoWithoutTheRecentList() async throws {
    let (url, backups) = try scratchCopy()
    let t = TestApp()
    t.app.settings.recentListEnabled = false
    t.app.recents.isEnabled = false
    #expect(try await keptAfterReopening(t, url, backups: backups) == 1)
}

@MainActor
@Test func aFileMadeAgainAtTheSamePlaceKeepsItsRowAndItsKeptChanges() async throws {
    let (url, backups) = try scratchCopy()
    let t = TestApp()
    let kept = try await keptAfterReopening(t, url, backups: backups) { t.files.breakBookmarks(of: url) }
    #expect(kept == 1)
    #expect(t.app.recents.items.count == 1)
}

@MainActor
@Test func mergingKeptChangesSaysTheyAreRecovered() async throws {
    let (url, backups) = try scratchCopy()
    let t = TestApp()
    _ = try await keptAfterReopening(t, url, backups: backups)
    let session = try await openCopy(t, url, backups: backups)
    defer { session.lock() }
    let editor = try #require(session.editor)
    await editor.mergeKeptChanges()
    #expect(editor.lastMerge != nil)
    #expect(editor.lastMergeWasKept)
}

/// The id a database gets from its place says nothing about which database lies there: Touch
/// ID is turned on per database (SECURITY_DESIGN.md) and must not pass to the next one.
@MainActor
@Test(arguments: [false, true])
func quickUnlockDoesNotPassToAFileFoundAgainByItsPlace(withRecents: Bool) async throws {
    let (url, backups) = try scratchCopy()
    let t = TestApp()
    if !withRecents {
        t.app.settings.recentListEnabled = false
        t.app.recents.isEnabled = false
    }
    let first = try await openCopy(t, url, backups: backups)
    #expect(first.setQuickUnlockEnabled(true))
    first.lock()
    #expect(first.unlockForm.canQuickUnlock)
    t.app.close(first)
    // Another database at the same place.
    try FileManager.default.removeItem(at: url)
    try FileManager.default.copyItem(at: fixtureURL(fastFixture), to: url)
    t.files.breakBookmarks(of: url)
    let second = try await openCopy(t, url, backups: backups)
    #expect(second.id == first.id)
    #expect(!second.isQuickUnlockEnabled)
    #expect(try t.store.storedDate(for: second.id) == nil)
    second.lock()
    #expect(!second.unlockForm.canQuickUnlock)
    t.app.close(second)
}
