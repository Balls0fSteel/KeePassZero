// Changing the master key when something goes wrong: the user must always be told which key
// opens the file, and the remembered key file must follow the change.

import Foundation
import KPZCore
import KPZPlatform
import Testing

@testable import KPZUI

@MainActor
private func opened(
    _ t: TestApp, _ fixture: String = fastFixture
) async throws -> (DatabaseSession, DatabaseEditor, URL) {
    let dir = FileManager.default.temporaryDirectory.appending(path: "KPZUIKey-\(UUID().uuidString)")
    try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
    let url = dir.appending(path: "db.kdbx")
    try FileManager.default.copyItem(at: fixtureURL(fixture), to: url)
    let backups = BackupStore(root: dir.appending(path: "Backups"))
    t.app.services.backupStore = { backups }
    t.app.settings.autoSave = false
    let session = t.app.open(url: url)
    await session.unlock(password: fastPassword, keyFile: nil)
    return (session, try #require(session.editor), url)
}

@MainActor
private func fill(_ model: ChangeMasterKeyModel, _ password: String) {
    model.form.password = password
    model.form.confirmation = password
}

@MainActor
@Test func aKeyChangeThatCouldNotBeSavedSaysSoAndCanBeTriedAgain() async throws {
    let t = TestApp()
    let (session, editor, url) = try await opened(t)
    let original = try Data(contentsOf: url)
    try FileManager.default.removeItem(at: url)
    let model = ChangeMasterKeyModel(editor: editor)
    #expect(!model.needsUpgrade)
    fill(model, "demo-new-key")
    #expect(await !model.apply())
    #expect(model.notSaved == .fileMissing)
    #expect(await !model.retry())
    #expect(model.notSaved == .fileMissing)

    try original.write(to: url)
    #expect(await model.retry())
    #expect(model.notSaved == nil)
    session.lock()
    await session.unlock(password: "demo-new-key", keyFile: nil)
    #expect(session.state == .unlocked)
    session.lock()
}

@MainActor
@Test func changesKeptWithANewerKeyExplainThemselves() async throws {
    let t = TestApp()
    let (session, editor, url) = try await opened(t)
    let original = try Data(contentsOf: url)
    try FileManager.default.removeItem(at: url)
    let model = ChangeMasterKeyModel(editor: editor)
    fill(model, "demo-new-key")
    #expect(await !model.apply())
    model.close()
    #expect(await session.lockSavingFirst())
    try original.write(to: url)
    await session.unlock(password: fastPassword, keyFile: nil)
    let again = try #require(session.editor)
    #expect(again.keptChanges.count == 1)
    await again.mergeKeptChanges()
    #expect(again.lastFailure == .keptWithOtherKey)
    #expect(again.keptChanges.count == 1, "the kept copy stays")

    // It does not stand in the way of a copy that this key opens.
    let group = try #require(try again.vault.groups().first).id
    _ = try again.apply(.addGroup(parentId: group, name: "Kept"))
    try FileManager.default.removeItem(at: url)
    #expect(await session.lockSavingFirst())
    try original.write(to: url)
    await session.unlock(password: fastPassword, keyFile: nil)
    let third = try #require(session.editor)
    #expect(third.keptChanges.count == 2)
    await third.mergeKeptChanges()
    #expect(try third.vault.groups().contains { $0.name == "Kept" })
    #expect(third.lastFailure == .keptWithOtherKey)
    #expect(third.keptChanges.count == 1)
    third.discardKeptChanges()
    #expect(third.keptChanges.isEmpty && third.lastFailure == nil)
    session.lock()
}

@MainActor
@Test func theRememberedKeyFileFollowsAKeyChange() async throws {
    let dir = FileManager.default.temporaryDirectory.appending(path: "KPZUIKey-\(UUID().uuidString)")
    try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
    let first = dir.appending(path: "first.bin"), second = dir.appending(path: "second.bin")
    try Data("synthetic key file one".utf8).write(to: first)
    try Data("synthetic key file two".utf8).write(to: second)
    let t = TestApp()
    t.app.services.backupStore = { BackupStore(root: dir.appending(path: "Backups")) }
    let session = try await t.app.createDatabase(
        at: dir.appending(path: "db.kdbx"), name: "N", password: "demo-a", keyFile: first,
        kdf: .aesKdf(rounds: 1000))
    #expect(session.keyFileBookmark != nil)

    // Another key file: the unlock form offers that one.
    var model = ChangeMasterKeyModel(editor: session.editor)
    fill(model, "demo-b")
    model.form.keyFileURL = second
    #expect(await model.apply())
    session.lock()
    #expect(session.unlockForm.keyFileURL?.lastPathComponent == "second.bin")
    session.unlockForm.password = "demo-b"
    await session.unlock()
    #expect(session.state == .unlocked)

    // No key file any more: the right password is enough.
    model = ChangeMasterKeyModel(editor: session.editor)
    fill(model, "demo-c")
    #expect(await model.apply())
    #expect(session.keyFileBookmark == nil)
    session.lock()
    #expect(session.unlockForm.keyFileURL == nil)
    session.unlockForm.password = "demo-c"
    await session.unlock()
    #expect(session.state == .unlocked)

    // Nothing was remembered, so a key file is not remembered unasked.
    model = ChangeMasterKeyModel(editor: session.editor)
    fill(model, "demo-d")
    model.form.keyFileURL = first
    #expect(await model.apply())
    #expect(session.keyFileBookmark == nil)
    session.lock()
}

@MainActor
@Test func anOlderFormatAsksBeforeTheKeyChanges() async throws {
    let t = TestApp()
    let (session, editor, _) = try await opened(t, "k3_aeskdf6000_salsa20_pw.kdbx")
    let model = ChangeMasterKeyModel(editor: editor)
    let settings = try DatabaseSettingsModel(editor: editor)
    #expect(model.needsUpgrade && settings.needsUpgrade)
    #expect(!editor.hasUnsavedChanges)
    model.allowUpgrade()
    #expect(!model.needsUpgrade && !settings.needsUpgrade)
    fill(model, "demo-new-key")
    #expect(await model.apply())
    session.lock()
    await session.unlock(password: "demo-new-key", keyFile: nil)
    #expect(session.state == .unlocked)
    session.lock()
}
