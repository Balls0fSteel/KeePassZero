import KPZCore
import KPZPlatform
import KPZUI
import XCTest

/// Hosted tests exercise the coordinated file writer and the iOS app's backup
/// container. Each database has its own new UUID and a disposable file.
@MainActor
final class PhoneStorageTests: XCTestCase {
    private func exercise(
        _ test: (DatabaseSession, DatabaseEditor, URL, BackupStore) async throws -> Void
    ) async throws {
        let suite = "PhoneStorageTests." + UUID().uuidString
        let directory = FileManager.default.temporaryDirectory.appending(path: suite)
        let url = directory.appending(path: "copy.kdbx")
        let fixture = try XCTUnwrap(Bundle(for: Self.self).url(
            forResource: "k40_aeskdf10_aes_pw", withExtension: "kdbx"))
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        defer {
            defaults.removePersistentDomain(forName: suite)
            try? FileManager.default.removeItem(at: directory)
        }
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        try FileManager.default.copyItem(at: fixture, to: url)
        let backups = try BackupStore.standard()
        let app = AppModel(
            settings: AppSettings(defaults: defaults), recents: RecentDatabases(defaults: defaults),
            clipboard: InMemoryClipboard(), quickUnlock: InMemoryQuickUnlockStore(), defaults: defaults)
        app.settings.autoSave = false
        app.settings.backupCount = 1
        let session = app.open(url: url)
        defer {
            app.close(session)
            try? backups.deleteAll(key: session.id.uuidString)
            try? backups.deleteAll(key: session.id.uuidString + "-unsaved")
        }
        await session.unlock(password: "demopass", keyFile: nil)
        let editor = try XCTUnwrap(session.editor)
        try await test(session, editor, url, backups)
    }

    private func add(_ editor: DatabaseEditor, in session: DatabaseSession) throws -> String {
        let root = try XCTUnwrap(session.library?.groups.first?.id)
        let id = try XCTUnwrap(try editor.apply(.addEntry(groupId: root)).createdId)
        try editor.apply(.editEntry(entryId: id, changes: [
            .setField(name: "Title", value: "Phone sample", protect: nil),
            .setField(name: "Password", value: "demo-only-updated", protect: true)
        ]))
        return id
    }

    private func checkEdit(_ bytes: Data, id: String) throws {
        let vault = try Vault.open(bytes: bytes, credentials: .password("demopass"), cancel: nil)
        defer { vault.lock() }
        XCTAssertTrue(try vault.revealString(id: id, field: "Password") == "demo-only-updated")
    }

    func testNewEntryCancelSaveStaleEditAndDelete() async throws {
        try await exercise { session, editor, url, _ in
            let root = try XCTUnwrap(session.library?.groups.first?.id)
            let first = EntryEditorModel(editor: editor, newIn: root)
            first.draft.title = "Discard"
            first.cancel()
            XCTAssertFalse(editor.hasUnsavedChanges)

            let draft = EntryEditorModel(editor: editor, newIn: root)
            draft.draft.title = "Phone sample"
            draft.draft.password = "demo-only-updated"
            draft.draft.notes = "line one\nline two"
            draft.draft.tagsText = "sample, synthetic"
            let field = draft.addField()
            XCTAssertFalse(draft.canSave)
            draft.setName("Extra", of: field)
            draft.setValue("Example", of: field)
            draft.setProtected(true, of: field)
            draft.addAttachment(name: "sample.bin", data: Data([1, 2, 3]))
            XCTAssertTrue(draft.save())
            let id = try XCTUnwrap(draft.createdID)
            XCTAssertTrue(draft.draft.password.isEmpty)
            let saved = await editor.save()
            XCTAssertTrue(saved)
            try checkEdit(Data(contentsOf: url), id: id)
            let stale = try XCTUnwrap(EntryEditorModel(editor: editor, entryID: id))
            XCTAssertTrue(stale.draft.attachments.count == 1 && stale.draft.fields.count == 1)
            stale.draft.title = "Stale"
            try editor.apply(.editEntry(entryId: id, changes: [
                .setField(name: "Title", value: "Replacement", protect: nil)
            ]))
            XCTAssertFalse(stale.save())
            XCTAssertTrue(stale.entryChanged)
            XCTAssertNil(stale.delete())
            let fresh = try XCTUnwrap(EntryEditorModel(editor: editor, entryID: id))
            XCTAssertNotNil(fresh.delete())
            let deleted = await editor.save()
            XCTAssertTrue(deleted)
        }
    }

