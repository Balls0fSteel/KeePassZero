// What the entry page shows beside the fields (attachments, expiry, dates, icon), restoring
// from the recycle bin, new key files and merging another copy.

import Foundation
import KPZCore
import KPZPlatform
import SwiftUI
import Testing

@testable import KPZUI

/// An unlocked session over a copy of `fixture` in a fresh folder (auto-save off).
@MainActor
private func opened(_ t: TestApp, _ fixture: String = fastFixture) async throws
    -> (session: DatabaseSession, actions: SessionActions, url: URL)
{
    let url = try scratch().appending(path: "db.kdbx")
    try FileManager.default.copyItem(at: fixtureURL(fixture), to: url)
    let backups = BackupStore(root: url.deletingLastPathComponent().appending(path: "Backups"))
    t.app.services.backupStore = { backups }
    t.app.settings.autoSave = false
    let session = t.app.open(url: url)
    await session.unlock(password: fastPassword, keyFile: nil)
    let library = try #require(session.library)
    let editor = try #require(session.editor)
    return (session, SessionActions(library: library, editor: editor, ui: SessionUIState()), url)
}

private func scratch() throws -> URL {
    let dir = FileManager.default.temporaryDirectory.appending(path: "KPZUIPage-\(UUID().uuidString)")
    try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
    return dir
}

@MainActor
@Test func theEntryPageShowsAttachmentsExpiryAndDates() async throws {
    let t = TestApp()
    let (session, actions, _) = try await opened(t)
    let library = actions.library
    let editor = try #require(actions.editor)
    let id = try #require(library.visibleEntries.first).id
    library.selectedEntryID = id
    #expect(library.detail?.attachments.isEmpty == true && library.detail?.expires == nil)
    #expect(library.detail?.isExpired == false && library.detail?.created != nil)

    let now = t.clock.now
    try editor.apply(.editEntry(entryId: id, changes: [
        .setAttachment(name: "demo.bin", data: Data([1, 2, 3]), protected: false),
        .setExpiry(expiresAt: now.addingTimeInterval(60).unixSeconds),
        .setIcon(iconId: 37, customIconId: nil),
    ]))
    let detail = try #require(
        await waitFor { library.detail.flatMap { $0.attachments.isEmpty ? nil : $0 } })
    #expect(detail.attachments.map(\.name) == ["demo.bin"] && detail.attachments.first?.size == 3)
    #expect(detail.attachmentData("demo.bin") == Data([1, 2, 3]))
    #expect(detail.attachmentData("other.bin") == nil)
    #expect(detail.expires != nil && !detail.isExpired)
    #expect(detail.iconID == 37 && library.visibleEntries.first?.iconID == 37)
    t.clock.advance(days: 1)
    library.selectedEntryID = nil
    library.selectedEntryID = id
    #expect(library.detail?.isExpired == true)

    // A page kept by a view after the lock has nothing any more.
    let kept = try #require(library.detail)
    session.lock()
    #expect(kept.attachments.isEmpty && kept.attachmentData("demo.bin") == nil)
    #expect(kept.expires == nil && kept.created == nil && kept.modified == nil)
}

@MainActor
@Test func theListShowsIconsOfTheDatabase() async throws {
    let t = TestApp()
    let (session, actions, _) = try await opened(t, "k41_aeskdf100_aes_pw_customdata.kdbx")
    let editor = try #require(actions.editor)
    let library = actions.library
    let icon = try #require(try editor.vault.customIcons().first).id
    let id = try #require(library.visibleEntries.first).id
    try editor.apply(.editEntry(entryId: id, changes: [.setIcon(iconId: nil, customIconId: icon)]))
    #expect(await waitFor { library.visibleEntries.first { $0.id == id && $0.customIconID == icon } } != nil)
    let images = library.iconImages
    #expect(images.loaded(icon) == nil)
    #expect(await images.image(icon) != nil)
    #expect(images.loaded(icon) != nil)
    #expect(CustomIconImages.thumbnail(Data("not an image".utf8)) == nil)
    session.lock()
    #expect(images.loaded(icon) == nil)
    #expect(await images.image(icon) == nil)
}

@MainActor
@Test func anEntryInTheRecycleBinCanBeRestored() async throws {
    let t = TestApp()
    let (session, actions, _) = try await opened(t)
    let library = actions.library
    let entry = try #require(library.visibleEntries.first)
    #expect(!actions.isInRecycleBin(entry.id))
    library.selectedEntryID = entry.id
    #expect(actions.deleteEntry(entry.id))
    #expect(actions.isInRecycleBin(entry.id))
    library.selection = .smart(.recycleBin)
    #expect(await waitFor { library.visibleEntries.first }?.id == entry.id)
    library.selectedEntryID = entry.id
    #expect(library.detail?.inRecycleBin == true)

    #expect(actions.move(.entry(entry.id), to: entry.groupID))
    #expect(!actions.isInRecycleBin(entry.id))
    #expect(await waitFor { library.visibleEntries.isEmpty ? true : nil } == true)
    #expect(library.selectedEntryID == nil)
    library.selection = .group(entry.groupID)
    #expect(library.visibleEntries.contains { $0.id == entry.id })
    session.lock()
    #expect(!actions.isInRecycleBin(entry.id))
}

