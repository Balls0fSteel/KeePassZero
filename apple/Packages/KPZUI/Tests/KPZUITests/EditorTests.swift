// The entry editor and the history view's model (M5): a save is one edit with only what
// changed, cancel changes nothing, duplicate and delete, history restore and delete.

import AppKit
import Foundation
import KPZCore
import KPZPlatform
import Testing

@testable import KPZUI

/// A copy of the fast fixture in a fresh folder, unlocked, auto-save off.
@MainActor
private func openEditable() async throws -> (TestApp, DatabaseSession, DatabaseEditor, String) {
    let dir = FileManager.default.temporaryDirectory
        .appending(path: "KPZUIEdit-\(UUID().uuidString)")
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
    let id = try #require(try editor.vault.entries(matching: "").first).id
    return (t, session, editor, id)
}

@MainActor
@Test func editorSavesOnlyTheChangesAsOneVersion() async throws {
    let (_, session, editor, id) = try await openEditable()
    defer { session.lock() }
    let vault = editor.vault
    let before = try vault.entry(id: id)
    let revision = try vault.revision()

    let model = try #require(EntryEditorModel(editor: editor, entryID: id))
    #expect(model.draft.title == "test entry")
    #expect(model.draft.password == "hunter2")
    #expect(model.passwordStrength != nil)
    #expect(!model.isDirty)

    model.draft.password = "correct-horse-demo-9"
    let field = model.addField()
    model.setName("PIN", of: field)
    model.setValue("1234", of: field)
    #expect(model.isDirty)
    #expect(model.changes().count == 2)
    #expect(model.save())
    #expect(model.isClosed)
    #expect(model.draft == EntryDraft())

    // One edit, one history version.
    #expect(try vault.revision() == revision + 1)
    let after = try vault.entry(id: id)
    #expect(after.historyCount == before.historyCount + 1)
    #expect(try vault.revealString(id: id, field: "Password") == "correct-horse-demo-9")
    #expect(try vault.revealString(id: id, field: "PIN") == "1234")
    #expect(after.title == "test entry")
    #expect(editor.hasUnsavedChanges)
}

@MainActor
@Test func editorCancelChangesNothing() async throws {
    let (_, session, editor, id) = try await openEditable()
    defer { session.lock() }
    let revision = try editor.vault.revision()
    let model = try #require(EntryEditorModel(editor: editor, entryID: id))
    model.draft.title = "Changed"
    model.draft.password = "changed"
    model.cancel()
    #expect(model.isClosed)
    #expect(model.draft.password.isEmpty)
    #expect(try editor.vault.revision() == revision)
    #expect(try editor.vault.entry(id: id).title == "test entry")
}

@MainActor
@Test func editorSavingNothingWritesNothing() async throws {
    let (_, session, editor, id) = try await openEditable()
    defer { session.lock() }
    let revision = try editor.vault.revision()
    let model = try #require(EntryEditorModel(editor: editor, entryID: id))
    #expect(model.changes().isEmpty)
    #expect(model.save())
    #expect(try editor.vault.revision() == revision)
}

@MainActor
@Test func editorRefusesBadFieldNames() async throws {
    let (_, session, editor, id) = try await openEditable()
    defer { session.lock() }
    let model = try #require(EntryEditorModel(editor: editor, entryID: id))
    let first = model.addField()
    #expect(model.problem(for: first) == .emptyName)
    model.setName("Password", of: first)
    #expect(model.problem(for: first) == .reservedName)
    model.setName("Code", of: first)
    let second = model.addField()
    model.setName("Code", of: second)
    #expect(model.problem(for: second) == .duplicateName)
    #expect(!model.canSave)
    #expect(!model.save())
    #expect(!model.isClosed)
    model.removeField(second)
    #expect(model.canSave)
}