    func testUnfinishedFormGoesOnlyToRecoveryUntilMerge() async throws {
        try await exercise { session, editor, url, backups in
            let original = try Data(contentsOf: url)
            let root = try XCTUnwrap(session.library?.groups.first?.id)
            let draft = EntryEditorModel(editor: editor, newIn: root)
            draft.draft.title = "Phone sample"
            draft.draft.password = "demo-only-updated"
            let locked = await session.lockKeepingDraft(draft)
            XCTAssertTrue(locked)
            XCTAssertNil(session.library)
            XCTAssertTrue(draft.isClosed)
            let id = try XCTUnwrap(draft.createdID)
            let key = session.id.uuidString + "-unsaved"
            let copy = try XCTUnwrap(try backups.list(key: key).first)
            try checkEdit(backups.restore(copy, key: key), id: id)
            XCTAssertTrue(try Data(contentsOf: url) == original)
            await session.unlock(password: "demopass", keyFile: nil)
            let reopened = try XCTUnwrap(session.editor)
            await reopened.mergeKeptChanges()
            XCTAssertTrue(reopened.keptChanges.isEmpty)
            try checkEdit(Data(contentsOf: url), id: id)
        }
    }

    func testInvalidDraftRefusesCheckpointWithoutChangingOriginal() async throws {
        try await exercise { session, editor, url, _ in
            let original = try Data(contentsOf: url)
            let root = try XCTUnwrap(session.library?.groups.first?.id)
            let draft = EntryEditorModel(editor: editor, newIn: root)
            draft.draft.title = "Phone sample"
            let field = draft.addField()
            let locked = await session.lockKeepingDraft(draft)
            XCTAssertFalse(locked)
            XCTAssertFalse(editor.isClosing)
            XCTAssertTrue(draft.isDirty)
            XCTAssertTrue(try Data(contentsOf: url) == original)
            draft.removeField(field)
            let retried = await session.lockKeepingDraft(draft)
            XCTAssertTrue(retried)
            XCTAssertNil(session.library)
        }
    }

    func testSaveRotatesBackupAndRefreshesQuickUnlock() async throws {
        try await exercise { session, editor, url, backups in
            let key = session.id.uuidString
            let original = try Data(contentsOf: url)
            XCTAssertTrue(session.setQuickUnlockEnabled(true))
            let id = try add(editor, in: session)
            try editor.undo()
            XCTAssertTrue(editor.canRedo)
            try editor.redo()
            XCTAssertTrue(editor.hasUnsavedChanges)
            let saved = await editor.save()
            XCTAssertTrue(saved)
            XCTAssertFalse(editor.hasUnsavedChanges)
            let previous = try XCTUnwrap(try backups.list(key: key).first)
            XCTAssertTrue(try backups.restore(previous, key: key) == original)
            let firstSave = try Data(contentsOf: url)
            try checkEdit(firstSave, id: id)

            try editor.apply(.editEntry(entryId: id, changes: [
                .setField(name: "Title", value: "Second revision", protect: nil)
            ]))
            let locked = await session.lockSavingFirst()
            XCTAssertTrue(locked)
            XCTAssertNil(session.editor)
            await session.quickUnlock()
            XCTAssertTrue(session.library?.visibleEntries.contains {
                $0.id == id && $0.title == "Second revision"
            } == true)
            let items = try backups.list(key: key)
            XCTAssertEqual(items.count, 1)
            let latest = try XCTUnwrap(items.first)
            XCTAssertTrue(try backups.restore(latest, key: key) == firstSave)
        }
    }

    func testSaveReconcilesAReplacementFromAnotherClient() async throws {
        try await exercise { session, editor, url, backups in
            let other = try Vault.open(
                bytes: Data(contentsOf: url), credentials: .password("demopass"), cancel: nil)
            defer { other.lock() }
            let root = try XCTUnwrap(try other.groups().first?.id)
            let remoteID = try XCTUnwrap(try other.apply(.addEntry(groupId: root)).createdId)
            let incoming = try other.save()
            let localID = try add(editor, in: session)
            try incoming.write(to: url, options: .atomic)
            let saved = await editor.save()
            XCTAssertTrue(saved)
            let bytes = try Data(contentsOf: url)
            try checkEdit(bytes, id: localID)
            let merged = try Vault.open(bytes: bytes, credentials: .password("demopass"), cancel: nil)
            defer { merged.lock() }
            XCTAssertTrue(try merged.entries(matching: "").contains { $0.id == remoteID })
            let key = session.id.uuidString
            let backup = try XCTUnwrap(try backups.list(key: key).first)
            XCTAssertTrue(try backups.restore(backup, key: key) == incoming)
        }
    }