@MainActor
@Test func aNewKeyFileIsReadBackAndNeverReplacesAFile() async throws {
    let t = TestApp()
    let dir = try scratch()
    t.app.services.backupStore = { BackupStore(root: dir.appending(path: "Backups")) }
    let form = CredentialsForm()
    let taken = dir.appending(path: "taken.keyx")
    try Data("made up".utf8).write(to: taken)
    #expect(await form.createKeyFile(at: taken) == .exists)
    #expect(try Data(contentsOf: taken) == Data("made up".utf8))
    #expect(await form.createKeyFile(at: dir.appending(path: "none/new.keyx")) == .notSaved)
    #expect(form.keyFileURL == nil && !form.isComplete)

    let url = dir.appending(path: "new.keyx")
    #expect(await form.createKeyFile(at: url) == nil)
    #expect(form.keyFileURL == url && form.newKeyFileURL == url && form.isComplete)
    let mode = try FileManager.default.attributesOfItem(atPath: url.path)[.posixPermissions] as? Int
    #expect(mode == 0o600)
    form.keyFileURL = taken
    #expect(form.newKeyFileURL == nil)

    // As on the iPhone, where the system saves the file: another content is not used.
    let other = CredentialsForm()
    #expect(await other.useNewKeyFile(taken, holding: Data("expected".utf8)) == .notSaved)
    #expect(await other.useNewKeyFile(dir.appending(path: "gone.keyx"), holding: Data()) == .notSaved)
    #expect(other.keyFileURL == nil)

    // The file is the key of a new database, and needed to open it.
    let session = try await t.app.createDatabase(
        at: dir.appending(path: "db.kdbx"), name: "N", password: "", keyFile: url,
        kdf: .aesKdf(rounds: 1000))
    #expect(session.state == .unlocked)

    // And of a changed master key.
    let model = ChangeMasterKeyModel(editor: session.editor)
    let second = dir.appending(path: "second.keyx")
    #expect(await model.form.createKeyFile(at: second) == nil)
    #expect(try Data(contentsOf: second) != Data(contentsOf: url))
    #expect(await model.apply())
    #expect(model.form.newKeyFileURL == nil)
    session.lock()
    await session.unlock(password: "", keyFile: url)
    #expect(session.state != .unlocked)
    await session.unlock(password: "", keyFile: second)
    #expect(session.state == .unlocked)
    session.lock()
}

@MainActor
@Test func anotherCopyIsMergedAndSavedLikeAnEdit() async throws {
    let t = TestApp()
    let (session, actions, url) = try await opened(t)
    let editor = try #require(actions.editor)
    let group = try #require(actions.rootGroupID)
    // Another copy with one entry more.
    let copyURL = url.deletingLastPathComponent().appending(path: "copy.kdbx")
    let copy = try Vault.open(
        bytes: Data(contentsOf: url), credentials: .password(fastPassword), cancel: nil)
    let added = try #require(
        try copy.apply(.newEntry(groupId: group), now: t.clock.now).createdId)
    let copyBytes = try copy.save(options: SaveOptions(allowUpgrade: true), cancel: nil)
    try copyBytes.write(to: copyURL)
    copy.lock()

    try editor.apply(.addGroup(parentId: group, name: "Demo"))
    #expect(actions.canUndo && actions.canMerge)
    #expect(await editor.save())
    await actions.mergeFile(copyURL)
    #expect(actions.ui.mergeResult == nil)
    #expect(editor.lastMerge?.entriesAdded == 1 && editor.hasUnsavedChanges)
    #expect(editor.lastMergeSummary?.contains("1") == true && !actions.ui.isMerging && actions.canMerge)
    #expect(!actions.canUndo, "a merge ends undo, as the question before it says")
    #expect(await waitFor { actions.library.visibleEntries.first { $0.id == added } } != nil)
    #expect(await editor.save())
    let saved = try Vault.open(
        bytes: Data(contentsOf: url), credentials: .password(fastPassword), cancel: nil)
    #expect((try? saved.entry(id: added)) != nil)
    #expect(try saved.groups().contains { $0.name == "Demo" })
    saved.lock()
    #expect(try Data(contentsOf: copyURL) == copyBytes)

    await actions.mergeFile(copyURL)
    #expect(actions.ui.mergeResult == .nothingNew && !editor.hasUnsavedChanges)

    // Another database, another key, no database: refused, nothing changed.
    let other = url.deletingLastPathComponent().appending(path: "other.kdbx")
    let stranger = try Vault.create(
        settings: NewVaultSettings(name: "N", kdf: .aesKdf(rounds: 1000)),
        credentials: .password(fastPassword), now: t.clock.now)
    try stranger.save(options: SaveOptions(), cancel: nil).write(to: other)
    let noDatabase = url.deletingLastPathComponent().appending(path: "text.kdbx")
    try Data("made up".utf8).write(to: noDatabase)
    for file in [other, fixtureURL(otpFixture), noDatabase] {
        actions.ui.mergeResult = nil
        let revision = try editor.vault.revision()
        await actions.mergeFile(file)
        #expect(actions.ui.mergeResult == .failed)
        #expect(try editor.vault.revision() == revision && !editor.hasUnsavedChanges)
    }
    session.lock()
    actions.ui.mergeResult = nil
    await actions.mergeFile(copyURL)
    #expect(actions.ui.mergeResult == .failed)
}