@MainActor
@Test func editorProtectionFollowsTheNameUntilChosen() async throws {
    let (_, session, editor, id) = try await openEditable()
    defer { session.lock() }
    let model = try #require(EntryEditorModel(editor: editor, entryID: id))
    let field = model.addField()
    model.setName("Recovery Password", of: field)
    let expected = try editor.vault.shouldProtect(id: id, field: "Recovery Password")
    #expect(model.draft.fields[0].isProtected == expected)
    model.setProtected(!expected, of: field)
    model.setName("Recovery Password 2", of: field)
    #expect(model.draft.fields[0].isProtected == !expected)
}

@MainActor
@Test func editorRenamesFieldsAndEditsTagsExpiryIconAndAttachments() async throws {
    let (_, session, editor, id) = try await openEditable()
    defer { session.lock() }
    let vault = editor.vault
    let model = try #require(EntryEditorModel(editor: editor, entryID: id))
    let field = model.addField()
    model.setName("Old Name", of: field)
    model.setValue("demo value", of: field)
    model.draft.tagsText = "demo, work ;  "
    let expiry = Date(unixSeconds: 1_800_000_000)
    model.draft.expires = expiry
    model.setIcon(12)
    model.addAttachment(name: "demo.txt", data: Data("demo attachment".utf8))
    #expect(model.save())

    var entry = try vault.entry(id: id)
    #expect(entry.tags == ["demo", "work"])
    #expect(entry.expiresAt == 1_800_000_000)
    #expect(entry.iconId == 12)
    #expect(entry.attachments.map(\.name) == ["demo.txt"])
    #expect(entry.fields.contains { $0.name == "Old Name" })

    // Rename, export, remove, clear.
    let again = try #require(EntryEditorModel(editor: editor, entryID: id))
    #expect(again.draft.tags == ["demo", "work"])
    #expect(again.draft.expires == expiry)
    var exported: Data?
    exported = again.attachmentData("demo.txt")
    #expect(again.attachmentData("missing.txt") == nil)
    #expect(exported == Data("demo attachment".utf8))
    let fieldID = try #require(again.draft.fields.first { $0.name == "Old Name" }).id
    again.setName("New Name", of: fieldID)
    again.removeAttachment("demo.txt")
    again.draft.tagsText = ""
    again.draft.expires = nil
    #expect(again.save())

    entry = try vault.entry(id: id)
    #expect(!entry.fields.contains { $0.name == "Old Name" })
    #expect(try vault.revealString(id: id, field: "New Name") == "demo value")
    #expect(entry.attachments.isEmpty)
    #expect(entry.tags.isEmpty)
    #expect(entry.expiresAt == nil)
}

@MainActor
@Test func editorDuplicatesAndDeletes() async throws {
    let (_, session, editor, id) = try await openEditable()
    defer { session.lock() }
    let vault = editor.vault
    let count = try vault.entries(matching: "").count
    let model = try #require(EntryEditorModel(editor: editor, entryID: id))
    let copy = try #require(model.duplicate())
    #expect(copy != id)
    #expect(try vault.entries(matching: "").count == count + 1)
    #expect(try vault.revealString(id: copy, field: "Password") == "hunter2")

    let binOn = try vault.databaseSettings().recycleBinEnabled
    #expect(model.deletesPermanently == !binOn)
    let kind = model.delete()
    #expect(model.isClosed)
    #expect(try vault.entries(matching: "").count == count)
    if binOn {
        #expect(kind == .movedToRecycleBin)
        #expect(try vault.entry(id: id).inRecycleBin)
    } else {
        #expect(kind == .removed)
    }
}

