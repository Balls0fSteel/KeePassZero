// Password health, import and CSV export through the models: each change is saved to a
// temporary copy and read back. The passwords here are made up.

import Foundation
import KPZCore
import KPZPlatform
import SwiftUI
import Testing

@testable import KPZUI

@MainActor
private func opened(_ t: TestApp) async throws -> (DatabaseSession, SessionActions, URL) {
    let dir = FileManager.default.temporaryDirectory
        .appending(path: "KPZUIHealth-\(UUID().uuidString)")
    try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
    let url = dir.appending(path: "db.kdbx")
    try FileManager.default.copyItem(at: fixtureURL(fastFixture), to: url)
    let backups = BackupStore(root: dir.appending(path: "Backups"))
    t.app.services.backupStore = { backups }
    t.app.settings.autoSave = false
    let session = t.app.open(url: url)
    await session.unlock(password: fastPassword, keyFile: nil)
    let library = try #require(session.library)
    let editor = try #require(session.editor)
    return (session, SessionActions(library: library, editor: editor, ui: SessionUIState()), url)
}

private let export = """
    name,url,username,password
    Example Mail,https://mail.example,demo,abc123
    Example Shop,https://shop.example,demo,Tr0ub4dor-violet-Kettle-91
    Example Forum,https://forum.example,demo,Tr0ub4dor-violet-Kettle-91
    """

private func write(_ text: String, beside url: URL, as name: String = "export.csv") throws -> URL {
    let file = url.deletingLastPathComponent().appending(path: name)
    try Data(text.utf8).write(to: file)
    return file
}

@MainActor
@Test func anExportIsSummarizedImportedOnceAndSaved() async throws {
    let t = TestApp()
    let (session, actions, url) = try await opened(t)
    defer {
        session.lock()
        try? FileManager.default.removeItem(at: url.deletingLastPathComponent())
    }
    let editor = try #require(actions.editor)
    let before = actions.library.entriesInUse.count
    let file = try write(export, beside: url)
    let model = ImportModel(editor: editor)
    try Snapshot.write(
        ImportView(model: model), name: "Import-start", size: CGSize(width: 460, height: 380),
        mode: .hostingView)
    await model.read(file)
    guard case .ready(let summary) = model.step else { Issue.record("not read"); return }
    #expect(summary.entries == 3 && summary.format == .csv && model.newEntries == 3)
    #expect(!editor.hasUnsavedChanges)
    try Snapshot.write(
        ImportView(model: model), name: "Import-summary", size: CGSize(width: 460, height: 380),
        mode: .hostingView)
    #expect(await model.importEntries())
    #expect(model.step == .done(3))
    try Snapshot.write(
        ImportView(model: model), name: "Import-done", size: CGSize(width: 460, height: 380),
        mode: .hostingView)
    #expect(editor.hasUnsavedChanges)
    #expect(await waitFor { actions.library.entriesInUse.count == before + 3 ? true : nil } == true)
    #expect(actions.library.groups.first?.children?.contains { $0.name == "Imported" } == true)
    #expect(await editor.save())
    let copy = try Vault.open(
        bytes: Data(contentsOf: url), credentials: .password(fastPassword), cancel: nil)
    defer { copy.lock() }
    #expect(try copy.entries(matching: "Example Shop").count == 1)

    // The same file again has nothing new, and says so.
    let again = ImportModel(editor: editor)
    await again.read(file)
    #expect(!again.canImport)
    #expect(await again.importEntries() == false)
    #expect(!editor.hasUnsavedChanges)
    // One undo step takes everything out.
    actions.undo()
    #expect(await waitFor { actions.library.entriesInUse.count == before ? true : nil } == true)
}