@MainActor
@Test(arguments: [false, true]) func aLockDuringAMergeSaysSoAfterTheNextUnlock(unsaved: Bool) async throws {
    let t = TestApp()
    let (session, actions, url) = try await opened(t)
    let editor = try #require(actions.editor)
    let group = try #require(actions.rootGroupID)
    let copyURL = url.deletingLastPathComponent().appending(path: "copy.kdbx")
    let copy = try Vault.open(
        bytes: Data(contentsOf: url), credentials: .password(fastPassword), cancel: nil)
    let added = try #require(try copy.apply(.newEntry(groupId: group), now: t.clock.now).createdId)
    try copy.save(options: SaveOptions(allowUpgrade: true), cancel: nil).write(to: copyURL)
    copy.lock()
    if unsaved { try editor.apply(.addGroup(parentId: group, name: "Demo")) }

    // A file that is slow to come does not hold the lock up.
    t.files.setDelay(.seconds(600))
    let merge = Task { await actions.mergeFile(copyURL) }
    while !actions.ui.isMerging { await Task.yield() }
    try await Task.sleep(for: .milliseconds(50))  // The file is being read.
    session.lockSoon()
    if !unsaved { #expect(session.state == .locked) }
    #expect(await waitFor { session.state == .locked ? true : nil } == true)
    #expect(actions.ui.isMerging)
    merge.cancel()
    await merge.value
    t.files.setDelay(nil)

    await session.unlock(password: fastPassword, keyFile: nil)
    var again = try #require(session.editor)
    #expect(again.mergeWasCut && (try? again.vault.entry(id: added)) == nil)
    if unsaved { #expect(try again.vault.groups().contains { $0.name == "Demo" }) }
    try snap(
        EditorStatusBanners(editor: again), "Banner-merge-cut", size: CGSize(width: 640, height: 90))

    // The merge can be done now, and that ends the notice.
    #expect(try await again.mergeFile(copyURL))
    #expect(!again.mergeWasCut)
    #expect(await again.save())
    session.lock()
    await session.unlock(password: fastPassword, keyFile: nil)
    again = try #require(session.editor)
    #expect(!again.mergeWasCut && (try? again.vault.entry(id: added)) != nil)
    session.lock()
}

@Test func onlyTheFirstOfRepeatedAttachmentNamesCanBeSaved() {
    #expect(repeatedNames([]).isEmpty)
    #expect(repeatedNames(["a.txt", "b.txt", "a.txt", "A.txt", "a.txt"]) == [2, 4])
}

/// A Mac with a locked screen refuses files with complete protection, as an iPhone does.
private func canWriteProtectedFiles() -> Bool {
    let probe = FileManager.default.temporaryDirectory.appending(path: "probe-" + UUID().uuidString)
    defer { try? FileManager.default.removeItem(at: probe) }
    return (try? Data([1]).write(to: probe, options: .completeFileProtection)) != nil
}

@Test(.enabled(if: canWriteProtectedFiles(), "the screen is locked"))
func filesOnTheirWayOutHaveSafeNamesAndLeaveNothing() throws {
    #expect(PhoneExport.fileName("../../a:b\\c.txt") == "-..-a-b-c.txt")
    #expect(PhoneExport.fileName("..") == "File" && PhoneExport.fileName("") == "File")
    #expect(PhoneExport.fileName("demo.tar.gz") == "demo.tar.gz")
    let long = PhoneExport.fileName(String(repeating: "\u{1F511}", count: 300) + ".pdf")
    #expect(long.utf8.count <= 200 && long.hasSuffix(".pdf"))

    let first = try PhoneExport.write(Data([1]), named: "a/b.txt", fromDatabase: true)
    let second = try PhoneExport.write(Data([2]), named: "a/b.txt", fromDatabase: false)
    #expect(first.lastPathComponent == "a-b.txt" && first != second)
    PhoneExport.clearFromDatabase()
    #expect(!FileManager.default.fileExists(atPath: first.path))
    #expect(try Data(contentsOf: second) == Data([2]))
    PhoneExport.clear(second)
    #expect(!FileManager.default.fileExists(atPath: second.deletingLastPathComponent().path))

    // What an earlier run left: folders of this app and of `fileExporter`, nothing else.
    let temporary = try scratch()
    let old = ["Export/db-1", "Export/new-1", UUID().uuidString, "Other"]
    let new = ["Export/db-2", UUID().uuidString]
    for name in old + new {
        let folder = temporary.appending(path: name, directoryHint: .isDirectory)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        try Data("made up".utf8).write(to: folder.appending(path: "demo.txt"))
        if old.contains(name) {
            try FileManager.default.setAttributes([.creationDate: Date(timeIntervalSinceNow: -60)], ofItemAtPath: folder.path)
        }
    }
    PhoneExport.clearLeftovers(in: temporary, before: Date(timeIntervalSinceNow: -30))
    let left = (old + new).filter { FileManager.default.fileExists(atPath: temporary.appending(path: $0).path) }
    #expect(left == ["Other"] + new)
}

@MainActor
private func snap(_ view: some View, _ name: String, size: CGSize) throws {
    for (scheme, suffix) in [(ColorScheme.light, "light"), (.dark, "dark")] {
        try Snapshot.write(
            view, name: "\(name)-\(suffix)", size: size, colorScheme: scheme, mode: .hostingView)
    }
}

@MainActor
@Test func entryPageSnapshots() async throws {
    let day = Date(unixSeconds: 1_765_000_000)
    for expired in [true, false] {
        let detail = EntryDetailModel(
            entryID: "e2", title: "Demo Bank",
            fields: [
                FieldRow(id: "UserName", label: "User Name", value: "demo-user", isConcealed: false),
                FieldRow(id: "Password", label: "Password", value: nil, isConcealed: true),
            ],
            tags: ["finance", "important"],
            attachments: [
                AttachmentInfo(name: "demo-statement.pdf", size: 48_213, damaged: false),
                AttachmentInfo(
                    name: "a-very-long-made-up-file-name-that-does-not-fit-on-one-line-of-a-phone.txt",
                    size: 12, damaged: false),
                AttachmentInfo(name: "broken.bin", size: nil, damaged: true),
                AttachmentInfo(name: "demo-statement.pdf", size: 512, damaged: false),
            ],
            created: day.addingTimeInterval(-86_400 * 300), modified: day, expires: day,
            isExpired: expired, iconID: 37)
        try snap(
            EntryDetailView(detail: detail), "Detail-\(expired ? "expired" : "attachments")",
            size: CGSize(width: 390, height: 640))
    }

    let t = TestApp()
    let (session, actions, _) = try await opened(t, "k41_aeskdf100_aes_pw_customdata.kdbx")
    let id = try #require(actions.library.visibleEntries.first).id
    let icon = try #require(try session.editor?.vault.customIcons().first).id
    try session.editor?.apply(.editEntry(entryId: id, changes: [.setIcon(iconId: nil, customIconId: icon)]))
    #expect(await waitFor { actions.library.visibleEntries.first { $0.customIconID == icon } } != nil)
    _ = await actions.library.iconImages.image(icon)
    actions.library.selectedEntryID = id
    try snap(
        EntryTableView(library: actions.library, actions: actions), "Table-icons",
        size: CGSize(width: 700, height: 200))
    session.lock()

    let (bin, binActions, _) = try await opened(TestApp())
    let deleted = try #require(binActions.library.visibleEntries.first).id
    #expect(binActions.deleteEntry(deleted))
    binActions.library.selection = .smart(.recycleBin)
    #expect(await waitFor { binActions.library.visibleEntries.first } != nil)
    binActions.library.selectedEntryID = deleted
    try snap(
        EntryPane(library: binActions.library, editor: bin.editor, actions: binActions),
        "EntryPane-recycle-bin", size: CGSize(width: 420, height: 420))
    bin.lock()

    let new = NewDatabaseModel()
    new.name = "Demo Database"
    #expect(await new.form.createKeyFile(at: try scratch().appending(path: "Demo Key.keyx")) == nil)
    let view = NewDatabaseView(model: new, chooseLocation: { _ in nil }, create: { _ in false })
    try snap(view, "NewDatabase-new-key-file", size: CGSize(width: 480, height: 640))
    let empty = NewDatabaseView(
        model: NewDatabaseModel(), chooseLocation: { _ in nil }, create: { _ in false })
    try snap(empty, "NewDatabase-no-key-file", size: CGSize(width: 480, height: 640))
}
