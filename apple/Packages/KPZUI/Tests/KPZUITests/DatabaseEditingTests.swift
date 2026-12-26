// Groups, entries, the recycle bin, database settings, a new master key and a new database
// (M5): each goes through the models, is saved to a temporary copy and read back.

import Foundation
import KPZCore
import KPZPlatform
import Testing

@testable import KPZUI

/// A copy of `fixture` in a fresh folder, and a backup store beside it.
private func scratchCopy(_ fixture: String = fastFixture) throws -> (url: URL, backups: BackupStore) {
    let dir = FileManager.default.temporaryDirectory
        .appending(path: "KPZUIEdit-\(UUID().uuidString)")
    try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
    let url = dir.appending(path: "db.kdbx")
    try FileManager.default.copyItem(at: fixtureURL(fixture), to: url)
    return (url, BackupStore(root: dir.appending(path: "Backups")))
}

/// An unlocked session over a copy, with its actions (auto-save off).
@MainActor
private func editing(_ t: TestApp, fixture: String = fastFixture) async throws
    -> (session: DatabaseSession, actions: SessionActions, url: URL)
{
    let (url, backups) = try scratchCopy(fixture)
    t.app.services.backupStore = { backups }
    t.app.settings.autoSave = false
    let session = t.app.open(url: url)
    session.unlockForm.password = fastPassword
    await session.unlock()
    #expect(session.state == .unlocked)
    let library = try #require(session.library)
    let editor = try #require(session.editor)
    return (session, SessionActions(library: library, editor: editor, ui: SessionUIState()), url)
}

private func reopen(_ url: URL, password: String = fastPassword) throws -> Vault {
    try Vault.open(bytes: Data(contentsOf: url), credentials: .password(password), cancel: nil)
}

@MainActor
@Test func existingCustomIconSurvivesSavingAndCanBeReplaced() async throws {
    let t = TestApp()
    let (session, actions, url) = try await editing(t, fixture: "k41_aeskdf100_aes_pw_customdata.kdbx")
    defer {
        session.lock()
        try? FileManager.default.removeItem(at: url.deletingLastPathComponent())
    }
    let editor = try #require(session.editor)
    let id = try #require(actions.library.visibleEntries.first).id
    let model = try #require(EntryEditorModel(editor: editor, entryID: id))
    let icon = try #require(model.customIcons.first)
    #expect(model.customIconData(icon.id) != nil)
    model.setCustomIcon(icon.id)
    #expect(model.draft.customIconID == icon.id)
    try Snapshot.write(
        IconPicker(model: model, done: {}), name: "Custom-icon-picker",
        size: CGSize(width: 360, height: 380), mode: .hostingView)
    #expect(model.save())
    #expect(model.customIcons.isEmpty)
    #expect(await editor.save())
    let copy = try reopen(url)
    defer { copy.lock() }
    #expect(try copy.entry(id: id).customIconId == icon.id)
    let again = try #require(EntryEditorModel(editor: editor, entryID: id))
    again.setIcon(12)
    #expect(again.save())
    #expect(try editor.vault.entry(id: id).customIconId == nil)
    #expect(try editor.vault.customIcons().contains { $0.id == icon.id })
}

@MainActor
@Test func aNewGroupIsRenamedAndTakesAnEntry() async throws {
    let t = TestApp()
    let (session, actions, url) = try await editing(t)
    let library = actions.library
    let entry = try #require(library.visibleEntries.first).id

    let id = try #require(actions.newGroup())
    #expect(actions.ui.renamingGroupID == id)
    #expect(library.selection == .group(id))
    #expect(await waitFor { GroupNode.find(id, in: library.groups) } != nil)
    #expect(actions.renameGroup(id, to: "  Demo Group "))
    #expect(actions.ui.renamingGroupID == nil)
    #expect(!actions.renameGroup(id, to: "   "))  // an empty name changes nothing
    #expect(actions.moveEntry(entry, to: id))
    #expect(await waitFor { GroupNode.find(id, in: library.groups)?.name == "Demo Group" ? true : nil } == true)
    #expect(await waitFor { library.visibleEntries.first { $0.id == entry } } != nil)  // shown in the group

    // The root cannot move or be deleted; a group cannot go into itself.
    let root = try #require(actions.rootGroupID)
    #expect(!actions.canDeleteGroup(root))
    #expect(!actions.canMoveGroup(root, to: id))
    #expect(!actions.canMoveGroup(id, to: id))

    let editor = try #require(session.editor)
    #expect(await editor.save())
    let vault = try reopen(url)
    defer { vault.lock() }
    let group = try #require(try vault.groups().first { $0.name == "Demo Group" })
    #expect(try vault.entry(id: entry).groupId == group.id)
    session.lock()
}

