import KPZCore
import KPZPlatform
import SwiftUI
import XCTest
@testable import KPZUI
@testable import KeePassZero

/// New databases, password health, import and export on the phone, with made-up entries.
@MainActor
final class PhoneExchangeTests: XCTestCase {
    private func exercise(_ test: (PhoneModel, URL) async throws -> Void) async throws {
        let suite = "PhoneExchangeTests." + UUID().uuidString
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        let folder = FileManager.default.temporaryDirectory.appending(path: suite)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        defer {
            defaults.removePersistentDomain(forName: suite)
            try? FileManager.default.removeItem(at: folder)
        }
        let container = SharedContainer(groupIdentifier: suite, defaults: defaults, directory: folder)
        let phone = PhoneModel(container: container, quick: InMemoryQuickUnlockStore(), cloud: nil)
        try await test(phone, folder)
        let key = phone.current?.id.uuidString
        phone.close()
        if let key, let backups = try? BackupStore.standard() { try? backups.deleteAll(key: key) }
    }

    private func show(_ name: String, _ view: some View) async throws {
        let scene = try XCTUnwrap(UIApplication.shared.connectedScenes.first as? UIWindowScene)
        let window = UIWindow(windowScene: scene)
        window.rootViewController = UIHostingController(rootView: view.environment(\.scenePhase, .active))
        window.makeKeyAndVisible()
        try await Task.sleep(for: .seconds(1.5))
        let image = UIGraphicsImageRenderer(bounds: window.bounds).image { _ in
            window.drawHierarchy(in: window.bounds, afterScreenUpdates: true)
        }
        window.isHidden = true
        let shot = XCTAttachment(image: image)
        shot.name = "exchange-" + name
        shot.lifetime = .keepAlways
        add(shot)
    }

    func testANewDatabaseIsWrittenMovedOpenedAndUsed() async throws {
        try await exercise { phone, folder in
            try await show("home", PhoneRoot(phone: phone))
            try await show("new-database", PhoneNewDatabase(phone: phone))
            let model = NewDatabaseModel()
            model.name = "Home / Family"
            model.form.password = "demo-passphrase"
            XCTAssertFalse(model.isComplete)
            model.form.confirmation = "demo-passphrase"
            XCTAssertTrue(model.isComplete)
            let made = try PhoneExport.place(named: model.name + ".kdbx")
            let written = await model.write(to: made, in: phone.app)
            XCTAssertTrue(written)
            XCTAssertNil(phone.current)
            XCTAssertTrue(phone.app.recents.items.isEmpty, "the temporary file must not be remembered")
            // Cancelling the picker keeps what was typed.
            XCTAssertTrue(model.isComplete)
            // The Files picker moves the file; here the test does.
            let place = folder.appending(path: made.lastPathComponent)
            try FileManager.default.moveItem(at: made, to: place)
            await phone.openNew(place, password: "demo-passphrase", keyFile: nil)
            let session = try XCTUnwrap(phone.current)
            XCTAssertEqual(session.state, .unlocked)
            XCTAssertEqual(session.library?.visibleEntries.count, 0)

            let editor = try XCTUnwrap(session.editor)
            let root = try XCTUnwrap(session.library?.groups.first?.id)
            try editor.apply(.addEntry(groupId: root))
            let saved = await editor.save()
            XCTAssertTrue(saved)
            let copy = try Vault.open(
                bytes: Data(contentsOf: place), credentials: .password("demo-passphrase"), cancel: nil)
            XCTAssertEqual(try copy.entries().count, 1)
            copy.lock()
        }
    }