@MainActor
@Test func historyComparesFieldsWithoutRevealingEitherPassword() async throws {
    let (t, session, editor, id) = try await openEditable()
    defer { session.lock() }
    try editor.apply(.editEntry(entryId: id, changes: [
        .setField(name: "Old field", value: "former", protect: false),
        .setField(name: "Private", value: "example", protect: false),
    ]))
    t.clock.advance(days: 1)
    try editor.apply(.editEntry(entryId: id, changes: [
        .removeField(name: "Old field"),
        .setField(name: "New field", value: "new", protect: false),
        .setField(name: "Private", value: "example", protect: true),
        .setField(name: "Password", value: "test-only", protect: true),
    ]))
    let history = try #require(EntryHistoryModel(editor: editor, entryID: id))
    #expect(history.addedFields.map(\.id) == ["New field"])
    #expect(history.differences["Old field"] == .removed)
    #expect(history.differences["Title"] == nil)
    for key in ["Private", "Password"] {
        let previous = try #require(history.fields.first { $0.id == key })
        guard case .changed(let current) = history.differences[key] else {
            Issue.record("Missing change indicator")
            return
        }
        #expect(previous.isConcealed && previous.value == nil)
        #expect(current.isConcealed && current.value == nil)
    }
    try Snapshot.write(
        HistoryView(model: history), name: "History-comparison",
        size: CGSize(width: 720, height: 700), mode: .hostingView)
    history.discard()
    #expect(history.differences.isEmpty && history.addedFields.isEmpty && history.fields.isEmpty)
}

@MainActor
@Test func historyListsVersionsNewestFirstAndRestores() async throws {
    let (t, session, editor, id) = try await openEditable()
    defer { session.lock() }
    let vault = editor.vault
    let start = try vault.entry(id: id).historyCount
    for title in ["Demo Second", "Demo Third"] {
        t.clock.advance(days: 1)
        let model = try #require(EntryEditorModel(editor: editor, entryID: id))
        model.draft.title = title
        #expect(model.save())
    }
    let history = try #require(EntryHistoryModel(editor: editor, entryID: id))
    #expect(history.versions.count == Int(start) + 2)
    // Newest first: the version saved before "Demo Third" is "Demo Second".
    #expect(history.versions.first?.title == "Demo Second")
    #expect(history.versions.dropFirst().first?.title == "test entry")
    #expect(history.selection == history.versions.first?.id)
    guard case .changed(let current) = history.differences["Title"] else {
        Issue.record("Expected a title comparison")
        return
    }
    #expect(current.value == "Demo Third")
    #expect(history.differences["Password"] == nil)

    // Concealed until revealed.
    history.selection = history.versions[1].id
    let password = try #require(history.fields.first { $0.id == "Password" })
    #expect(password.isConcealed && password.value == nil && !password.isSelectable)
    history.reveal("Password")
    #expect(history.fields.first { $0.id == "Password" }?.value == "hunter2")
    history.reveal("Password")
    #expect(history.fields.first { $0.id == "Password" }?.value == nil)

    // Restore the original: the current version goes to history (edits within one second
    // share a version, so the clock moves on first).
    t.clock.advance(days: 1)
    #expect(history.restoreSelected())
    #expect(try vault.entry(id: id).title == "test entry")
    #expect(history.versions.count == Int(start) + 3)
    #expect(history.versions.first?.title == "Demo Third")

    // Delete the newest version.
    #expect(history.deleteSelected())
    #expect(history.versions.count == Int(start) + 2)
    history.discard()
    #expect(history.fields.isEmpty)
}

@MainActor
@Test func standardIconsHaveSymbols() {
    #expect(StandardIcon.symbols.count == EntryEditorModel.maxIconID + 1)
    for name in StandardIcon.symbols {
        #expect(NSImage(systemSymbolName: name, accessibilityDescription: nil) != nil, "\(name)")
    }
}

@MainActor
@Test func importsAreBoundedAtomicAndRespectDiscard() async throws {
    let dir = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
    try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
    defer { try? FileManager.default.removeItem(at: dir) }
    let a = dir.appending(path: "a")
    let b = dir.appending(path: "b")
    for url in [a, b] { try Data([1, 2]).write(to: url) }
    let model = EntryEditorModel(entryID: "test", draft: EntryDraft())
    await #expect(throws: PlatformError.readFailed) {
        try await model.importFiles([a, b], reader: FileReader(maximumSize: 3))
    }
    #expect(model.draft.attachments.isEmpty)
    #expect(model.canSave)
    try await model.importFiles([a])
    try Data([3]).write(to: a)
    await #expect(throws: PlatformError.readFailed) { try await model.importFiles([b, a]) }
    #expect(model.draft.attachments.count == 1)
    #expect(model.draft.attachments.first?.data == Data([1, 2]))
    model.discard()
    await #expect(throws: PlatformError.readFailed) { try await model.importFiles([b]) }
    #expect(model.draft.attachments.isEmpty)
}