@MainActor
@Test func aGroupMovesIntoAnotherButNotIntoItsOwnChild() async throws {
    let t = TestApp()
    let (session, actions, _) = try await editing(t)
    let library = actions.library
    let outer = try #require(actions.newGroup())
    let inner = try #require(actions.newGroup())  // inside `outer`: it is selected
    #expect(await waitFor { GroupNode.find(inner, in: library.groups) } != nil)
    #expect(GroupNode.find(outer, in: library.groups)?.allIDs.contains(inner) == true)
    #expect(!actions.canMoveGroup(outer, to: inner))
    let root = try #require(actions.rootGroupID)
    #expect(actions.moveGroup(inner, to: root))
    #expect(await waitFor { library.groups.first?.children?.contains { $0.id == inner } == true ? true : nil } == true)
    session.lock()
}

@MainActor
@Test func aNewEntryIsAddedWhenItIsSavedAndDeleteGoesToTheBinThenAway() async throws {
    let t = TestApp()
    let (session, actions, url) = try await editing(t)
    let library = actions.library
    library.selection = .smart(.oneTimeCodes)  // a list the new entry would not be in
    let editor = try #require(session.editor)
    let root = try #require(actions.rootGroupID)
    actions.newEntry()
    #expect(library.newEntryGroupID == root)
    let before = try editor.vault.entries(matching: "", options: SearchOptions(hasOtp: false)).count
    var made: [String] = []
    let windows = library.entryWindows
    // Cancelled: nothing stays behind.
    let cancelled = try #require(windows.newEntry(in: root, editor: editor) { id, _ in made.append(id) })
    #expect(cancelled.model.isNew && !cancelled.model.canSave)
    // Asked for again: the same empty window. A filled one gets company.
    #expect(windows.newEntry(in: root, editor: editor) { id, _ in made.append(id) } === cancelled)
    cancelled.model.draft.title = "Not Kept"
    let window = try #require(windows.newEntry(in: root, editor: editor) { id, _ in made.append(id) })
    #expect(window !== cancelled && windows.unsaved.count == 1)
    cancelled.window.close()
    #expect(made.isEmpty)
    #expect(try editor.vault.entries(matching: "", options: SearchOptions(hasOtp: false)).count == before)
    window.model.draft.title = "Made"
    #expect(window.save())
    let id = try #require(made.first)
    actions.showNewEntry(id, in: root)
    #expect(library.selection == .group(root))
    #expect(await waitFor { library.selectedEntryID == id ? true : nil } == true)
    #expect(library.entryToShow == id)

    actions.deleteSelectedEntry()
    if let pending = actions.ui.confirmation {
        // A database without a recycle bin asks first.
        #expect(pending == .deleteEntry(id: id, title: "Made"))
        actions.confirm(pending)
    }
    #expect(library.editingEntryID == nil)
    library.selection = .smart(.recycleBin)
    if (try editor.vault.info().recycleBinEnabled) {
        #expect(await waitFor { library.visibleEntries.contains { $0.id == id } ? true : nil } == true)
        #expect(actions.hasRecycleBin)
        actions.requestEmptyRecycleBin()
        #expect(actions.ui.confirmation == .emptyRecycleBin)
        actions.confirm(.emptyRecycleBin)
        #expect(await waitFor { library.visibleEntries.isEmpty ? true : nil } == true)
    }
    #expect(await editor.save())
    let vault = try reopen(url)
    defer { vault.lock() }
    #expect(try vault.info().entriesInRecycleBin == 0)
    #expect(try !vault.entries(matching: "", options: SearchOptions(includeRecycleBin: true)).contains { $0.id == id })
    session.lock()
}