    func testImportAndHealthPages() async throws {
        try await exercise { phone, folder in
            let source = try XCTUnwrap(
                Bundle(for: Self.self).url(forResource: "k40_aeskdf10_aes_pw", withExtension: "kdbx"))
            let place = folder.appending(path: "Family.kdbx")
            try FileManager.default.copyItem(at: source, to: place)
            phone.open(place)
            let session = try XCTUnwrap(phone.current)
            await session.unlock(password: "demopass", keyFile: nil)
            let editor = try XCTUnwrap(session.editor)
            let csv = folder.appending(path: "export.csv")
            try Data("""
                name,url,username,password
                Example Mail,https://mail.example,demo,abc123
                Example Shop,https://shop.example,demo,Tr0ub4dor-violet-Kettle-91
                Example Forum,https://forum.example,demo,Tr0ub4dor-violet-Kettle-91
                """.utf8).write(to: csv)
            let importing = ImportModel(editor: editor)
            try await show("import", ImportView(model: importing))
            await importing.read(csv)
            try await show("import-summary", ImportView(model: importing))
            let imported = await importing.importEntries()
            XCTAssertTrue(imported)
            try await show("import-done", ImportView(model: importing))
            let health = HealthModel(editor: editor)
            await health.refresh()
            XCTAssertEqual(health.reused.first?.count, 2)
            try await show("health", NavigationStack {
                HealthView(model: health) { _ in }
                    .navigationTitle("Password Health").navigationBarTitleDisplayMode(.inline)
            })
            _ = await editor.save()
        }
    }

    func testMasterKeyGroupsAndHistory() async throws {
        try await exercise { phone, folder in
            let source = try XCTUnwrap(
                Bundle(for: Self.self).url(forResource: "k40_aeskdf10_aes_pw", withExtension: "kdbx"))
            let place = folder.appending(path: "Family.kdbx")
            try FileManager.default.copyItem(at: source, to: place)
            phone.open(place)
            let session = try XCTUnwrap(phone.current)
            await session.unlock(password: "demopass", keyFile: nil)
            let editor = try XCTUnwrap(session.editor)
            let library = try XCTUnwrap(session.library)
            let actions = SessionActions(library: library, editor: editor, ui: SessionUIState())
            let root = try XCTUnwrap(actions.rootGroupID)
            let made = try editor.apply(.addGroup(parentId: root, name: "Travel")).createdId
            let group = try XCTUnwrap(made)
            let entry = try XCTUnwrap(library.visibleEntries.first).id
            try editor.apply(.editEntry(entryId: entry, changes: [
                .setField(name: "UserName", value: "changed", protect: false),
            ]))
            for _ in 0..<100 where GroupNode.find(group, in: library.groups) == nil {
                try await Task.sleep(for: .milliseconds(20))
            }
            try await show("groups", NavigationStack {
                SidebarView(library: library, actions: actions).navigationTitle("Groups")
            })
            try await show("move", MoveView(actions: actions, item: .entry(entry)))
            XCTAssertTrue(actions.move(.entry(entry), to: group))
            library.reveal(entry: entry)
            let history = try XCTUnwrap(EntryHistoryModel(editor: editor, entryID: entry))
            XCTAssertFalse(history.versions.isEmpty)
            try await show("history", HistoryView(model: history))
            history.discard()
            try await show("settings", DatabaseSettingsSheet(editor: editor))
            try await show("master-key", ChangeMasterKeySheet(editor: editor))
            try await show("library", PhoneRoot(phone: phone))

            let change = ChangeMasterKeyModel(editor: editor)
            change.form.password = "another-demo-pass"
            change.form.confirmation = "another-demo-pass"
            XCTAssertTrue(change.isComplete)
            editor.allowUpgrade = true
            let applied = await change.apply()
            XCTAssertTrue(applied)
            phone.lock()
            for _ in 0..<100 where phone.securing { try await Task.sleep(for: .milliseconds(50)) }
            await session.unlock(password: "demopass", keyFile: nil)
            XCTAssertNil(session.library)
            await session.unlock(password: "another-demo-pass", keyFile: nil)
            let reopened = try XCTUnwrap(session.editor)
            XCTAssertEqual(try reopened.vault.entry(id: entry).groupId, group)
        }
    }