@MainActor
@Test func separateEntryWindowsKeepDraftsIndependent() async throws {
    let (test, session, editor, id) = try await openEditable()
    defer { session.lock() }
    let library = try #require(session.library)
    let other = try #require(try EntryActions.duplicate(id, editor: editor))
    let windows = library.entryWindows
    let first = try #require(windows.window(for: id, editor: editor))
    let second = try #require(windows.window(for: other, editor: editor))
    #expect(first.window !== second.window)
    #expect(first.window.tabbingMode == .disallowed)
    #expect(!first.window.isRestorable)
    #expect(first.window.styleMask.contains(.resizable))
    #expect(first.window.contentMinSize.height < 400)
    first.model.draft.title = "Demo A"
    library.select(entry: other)
    second.model.draft.title = "Demo B"
    #expect(windows.window(for: id, editor: editor) === first)
    let controller = AppController(app: test.app)
    first.windowDidBecomeKey(Notification(name: NSWindow.didBecomeKeyNotification))
    #expect(controller.editingSession === session)
    first.save()
    #expect(first.model.isClosed)
    #expect(first.window.contentView == nil)
    #expect(controller.editingSession == nil)
    #expect(second.model.isDirty)
    #expect(try editor.vault.entry(id: id).title == "Demo A")
    #expect(try editor.vault.entry(id: other).title != "Demo B")
    second.save()
    #expect(try editor.vault.entry(id: other).title == "Demo B")
    #expect(try editor.vault.entry(id: id).title == "Demo A")
    #expect(await editor.save())
}

@MainActor
@Test func securityLockDropsAllEntryWindowsAndTheirDrafts() async throws {
    let (_, session, editor, id) = try await openEditable()
    let windows = try #require(session.library?.entryWindows)
    let other = try #require(try EntryActions.duplicate(id, editor: editor))
    let first = try #require(windows.window(for: id, editor: editor))
    let second = try #require(windows.window(for: other, editor: editor))
    first.model.draft.notes = "Draft"
    _ = second.model.addField()
    #expect(!second.model.canSave)
    session.lock()
    for item in [first, second] {
        #expect(item.model.isClosed)
        #expect(item.model.draft == EntryDraft())
        #expect(item.window.contentView == nil)
    }
    #expect(windows.window(for: id, editor: editor) == nil)
}

@MainActor
@Test func oldEntryWindowCannotOverwriteAChangedEntry() async throws {
    let (_, session, editor, id) = try await openEditable()
    defer { session.lock() }
    let windows = try #require(session.library?.entryWindows)
    let first = try #require(windows.window(for: id, editor: editor))
    first.model.draft.title = "Unsaved"
    try editor.apply(.editEntry(entryId: id, changes: [.setField(name: "Title", value: "Newer", protect: nil)]))
    first.save()
    #expect(first.model.entryChanged && first.model.isDirty)
    #expect(first.model.delete() == nil)
    #expect(try editor.vault.entry(id: id).title == "Newer")
    first.window.close()
    let fresh = try #require(windows.window(for: id, editor: editor))
    #expect(fresh !== first)
    #expect(!fresh.model.isDirty && fresh.model.matchesCurrentEntry())
    #expect(fresh.windowShouldClose(fresh.window))
}

/// The star says that an entry is a favorite: its tag is not in the field, and an edit keeps it.
@MainActor
@Test func editorKeepsTheFavoriteTagOutOfTheField() async throws {
    let (_, session, editor, id) = try await openEditable()
    defer { session.lock() }
    let first = try #require(EntryEditorModel(editor: editor, entryID: id))
    first.draft.tagsText = "Favourite, home"
    #expect(first.save())
    let model = try #require(EntryEditorModel(editor: editor, entryID: id))
    #expect(model.draft.tagsText == "home")
    #expect(!model.isDirty)
    model.draft.tagsText = "work"
    #expect(model.save())
    #expect(try editor.vault.entry(id: id).tags == ["work", "Favourite"])
}