@MainActor
@Test func filesThatCannotBeImportedSayWhy() async throws {
    let t = TestApp()
    let (session, actions, url) = try await opened(t)
    defer {
        session.lock()
        try? FileManager.default.removeItem(at: url.deletingLastPathComponent())
    }
    let model = ImportModel(editor: try #require(actions.editor))
    for (text, problem) in [
        ("just some words", ImportModel.Problem.notRecognized),
        ("name,url,username,password\n", .empty),
        (#"{"encrypted": true, "items": []}"#, .encrypted),
    ] {
        await model.read(try write(text, beside: url))
        #expect(model.problem == problem)
        #expect(model.step == .choose && !model.canImport)
    }
    await model.read(url.deletingLastPathComponent().appending(path: "missing.csv"))
    #expect(model.problem == .unreadable)
    // A sparse file over the limit is refused by its size.
    let large = try write("", beside: url, as: "large.csv")
    let handle = try FileHandle(forWritingTo: large)
    try handle.truncate(atOffset: UInt64(ImportModel.maximumSize) + 1)
    try handle.close()
    await model.read(large)
    #expect(model.problem == .tooLarge)
}

@MainActor
@Test func healthListsProblemsAndAnEntryCanBeLeftOut() async throws {
    let t = TestApp()
    let (session, actions, url) = try await opened(t)
    defer {
        session.lock()
        try? FileManager.default.removeItem(at: url.deletingLastPathComponent())
    }
    let editor = try #require(actions.editor)
    let importing = ImportModel(editor: editor)
    await importing.read(try write(export, beside: url))
    #expect(await importing.importEntries())
    let model = HealthModel(editor: editor)
    #expect(!model.isFine)
    await model.refresh()
    #expect(model.reused.contains { Set($0.map { $0.entry.title }) == ["Example Forum", "Example Shop"] })
    let weak = try #require(model.weak.first { $0.entry.title == "Example Mail" })
    try Snapshot.write(
        HealthSheetContent(model: model, close: {}, openEntry: { _ in }), name: "Password-health",
        size: CGSize(width: 520, height: 620), mode: .hostingView)
    try Snapshot.write(
        HealthSheetContent(model: model, close: {}, openEntry: { _ in }),
        name: "Password-health-dark", size: CGSize(width: 520, height: 620), colorScheme: .dark,
        mode: .hostingView)

    await model.setChecked(false, entry: weak.entry.id)
    #expect(!model.weak.contains { $0.entry.id == weak.entry.id })
    #expect(model.excluded.map(\.id) == [weak.entry.id])
    #expect(await editor.save())
    let copy = try Vault.open(
        bytes: Data(contentsOf: url), credentials: .password(fastPassword), cancel: nil)
    defer { copy.lock() }
    #expect(try copy.health(nowUnix: t.clock.now.unixSeconds).excluded.map(\.id) == [weak.entry.id])
    await model.setChecked(true, entry: weak.entry.id)
    #expect(model.excluded.isEmpty)

    // From the report to the entry, whatever the list and the search showed.
    actions.library.searchText = "nothing has this"
    actions.library.reveal(entry: weak.entry.id)
    #expect(await waitFor { actions.library.selectedEntryID == weak.entry.id ? true : nil } == true)
}

@MainActor
@Test func theCSVExportIsPrivateAndAFailureLeavesNothing() async throws {
    let t = TestApp()
    let (session, actions, url) = try await opened(t)
    let folder = url.deletingLastPathComponent()
    defer {
        session.lock()
        try? FileManager.default.removeItem(at: folder)
    }
    // Replacing a file others may read must not leave the passwords readable.
    let target = try write("old", beside: url, as: "Passwords.csv")
    try FileManager.default.setAttributes([.posixPermissions: 0o644], ofItemAtPath: target.path)
    await actions.exportCSV(to: target)
    #expect(!actions.ui.exportFailed)
    let mode = try FileManager.default.attributesOfItem(atPath: target.path)[.posixPermissions]
    #expect(mode as? Int == 0o600)
    #expect(try ImportFile.read(bytes: Data(contentsOf: target)) as ImportFile? != nil)
    #expect(actions.editor?.hasUnsavedChanges == false)

    let missing = folder.appending(path: "no-such-folder/Passwords.csv")
    await actions.exportCSV(to: missing)
    #expect(actions.ui.exportFailed)
    #expect(!FileManager.default.fileExists(atPath: missing.path))
}

@MainActor
@Test func duplicatingFromTheListSelectsTheCopy() async throws {
    let t = TestApp()
    let (session, actions, url) = try await opened(t)
    defer {
        session.lock()
        try? FileManager.default.removeItem(at: url.deletingLastPathComponent())
    }
    let first = try #require(actions.library.visibleEntries.first)
    let copy = try #require(actions.duplicateEntry(first.id))
    #expect(copy != first.id)
    #expect(await waitFor { actions.library.selectedEntryID == copy ? true : nil } == true)
}

@MainActor
@Test func moveToOffersOnlyPlacesThatWork() async throws {
    let t = TestApp()
    let (session, actions, url) = try await opened(t)
    defer {
        session.lock()
        try? FileManager.default.removeItem(at: url.deletingLastPathComponent())
    }
    let editor = try #require(actions.editor)
    let root = try #require(actions.rootGroupID)
    let outer = try #require(try editor.apply(.addGroup(parentId: root, name: "Work")).createdId)
    let inner = try #require(try editor.apply(.addGroup(parentId: outer, name: "Projects")).createdId)
    #expect(await waitFor { GroupNode.find(inner, in: actions.library.groups) } != nil)
    let entry = try #require(actions.library.entriesInUse.first)
    #expect(!actions.canMove(.entry(entry.id), to: entry.groupID))
    #expect(!actions.canMove(.group(outer), to: inner))
    #expect(!actions.canMove(.group(outer), to: root))
    #expect(!actions.canMove(.group(root), to: outer))
    try Snapshot.write(
        MoveView(actions: actions, item: .group(inner)), name: "Move-to",
        size: CGSize(width: 380, height: 440), mode: .hostingView)
    #expect(actions.move(.entry(entry.id), to: inner))
    #expect(try editor.vault.entry(id: entry.id).groupId == inner)
    #expect(actions.move(.group(inner), to: root))
    #expect(await waitFor { GroupNode.parent(of: inner, in: actions.library.groups) == root ? true : nil } == true)
    #expect(!actions.ui.actionFailed)
}

@MainActor
@Test func favoritesAreATagThatLeavesTheOtherTagsAlone() async throws {
    let t = TestApp()
    let (session, actions, url) = try await opened(t)
    defer {
        session.lock()
        try? FileManager.default.removeItem(at: url.deletingLastPathComponent())
    }
    let editor = try #require(actions.editor)
    let library = actions.library
    let id = try #require(library.entriesInUse.first).id
    try editor.apply(.editEntry(entryId: id, changes: [.setTags(tags: "bank;Shared")]))
    #expect(!actions.isFavorite(id))
    #expect(actions.toggleFavorite(id))
    #expect(Set(try editor.vault.entry(id: id).tags) == ["bank", "Shared", "Favorite"])
    library.selection = .smart(.favorites)
    #expect(await waitFor { library.visibleEntries.map(\.id) == [id] ? true : nil } == true)
    #expect(actions.toggleFavorite(id))
    #expect(Set(try editor.vault.entry(id: id).tags) == ["bank", "Shared"])
    #expect(await waitFor { library.visibleEntries.isEmpty ? true : nil } == true)
    // Other spellings count and go away together.
    try editor.apply(.editEntry(entryId: id, changes: [.setTags(tags: "favourite;Favorites")]))
    #expect(actions.isFavorite(id))
    #expect(actions.toggleFavorite(id))
    #expect(try editor.vault.entry(id: id).tags.isEmpty)
}

@MainActor
@Test func aNewEntryStartsWithTheDefaultUserName() async throws {
    let t = TestApp()
    let (session, actions, url) = try await opened(t)
    defer {
        session.lock()
        try? FileManager.default.removeItem(at: url.deletingLastPathComponent())
    }
    let editor = try #require(actions.editor)
    let root = try #require(actions.rootGroupID)
    let form = try DatabaseSettingsModel(editor: editor)
    form.defaultUserName = "robin"
    try editor.apply(.setDatabaseSettings(settings: form.databaseSettings))
    // The Mac's new entry.
    let id = try #require(actions.newEntry())
    #expect(try editor.vault.entry(id: id).userName == "robin")
    // The phone's draft: untouched it is nothing to save.
    let draft = EntryEditorModel(editor: editor, newIn: root)
    #expect(draft.draft.userName == "robin")
    #expect(!draft.isDirty)
    #expect(!draft.save())
    draft.draft.title = "Library"
    #expect(draft.save())
    let made = try #require(draft.createdID)
    #expect(try editor.vault.entry(id: made).userName == "robin")
}
