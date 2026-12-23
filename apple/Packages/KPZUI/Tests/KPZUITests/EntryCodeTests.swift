// One-time codes and passkeys in the entry editor: added, changed and removed with the rest
// of the entry as one version, and never shown as raw fields.

import Foundation
import KPZCore
import KPZPlatform
import Testing

@testable import KPZUI

private let key = "JBSWY3DPEHPK3PXP"

@MainActor
private func opened() async throws -> (TestApp, DatabaseSession, DatabaseEditor, String) {
    let dir = FileManager.default.temporaryDirectory.appending(path: "KPZUICode-\(UUID().uuidString)")
    try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
    let url = dir.appending(path: "db.kdbx")
    try FileManager.default.copyItem(at: fixtureURL(fastFixture), to: url)
    let t = TestApp()
    let backups = BackupStore(root: dir.appending(path: "Backups"))
    t.app.services.backupStore = { backups }
    t.app.settings.autoSave = false
    let session = t.app.open(url: url)
    session.unlockForm.password = fastPassword
    await session.unlock()
    let editor = try #require(session.editor)
    return (t, session, editor, try #require(try editor.vault.entries(matching: "").first).id)
}

@MainActor
@Test func aCodeIsAddedChangedAndRemovedInTheEditor() async throws {
    let (t, session, editor, id) = try await opened()
    defer { session.lock() }
    let vault = editor.vault
    let versions = try vault.entry(id: id).historyCount

    // Added together with another change: one version.
    var model = try #require(EntryEditorModel(editor: editor, entryID: id))
    #expect(model.draft.code == nil && !model.hadPasskey)
    model.addOneTimeCode()
    #expect(model.isValid)  // nothing typed yet: saving would leave it out
    #expect(model.changes().isEmpty)
    model.enterOneTimeCode("jbsw y3dp")
    #expect(model.draft.code?.problem == .unreadable && !model.canSave)
    model.enterOneTimeCode("jbsw y3dp ehpk 3pxp")
    let now = Date(unixSeconds: 1_700_000_000)
    let preview = try #require(model.draft.code?.code(at: now)?.code)
    model.draft.title = "With code"
    let printed = "\(try #require(model.draft.code))"
    #expect(!printed.contains("3pxp"))
    t.clock.advance(days: 1)  // edits of one second share a version
    #expect(model.save())
    #expect(try vault.entry(id: id).historyCount == versions + 1)
    #expect(try vault.totp(id: id, at: now)?.code == preview)

    // Changed: the key stays, the settings are new.
    model = try #require(EntryEditorModel(editor: editor, entryID: id))
    #expect(model.draft.code?.key == key && !model.isDirty)
    #expect(!model.draft.fields.contains { $0.name == "otp" })
    model.draft.code?.style = .digits(8)
    model.draft.code?.period = 0
    #expect(model.draft.code?.problem == .period && !model.canSave)
    model.draft.code?.period = 60
    t.clock.advance(days: 1)  // edits of one second share a version
    #expect(model.save())
    let changed = try #require(try vault.totp(id: id, at: now))
    #expect(changed.code.count == 8 && changed.period == 60)

    // The same key typed another way is no change.
    model = try #require(EntryEditorModel(editor: editor, entryID: id))
    model.enterOneTimeCode("JBSW-Y3DP-EHPK-3PXP")
    #expect(model.changes().isEmpty)
    model.enterOneTimeCode("")
    #expect(model.draft.code?.problem == .noKey && !model.canSave)

    // Removed; the old version keeps it.
    model.draft.code = nil
    #expect(model.removesOneTimeCode && model.canSave)
    t.clock.advance(days: 1)  // edits of one second share a version
    #expect(model.save())
    #expect(try !vault.entry(id: id).hasOtp)
    let history = try #require(EntryHistoryModel(editor: editor, entryID: id))
    let row = try #require(history.fields.first { $0.id == "otp" })
    #expect(row.isConcealed && history.differences["otp"] == .removed)
    #expect(history.restoreSelected())
    #expect(try vault.totp(id: id, at: now)?.code == changed.code)
}

@MainActor
@Test func aPastedLinkSetsTheOptionsAndFieldsMayNotPoseAsCodes() async throws {
    let (_, session, editor, id) = try await opened()
    defer { session.lock() }
    let model = try #require(EntryEditorModel(editor: editor, entryID: id))
    model.enterOneTimeCode("otpauth://hotp/x?secret=\(key)&counter=1")
    #expect(model.draft.code?.problem == .unsupported)
    model.enterOneTimeCode("otpauth://totp/Shop:ann?secret=\(key)&issuer=Shop&digits=8&period=60&algorithm=SHA256")
    let code = try #require(model.draft.code)
    #expect(code.key == key && code.style == .digits(8) && code.period == 60 && code.algorithm == .sha256)
    #expect(code.link?.contains("issuer=Shop") == true)
    let field = model.addField()
    for name in ["otp", "TimeOtp-Period", "KPEX_PASSKEY_USERNAME"] {
        model.setName(name, of: field)
        #expect(model.problem(for: field) == .managedName)
    }
}

@MainActor
@Test func aCodeNobodyCanReadStaysUntilReplacedOrRemoved() async throws {
    let (t, session, editor, id) = try await opened()
    defer { session.lock() }
    let vault = editor.vault
    try editor.apply(.editEntry(entryId: id, changes: [
        .setField(name: "HmacOtp-Secret-Base32", value: key, protect: true),
        .setField(name: "HmacOtp-Counter", value: "4", protect: false),
    ]))
    var model = try #require(EntryEditorModel(editor: editor, entryID: id))
    #expect(model.draft.code?.isUnreadable == true && !model.isDirty && model.isValid)
    #expect(!model.draft.fields.contains { $0.name.hasPrefix("HmacOtp-") })
    model.draft.title = "Other"
    t.clock.advance(days: 1)  // edits of one second share a version
    #expect(model.save())
    #expect(try vault.revealString(id: id, field: "HmacOtp-Counter") == "4")

    model = try #require(EntryEditorModel(editor: editor, entryID: id))
    model.addOneTimeCode()
    #expect(!model.canSave)  // an empty form must not take the old code away
    model.enterOneTimeCode(key)
    t.clock.advance(days: 1)  // edits of one second share a version
    #expect(model.save())
    #expect(try vault.oneTimeCodeSettings(id: id)?.key == key)
    #expect(try !vault.entry(id: id).fields.contains { $0.name.hasPrefix("HmacOtp-") })
}

@MainActor
@Test func aPasskeyIsOneLineAndCanBeRemoved() async throws {
    let (t, session, editor, id) = try await opened()
    defer { session.lock() }
    let vault = editor.vault
    try editor.apply(.createPasskey(
        groupId: nil, entryId: id, rpId: "shop.example.test", userName: "ann", userHandle: Data([1, 2])))
    let snapshot = try LibrarySnapshot.load(from: vault)
    #expect(LibraryFilter.rows(snapshot.rows, for: .smart(.passkeys), now: .now).map(\.id) == [id])
    let detail = EntryDetailModel(vault: vault, entryID: id, services: editor.sessionServices)
    #expect(detail?.passkey?.text == "ann at shop.example.test")
    #expect(detail?.fields.contains { $0.id.hasPrefix("KPEX_") } == false)

    var model = try #require(EntryEditorModel(editor: editor, entryID: id))
    #expect(!model.draft.fields.contains { $0.name.hasPrefix("KPEX_") })
    model.draft.passkey = nil
    #expect(model.isDirty)
    model.keepPasskey()
    #expect(!model.isDirty)
    model.draft.passkey = nil
    t.clock.advance(days: 1)  // edits of one second share a version
    #expect(model.save())
    #expect(try !vault.entry(id: id).hasPasskey)
    #expect(try vault.passkeys(rpId: "shop.example.test").isEmpty)

    // The earlier version still has it, without its key in sight.
    let history = try #require(EntryHistoryModel(editor: editor, entryID: id))
    #expect(history.differences["KPEX_PASSKEY_RELYING_PARTY"] == .removed)
    #expect(!history.fields.contains { $0.id.contains("PRIVATE") })
    model = try #require(EntryEditorModel(editor: editor, entryID: id))
    #expect(!model.hadPasskey)
}