@MainActor
@Test func aPasswordInsideAWebAddressSurvivesAnEdit() async throws {
    let (_, session, editor, id) = try await openEditable()
    defer { session.lock() }
    try editor.apply(.editEntry(entryId: id, changes: [
        .setField(name: "URL", value: "https://demo:inner@nas.example/x", protect: nil), // made up; privacy-check: allow
        .setField(name: "KP2A_URL_1", value: "https://demo:inner@two.example/", protect: nil), // made up; privacy-check: allow
    ]))
    let model = try #require(EntryEditorModel(editor: editor, entryID: id))
    #expect(!model.isDirty)
    model.draft.url += "1"
    let field = try #require(model.draft.fields.first { $0.name == "KP2A_URL_1" })
    model.setName("KP2A_URL_2", of: field.id)
    #expect(model.save())
    #expect(try editor.vault.revealString(id: id, field: "URL") == "https://demo:inner@nas.example/x1") // made up; privacy-check: allow
    #expect(try editor.vault.revealString(id: id, field: "KP2A_URL_2") == "https://demo:inner@two.example/") // made up; privacy-check: allow
}

/// The phone passes `close` as a trailing closure; as `cancel` the form would stay open.
@MainActor
@Test func aTrailingClosureClosesTheEditor() async throws {
    let (_, session, editor, id) = try await openEditable()
    defer { session.lock() }
    let model = try #require(EntryEditorModel(editor: editor, entryID: id))
    var closed = false
    let view = EntryEditorView(model: model) { closed = true }
    view.close()
    #expect(closed && view.cancel == nil)
}

@Test func aTagTypedTwiceIsKeptOnce() {
    #expect(EntryDraft(tagsText: "alpha, beta; alpha").tags == ["alpha", "beta"])
}

@MainActor
@Test func anEmptyPasswordIsNotCopied() async throws {
    let (t, session, editor, id) = try await openEditable()
    defer { session.lock() }
    let library = try #require(session.library)
    library.selectedEntryID = id
    #expect(library.detail?.copyPassword() == true)
    #expect(t.clipboard.contents == "hunter2")
    try editor.apply(.editEntry(entryId: id, changes: [.setField(name: "Password", value: "", protect: nil)]))
    #expect(library.detail?.copyPassword() == false)
    #expect(t.clipboard.contents == "hunter2")
    let actions = SessionActions(library: library, editor: editor, ui: SessionUIState())
    #expect(!actions.hasPassword(id))
}

@MainActor
@Test func theCommandsForTheListWaitWhileASheetIsOpen() async throws {
    let (_, session, editor, id) = try await openEditable()
    defer { session.lock() }
    let library = try #require(session.library)
    library.selectedEntryID = id
    let ui = SessionUIState()
    let actions = SessionActions(library: library, editor: editor, ui: ui)
    #expect(actions.canDeleteSelectedEntry && actions.canMerge)
    ui.sheet = .health
    #expect(!actions.canDeleteSelectedEntry && !actions.canMerge)
    ui.sheet = nil
    ui.confirmation = .emptyRecycleBin
    #expect(!actions.canDeleteSelectedEntry && !actions.canMerge)
    ui.confirmation = nil
    #expect(actions.canDeleteSelectedEntry && actions.canMerge)
}

@MainActor
@Test func aNewGroupOpensItsParent() async throws {
    let (_, session, editor, _) = try await openEditable()
    defer { session.lock() }
    let library = try #require(session.library)
    let actions = SessionActions(library: library, editor: editor, ui: SessionUIState())
    let outer = try #require(actions.newGroup())
    library.expandedGroups.remove(outer)
    library.selection = .group(outer)
    #expect(actions.newGroup() != nil)
    #expect(library.expandedGroups.contains(outer))
}