@MainActor
@Test func deletingASelectedGroupMovesTheSelectionAndUndoBringsItBack() async throws {
    let t = TestApp()
    let (session, actions, _) = try await editing(t)
    let library = actions.library
    let id = try #require(actions.newGroup())
    #expect(await waitFor { GroupNode.find(id, in: library.groups) } != nil)
    actions.requestDeleteGroup(id)
    guard case .deleteGroup(id, _, _) = actions.ui.confirmation else {
        Issue.record("no confirmation")
        return
    }
    actions.confirm(try #require(actions.ui.confirmation))
    #expect(library.selection == .smart(.allEntries))
    #expect(await waitFor { GroupNode.find(id, in: library.groups) == nil ? true : nil } == true)
    #expect(actions.canUndo)
    actions.undo()
    #expect(await waitFor { GroupNode.find(id, in: library.groups) } != nil)
    session.lock()
}

@MainActor
@Test func databaseSettingsSurviveASaveAndReopen() async throws {
    let t = TestApp()
    let (session, actions, url) = try await editing(t)
    let editor = try #require(actions.editor)
    let model = try DatabaseSettingsModel(editor: editor)
    #expect(!model.hasChanges)
    model.name = "Demo Settings"
    model.descriptionText = "Demo description"
    model.defaultUserName = "demo-user"
    model.recycleBinEnabled = false
    model.limitHistoryItems = true
    model.historyMaxItems = 5
    model.limitHistorySize = true
    model.historyMaxSizeMiB = 2
    model.kdf = .aesKdf
    model.aesRounds = 1_000
    model.cipher = .chaCha20
    #expect(model.hasChanges)
    #expect(await model.apply())
    #expect(!model.failed)

    let vault = try reopen(url)
    defer { vault.lock() }
    let settings = try vault.databaseSettings()
    #expect(settings.name == "Demo Settings")
    #expect(settings.description == "Demo description")
    #expect(settings.defaultUserName == "demo-user")
    #expect(!settings.recycleBinEnabled)
    #expect(settings.historyMaxItems == 5)
    #expect(settings.historyMaxSize == 2 << 20)
    let info = try vault.info()
    #expect(info.kdf == .aesKdf(rounds: 1_000))
    #expect(info.cipher == .chaCha20)

    // A fresh form over the saved database starts from these values.
    let again = try DatabaseSettingsModel(editor: editor)
    #expect(again.name == "Demo Settings")
    #expect(again.kdf == .aesKdf && again.aesRounds == 1_000)
    #expect(!again.hasChanges)
    session.lock()
}

@MainActor
@Test func aNewMasterKeyIsTheOnlyOneThatOpensTheFile() async throws {
    let t = TestApp()
    let (session, actions, url) = try await editing(t)
    let model = ChangeMasterKeyModel(editor: actions.editor)
    model.form.password = "demo-new-key"
    model.form.confirmation = "demo-new-ke"
    #expect(!model.form.isComplete)
    #expect(model.form.showsMismatch)
    #expect(model.form.strength != nil)
    model.form.confirmation = "demo-new-key"
    #expect(model.form.isComplete)
    #expect(await model.apply())
    #expect(model.form.password.isEmpty && model.form.confirmation.isEmpty)

    #expect(throws: VaultError.self) { try reopen(url) }
    let vault = try reopen(url, password: "demo-new-key")
    vault.lock()
    session.lock()
}

@MainActor
@Test func aNewDatabaseIsWrittenAndOpensUnlocked() async throws {
    let t = TestApp()
    let dir = FileManager.default.temporaryDirectory
        .appending(path: "KPZUICreate-\(UUID().uuidString)")
    try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
    t.app.services.backupStore = { BackupStore(root: dir.appending(path: "Backups")) }
    let url = dir.appending(path: "new.kdbx")
    let session = try await t.app.createDatabase(
        at: url, name: "Demo New", password: "demo-create", keyFile: nil,
        kdf: .aesKdf(rounds: 1_000))
    #expect(session.state == .unlocked)
    #expect(t.app.sessions.contains { $0 === session })
    #expect(session.editor?.hasUnsavedChanges == false)

    let vault = try reopen(url, password: "demo-create")
    #expect(try vault.databaseSettings().name == "Demo New")
    let info = try vault.info()
    #expect(info.versionMajor == 4 && info.versionMinor == 1)
    vault.lock()

    // An existing file is never replaced.
    await #expect(throws: AppModel.CreateError.self) {
        _ = try await t.app.createDatabase(
            at: url, name: "Other", password: "demo-other", keyFile: nil,
            kdf: .aesKdf(rounds: 1_000))
    }
    session.lock()
}

