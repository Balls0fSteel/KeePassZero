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
    let path = "/tmp/kpzb-\(UUID().uuidString.prefix(8)).sock"
    t.app.browser.socketPathOverride = path
    t.app.browser.peerVerifierOverride = { _ in true }
    t.app.settings.browserSupportEnabled = true
    defer { t.app.settings.browserSupportEnabled = false }
    let session = await t.unlocked()
    let editor = try #require(session.editor)
    func ask() async -> Int? {
        await Task.detached {
            let fd = socket(AF_UNIX, SOCK_STREAM, 0)
            var address = sockaddr_un()
            address.sun_family = sa_family_t(AF_UNIX)
            let bytes = Array(path.utf8)
            withUnsafeMutableBytes(of: &address.sun_path) { raw in
                for (i, b) in bytes.enumerated() { raw[i] = b }
                raw[bytes.count] = 0
            }
            let result = withUnsafePointer(to: &address) { pointer in
                pointer.withMemoryRebound(to: sockaddr.self, capacity: 1) {
                    connect(fd, $0, socklen_t(MemoryLayout<sockaddr_un>.size))
                }
            }
            defer { close(fd) }
            guard result == 0 else { return nil }
            var noSigPipe: Int32 = 1
            setsockopt(fd, SOL_SOCKET, SO_NOSIGPIPE, &noSigPipe, socklen_t(MemoryLayout<Int32>.size))
            var timeout = timeval(tv_sec: 5, tv_usec: 0)
            setsockopt(fd, SOL_SOCKET, SO_RCVTIMEO, &timeout, socklen_t(MemoryLayout<timeval>.size))
            _ = BrowserSocketServer.writeFrame(fd, Data("not json".utf8))
            guard let body = BrowserSocketServer.readFrame(fd) else { return nil }
            let object = try? JSONSerialization.jsonObject(with: body) as? [String: Any]
            return object?["errorCode"] as? Int
        }.value
    }
    let open = await ask()
    #expect(open != nil && open != 1)  // the protocol answered (a malformed request)
    editor.beginClosing()
    let closing = await ask()
    #expect(closing == 1)  // "Database not opened"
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
