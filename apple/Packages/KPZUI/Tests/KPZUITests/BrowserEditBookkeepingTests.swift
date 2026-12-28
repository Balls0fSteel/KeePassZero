// Browser edits go straight into the vault (through the FFI, on a connection thread); the
// editor must still never lose them at a lock, a merge or a quit (M8 review, AGENTS.md rule 1).
// A "browser edit" here is a command applied to the vault directly, bypassing the editor.

import Foundation
import KPZCore
import KPZPlatform
import Testing

@testable import KPZUI

private func scratchCopy() throws -> (url: URL, backups: BackupStore) {
    let dir = FileManager.default.temporaryDirectory
        .appending(path: "KPZUIBrowserEdit-\(UUID().uuidString)")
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

/// What a browser save does to the vault: one command, no editor involved.
private func browserSave(_ vault: Vault, title: String) throws {
    let root = try #require(try vault.groups().first).id
    let id = try #require(try vault.apply(.addEntry(groupId: root), now: Date()).createdId)
    _ = try vault.apply(
        .editEntry(entryId: id, changes: [.setField(name: "Title", value: title, protect: nil)]),
        now: Date())
}

@MainActor
@Test func aBrowserEditBeforeTheEditorHearsOfItIsSavedByALock() async throws {
    let (url, backups) = try scratchCopy()
    defer { try? FileManager.default.removeItem(at: url.deletingLastPathComponent()) }
    let t = TestApp()
    let session = try await openCopy(t, url, backups: backups)
    let editor = try #require(session.editor)
    try browserSave(editor.vault, title: "From Browser")
    // The cached flag has not heard of it yet (the saveNeeded hop is still queued).
    #expect(!editor.hasUnsavedChanges)
    session.lockSoon()
    #expect(await waitFor { session.state == .locked ? true : nil } == true)
    #expect(try titles(in: url).contains("From Browser"))
}

@MainActor
@Test func aBrowserEditDuringAMergeIsNotMarkedSaved() async throws {
    let (a, backupsA) = try scratchCopy()
    let (b, backupsB) = try scratchCopy()
    defer {
        try? FileManager.default.removeItem(at: a.deletingLastPathComponent())
        try? FileManager.default.removeItem(at: b.deletingLastPathComponent())
    }
    let left = try await openCopy(TestApp(), a, backups: backupsA)
    let right = try await openCopy(TestApp(), b, backups: backupsB)
    let local = try #require(left.editor)
    let remote = try #require(right.editor)
    let root = try #require(try remote.vault.groups().first).id
    let id = try #require(try remote.apply(.addEntry(groupId: root)).createdId)
    try remote.apply(.editEntry(entryId: id, changes: [.setField(name: "Title", value: "Right", protect: nil)]))
    #expect(await remote.save())
    try Data(contentsOf: b).write(to: a, options: .atomic)
    #expect(!local.hasUnsavedChanges)  // clean when the other copy arrives
    // The browser edit lands while the merge is being finished.
    local.onMerged = { do { try browserSave(local.vault, title: "Mid Merge") } catch { Issue.record("hook failed \(error)") } }
    await local.fileChangedElsewhere()
    let names = try titles(in: a)
    #expect(names.contains("Right"))
    #expect(names.contains("Mid Merge"))
    #expect(!local.hasUnsavedChanges)
    left.lock()
    right.lock()
}

@MainActor
@Test func onceALockIsSavingBrowserRequestsAreRefused() async throws {
    let (url, backups) = try scratchCopy()
    defer { try? FileManager.default.removeItem(at: url.deletingLastPathComponent()) }
    let t = TestApp()
    let session = try await openCopy(t, url, backups: backups)
    let editor = try #require(session.editor)
    #expect(editor.browserGate.enter())
    editor.browserGate.leave()
    #expect(await editor.saveBeforeLock())
    #expect(!editor.browserGate.enter())
    // A refused lock gives the browser its way back.
    editor.resumeAfterRefusedLock()
    #expect(editor.browserGate.enter())
    editor.browserGate.leave()
    session.lock()
}

@MainActor
@Test func aRequestAlreadyInsideTheVaultIsWaitedForAndSaved() async throws {
    let (url, backups) = try scratchCopy()
    defer { try? FileManager.default.removeItem(at: url.deletingLastPathComponent()) }
    let t = TestApp()
    let session = try await openCopy(t, url, backups: backups)
    let editor = try #require(session.editor)
    #expect(editor.browserGate.enter())  // a request is inside the vault
    let locking = Task { await session.lockSavingFirst() }
    #expect(await waitFor { editor.isClosing ? true : nil } == true)
    #expect(!editor.browserGate.enter())  // no new one gets in
    try browserSave(editor.vault, title: "Late Browser")  // the one inside finishes its edit
    editor.browserGate.leave()
    #expect(await locking.value)
    #expect(session.state == .locked)
    #expect(try titles(in: url).contains("Late Browser"))
}

@MainActor
@Test func aClosingEditorAnswersTheBrowserAsLocked() async throws {
    let t = TestApp()
    let path = shortSocketPath()
    t.app.browser.socketPathOverride = path
    t.app.browser.peerVerifierOverride = { _ in true }
    t.app.settings.browserSupportEnabled = true
    defer { t.app.settings.browserSupportEnabled = false }
    let session = await t.unlocked()
    let editor = try #require(session.editor)
    let client = try await BrowserTestClient(path: path)
    defer { client.disconnect() }
    editor.beginClosing()
    // A browser that connects now gets its keys, and its requests an answer it can match.
    let keys = try await client.exchangeKeys()
    #expect(keys.errorCode == nil && keys.publicKey != nil)
    let refused = try await client.send(.hash, id: "r1")
    #expect(refused.errorCode == 1)  // "Database not opened"
    #expect(refused.action == "get-databasehash")
    #expect(refused.nonce == BrowserTestClient.Sealed.hash.replyNonce)
    #expect(refused.requestID == "r1")
    // The lock was refused: the same connection reaches the database again.
    editor.resumeAfterRefusedLock()
    let answered = try await client.send(.hashAgain, id: "r2")
    #expect(answered.errorCode == nil && answered.message != nil)
    session.lock()
}

@MainActor
@Test func aLockWaitsForAnImportOrBrowserSaveInsideTheVault() async throws {
    let (url, backups) = try scratchCopy()
    defer { try? FileManager.default.removeItem(at: url.deletingLastPathComponent()) }
    let session = try await openCopy(TestApp(), url, backups: backups)
    let editor = try #require(session.editor)
    // Inside, with nothing changed yet: the lock may not call the vault clean and go.
    #expect(editor.browserGate.enter())
    session.lockSoon()
    #expect(session.state != .locked)
    try browserSave(editor.vault, title: "Imported")
    editor.browserGate.leave()
    #expect(await waitFor { session.state == .locked ? true : nil } == true)
    #expect(try titles(in: url).contains("Imported"))
}