@MainActor
@Test func theNewDatabaseFormNeedsANameAndMatchingPasswords() {
    let model = NewDatabaseModel()
    #expect(!model.isComplete)
    model.name = "Demo"
    #expect(!model.isComplete)  // no password, no key file
    model.form.password = "demo-pass"
    #expect(!model.isComplete)  // not repeated
    model.form.confirmation = "demo-pass"
    #expect(model.isComplete)
    model.form.password = ""
    model.form.confirmation = ""
    model.form.keyFileURL = URL(filePath: "/demo/demo.keyx")
    #expect(model.isComplete)  // a key file alone
}

@MainActor
@Test func dragReferencesStayInTheOriginalUnlock() {
    let rows = [EntryRow(id: "same", title: "Test")]
    let source = LibraryModel(entries: rows)
    let copy = LibraryModel(entries: rows)
    for reference in [ItemReference.entry("same"), .group("same")] {
        let data = reference.payload(scope: source.dragScope)
        #expect(ItemReference(payload: data, scope: source.dragScope) == reference)
        #expect(ItemReference(payload: data, scope: copy.dragScope) == nil)
        source.discard()
        #expect(ItemReference(payload: data, scope: source.dragScope) == nil)
    }
}

@Test func dragReferencesRoundTrip() {
    #expect(ItemReference(string: ItemReference.entry("abc").string) == .entry("abc"))
    #expect(ItemReference(string: ItemReference.group("0f").string) == .group("0f"))
    #expect(ItemReference(string: "entry:") == nil)
    #expect(ItemReference(string: "other:1") == nil)
    #expect(ItemReference(string: "plain text") == nil)
}

@MainActor
@Test func undoAndDeleteRouteToTextWhileItIsEdited() {
    #expect(CommandRouting.undoRoute(textEditing: true, databaseCan: true) == .text)
    #expect(CommandRouting.undoRoute(textEditing: false, databaseCan: true) == .vault)
    #expect(CommandRouting.undoRoute(textEditing: false, databaseCan: false) == .system)
    #expect(CommandRouting.deleteRoute(textEditing: true) == .text)
    #expect(CommandRouting.deleteRoute(textEditing: false) == .entry)
}

@MainActor
@Test func aNewEntryOutlivesItsGroupAndIsOneUndo() async throws {
    let t = TestApp()
    let (session, actions, _) = try await editing(t)
    let library = actions.library
    let editor = try #require(session.editor)
    let root = try #require(actions.rootGroupID)
    let form = try DatabaseSettingsModel(editor: editor)
    form.recycleBinEnabled = true
    try editor.apply(.setDatabaseSettings(settings: form.databaseSettings))
    let group = try #require(actions.newGroup())
    var made: (id: String, group: String)?
    let window = try #require(
        library.entryWindows.newEntry(in: group, editor: editor) { made = ($0, $1) })
    window.model.draft.title = "Late"
    // The names that look secret start protected here as in any entry.
    let field = window.model.addField()
    window.model.setName("password", of: field)
    #expect(window.model.draft.fields[0].isProtected)
    // Deleted meanwhile: into the bin, where nobody would look for the new entry.
    try editor.apply(.deleteGroup(groupId: group))
    let before = try editor.vault.entries(matching: "", options: SearchOptions(hasOtp: false)).count
    #expect(window.save())
    let entry = try #require(made)
    #expect(entry.group == root)
    #expect(try !editor.vault.entry(id: entry.id).inRecycleBin)
    // One Undo takes the whole entry back, not only its text.
    try editor.undo()
    #expect(try editor.vault.entries(matching: "", options: SearchOptions(hasOtp: false)).count == before)
    #expect((try? editor.vault.entry(id: entry.id)) == nil)
    try editor.redo()
    #expect(try editor.vault.entry(id: entry.id).title == "Late")
    session.lock()
}