    func testAnotherCopyIsMergedAndSaved() async throws {
        try await exercise { phone, folder in
            let source = try XCTUnwrap(
                Bundle(for: Self.self).url(forResource: "k40_aeskdf10_aes_pw", withExtension: "kdbx"))
            let place = folder.appending(path: "Family.kdbx")
            try FileManager.default.copyItem(at: source, to: place)
            let other = try Vault.open(
                bytes: Data(contentsOf: source), credentials: .password("demopass"), cancel: nil)
            let root = try XCTUnwrap(other.groups().first?.id)
            let made = try other.apply(.newEntry(groupId: root), now: .now).createdId
            let added = try XCTUnwrap(made)
            let copy = folder.appending(path: "Copy.kdbx")
            let copyBytes = try other.save(options: SaveOptions(allowUpgrade: true), cancel: nil)
            try copyBytes.write(to: copy)
            other.lock()

            phone.open(place)
            let session = try XCTUnwrap(phone.current)
            await session.unlock(password: "demopass", keyFile: nil)
            let editor = try XCTUnwrap(session.editor)
            let library = try XCTUnwrap(session.library)
            editor.allowUpgrade = true
            let ui = SessionUIState()
            let actions = SessionActions(library: library, editor: editor, ui: ui)
            XCTAssertTrue(actions.canMerge)
            ui.confirmation = .mergeFile(copy)
            try await show("merge-question", NavigationStack {
                List { Text("Demo") }.sessionConfirmations(actions, ui: ui)
            })
            actions.confirm(.mergeFile(copy))
            for _ in 0..<100 where editor.lastMerge == nil { try await Task.sleep(for: .milliseconds(50)) }
            XCTAssertEqual(editor.lastMerge?.entriesAdded, 1)
            XCTAssertNil(ui.mergeResult)
            let saved = await editor.save()
            XCTAssertTrue(saved)
            try await show("merge-result", PhoneRoot(phone: phone))
            let written = try Vault.open(
                bytes: Data(contentsOf: place), credentials: .password("demopass"), cancel: nil)
            XCTAssertNoThrow(try written.entry(id: added))
            written.lock()
            XCTAssertTrue(try Data(contentsOf: copy) == copyBytes)

            actions.confirm(.mergeFile(copy))
            for _ in 0..<100 where ui.mergeResult == nil { try await Task.sleep(for: .milliseconds(50)) }
            XCTAssertEqual(ui.mergeResult, .nothingNew)
        }
    }

    func testTheGeneratorCopiesAndIsWipedByALock() async throws {
        try await exercise { phone, folder in
            // From the home screen, with no database open.
            weak var home: GeneratorModel?
            do {
                let generator = GeneratorModel(app: phone.app)
                home = generator
                phone.generator = generator
                generator.copy()
                XCTAssertTrue(UIPasteboard.general.numberOfItems == 1)
            }
            phone.lock()
            XCTAssertNil(phone.generator)
            XCTAssertNil(home, "the password goes with the model")
            XCTAssertTrue(UIPasteboard.general.numberOfItems == 0)

            let source = try XCTUnwrap(
                Bundle(for: Self.self).url(forResource: "k40_aeskdf10_aes_pw", withExtension: "kdbx"))
            let place = folder.appending(path: "Family.kdbx")
            try FileManager.default.copyItem(at: source, to: place)
            phone.open(place)
            let session = try XCTUnwrap(phone.current)
            await session.unlock(password: "demopass", keyFile: nil)
            phone.generator = GeneratorModel(app: phone.app)
            try await show("generator", PhoneGenerator(model: try XCTUnwrap(phone.generator)) {})
            XCTAssertEqual(session.state, .unlocked)
            phone.lock()
            XCTAssertNil(phone.generator)
            XCTAssertNil(session.library)
        }
    }