    func testFailedVerificationAndBackupBothPreserveOriginal() async throws {
        try await exercise { session, _, url, _ in
            session.lock()
            let original = try await FileReader().read(url)
            let vault = try Vault.open(bytes: original.data, credentials: .password("demopass"), cancel: nil)
            defer { vault.lock() }
            let candidate = try vault.save()
            XCTAssertTrue(candidate != original.data)
            let writer = DatabaseFileWriter()
            do {
                _ = try await writer.save(
                    data: candidate, to: url, expected: original.identity,
                    verify: { _ in throw PlatformError.verifyFailed }, backups: nil)
                XCTFail("Unverified replacement succeeded")
            } catch PlatformError.verifyFailed {}
            XCTAssertTrue(try Data(contentsOf: url) == original.data)

            // A regular file where the backup directory should be.
            let blocked = url.deletingLastPathComponent().appending(path: "blocked")
            try Data().write(to: blocked)
            let policy = BackupPolicy(store: BackupStore(root: blocked), key: "test", keep: 1)
            do {
                _ = try await writer.save(
                    data: candidate, to: url, expected: original.identity,
                    verify: { bytes in
                        guard bytes == candidate else { throw PlatformError.verifyFailed }
                    }, backups: policy)
                XCTFail("Replacement succeeded without its required backup")
            } catch PlatformError.writeFailed(.backup) {}
            XCTAssertTrue(try Data(contentsOf: url) == original.data)
        }
    }

    func testDamagedReplacementIsNotOverwrittenAndLockKeepsRecovery() async throws {
        try await exercise { session, editor, url, backups in
            let original = try Data(contentsOf: url)
            let id = try add(editor, in: session)
            let truncated = Data(original.prefix(16))
            try truncated.write(to: url, options: .atomic)
            let saved = await editor.save()
            XCTAssertFalse(saved)
            XCTAssertTrue(editor.hasUnsavedChanges)
            let locked = await session.lockSavingFirst()
            XCTAssertTrue(locked)
            XCTAssertNil(session.library)
            XCTAssertTrue(try Data(contentsOf: url) == truncated)
            let key = session.id.uuidString + "-unsaved"
            let kept = try XCTUnwrap(try backups.list(key: key).first)
            try checkEdit(backups.restore(kept, key: key), id: id)

            try original.write(to: url, options: .atomic)
            await session.unlock(password: "demopass", keyFile: nil)
            let reopened = try XCTUnwrap(session.editor)
            XCTAssertEqual(reopened.keptChanges.count, 1)
            await reopened.mergeKeptChanges()
            try checkEdit(Data(contentsOf: url), id: id)
            XCTAssertTrue(reopened.keptChanges.isEmpty)
            XCTAssertTrue(try backups.list(key: key).isEmpty)
        }
    }

    func testMissingOriginalCanBeExportedWithoutOverwritingAnotherFile() async throws {
        try await exercise { session, editor, url, backups in
            let id = try add(editor, in: session)
            try FileManager.default.removeItem(at: url)
            let locked = await session.lockSavingFirst()
            XCTAssertTrue(locked)
            let key = session.id.uuidString + "-unsaved"
            let kept = try XCTUnwrap(try backups.list(key: key).first)
            let destination = url.deletingLastPathComponent().appending(path: "recovered.kdbx")
            try await backups.exportCopy(kept, key: key, to: destination)
            try checkEdit(Data(contentsOf: destination), id: id)
            let unrelated = Data([1, 2, 3])
            try unrelated.write(to: destination)
            do {
                try await backups.exportCopy(kept, key: key, to: destination)
                XCTFail("Recovery replaced an existing file")
            } catch PlatformError.fileExists {}
            XCTAssertTrue(try Data(contentsOf: destination) == unrelated)
            XCTAssertEqual(try backups.list(key: key).count, 1)
        }
    }
}