    func testAnExportIsClearedAndNamesAreSafe() async throws {
        let files = FileManager.default
        let old = try PhoneExport.write(Data("demo".utf8), named: "Passwords.csv", fromDatabase: true)
        // As `fileExporter` left them in earlier versions.
        let folder = files.temporaryDirectory.appending(path: UUID().uuidString)
        try files.createDirectory(at: folder, withIntermediateDirectories: true)
        try Data("demo".utf8).write(to: folder.appending(path: "demo.keyx"))
        for item in [old.deletingLastPathComponent(), folder] {
            try files.setAttributes([.creationDate: Date(timeIntervalSinceNow: -86_400)], ofItemAtPath: item.path)
        }
        let waiting = try PhoneExport.write(Data("demo".utf8), named: "Demo.kdbx", fromDatabase: false)
        defer { PhoneExport.clear(waiting) }
        // Leftovers of an earlier run go when the app starts.
        try await exercise { phone, _ in
            XCTAssertFalse(files.fileExists(atPath: old.path))
            XCTAssertFalse(files.fileExists(atPath: folder.path))
            let csv = try PhoneExport.write(Data("demo".utf8), named: "Passwords.csv", fromDatabase: true)
            phone.lock()
            XCTAssertFalse(files.fileExists(atPath: csv.path))
            XCTAssertTrue(files.fileExists(atPath: waiting.path), "a new database waits for its place on the home screen")
        }
        XCTAssertEqual(PhoneExport.fileName("Home / Family"), "Home - Family")
        XCTAssertEqual(PhoneExport.fileName("../.."), "-")
        XCTAssertEqual(PhoneExport.fileName(" . "), "File")
        XCTAssertFalse(PhoneExport.fileName("a/../b:c\\d").contains { "/:\\".contains($0) })
    }

    /// Puts `view` in a window of its own.
    private func host(_ view: some View) throws -> UIWindow {
        let scene = try XCTUnwrap(UIApplication.shared.connectedScenes.first as? UIWindowScene)
        let window = UIWindow(windowScene: scene)
        window.rootViewController = UIHostingController(rootView: view)
        window.makeKeyAndVisible()
        return window
    }

    private func wait(_ what: String, until done: () -> Bool) async throws {
        for _ in 0..<200 where !done() { try await Task.sleep(for: .milliseconds(50)) }
        XCTAssertTrue(done(), what)
    }

    func testAPickerThatIsTakenAwayLeavesNoFile() async throws {
        let url = try PhoneExport.write(Data("demo".utf8), named: "demo.txt", fromDatabase: true)
        let window = try host(ExportHost(file: ExportedFile(url: url, moves: false)))
        try await wait("the picker shows") { window.rootViewController?.presentedViewController != nil }
        try await Task.sleep(for: .seconds(1))
        XCTAssertTrue(FileManager.default.fileExists(atPath: url.path))
        // As a lock does.
        window.rootViewController = UIHostingController(rootView: Text("Locked"))
        try await wait("the file is gone") { !FileManager.default.fileExists(atPath: url.path) }
        window.isHidden = true
    }

    func testAReloadLeavesTheAttachmentQuestionAlone() async throws {
        func detail(_ id: String, _ title: String) -> EntryDetailModel {
            EntryDetailModel(
                entryID: id, title: title,
                attachments: [AttachmentInfo(name: "demo.txt", size: 4, damaged: false)])
        }
        let shown = ShownDetail(detail("a", "Demo"))
        let window = try host(DetailHost(shown: shown))
        func question() -> UIViewController? { window.rootViewController?.presentedViewController }
        try await wait("the question shows") { question() is UIAlertController }
        let first = question()
        // Another device changed the database: a new model of the same entry.
        shown.detail = detail("a", "Demo 2")
        try await Task.sleep(for: .seconds(1.5))
        XCTAssertTrue(question() === first && question()?.isBeingDismissed == false)
        // Another entry may have another file of that name.
        shown.detail = detail("b", "Demo 3")
        try await wait("the question closes") { question() == nil }
        window.isHidden = true
    }
}

@MainActor @Observable
private final class ShownDetail {
    var detail: EntryDetailModel
    init(_ detail: EntryDetailModel) { self.detail = detail }
}

private struct DetailHost: View {
    let shown: ShownDetail
    var body: some View { EntryDetailView(detail: shown.detail, savingAttachment: "demo.txt") }
}

private struct ExportHost: View {
    @State var file: ExportedFile?
    var body: some View { Text("Demo").exports($file) }
}
