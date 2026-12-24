// Databases at a cloud service (D39), against a service in memory: opening, saving, merging,
// and a lock that never waits for the network longer than it may.

import CryptoKit
import Foundation
import KPZCore
import KPZPlatform
import Synchronization
import Testing

@testable import KPZUI

private final class FakeCloud: CloudFiles {
    struct Inside {
        var data: Data
        var problem: CloudProblem?
        var hangs = false
        var state = CloudFileState.fresh
        var saves = 0
    }
    let inside: Mutex<Inside>
    init(_ data: Data) { inside = Mutex(Inside(data: data)) }

    static func snapshot(_ data: Data) -> FileSnapshot {
        FileSnapshot(data: data, identity: FileIdentity(
            size: Int64(data.count), modificationDate: nil, contentDigest: Data(SHA256.hash(data: data))))
    }
    var data: Data { inside.withLock { $0.data } }
    func read(_ url: URL) async throws -> FileSnapshot { Self.snapshot(data) }
    func save(
        _ data: Data, to url: URL, expected: FileIdentity,
        verify: @escaping @Sendable (Data) async throws -> Void, backups: BackupPolicy?
    ) async throws -> FileIdentity {
        if inside.withLock({ $0.hangs }) { try await Task.sleep(for: .seconds(60)) }
        if let problem = inside.withLock({ $0.problem }) { throw problem }
        try await verify(data)  // first, as the real one does
        let now = Self.snapshot(self.data)
        guard now.identity.contentDigest == expected.contentDigest else { throw PlatformError.fileChanged(now) }
        inside.withLock {
            $0.data = data
            $0.saves += 1
        }
        return Self.snapshot(data).identity
    }
    func state(of url: URL) -> CloudFileState { inside.withLock { $0.state } }
}

private let address = CloudAddress.make(service: "onedrive", account: "Drive-1", file: "ID!7/8 é")!

@MainActor
private func open(_ cloud: FakeCloud) async throws -> (app: AppModel, session: DatabaseSession, backups: BackupStore) {
    let suite = "KPZUICloud-\(UUID().uuidString)"
    let defaults = try #require(UserDefaults(suiteName: suite))
    let app = AppModel(
        settings: AppSettings(defaults: defaults), recents: RecentDatabases(defaults: defaults),
        clipboard: InMemoryClipboard(), quickUnlock: InMemoryQuickUnlockStore(), defaults: defaults,
        cloud: cloud)
    app.settings.autoSave = false
    let backups = BackupStore(root: FileManager.default.temporaryDirectory.appending(path: suite))
    app.services.backupStore = { backups }
    let session = app.open(url: address, fileName: "Family.kdbx")
    session.unlockForm.password = fastPassword
    await session.unlock()
    #expect(session.state == .unlocked)
    return (app, session, backups)
}

@MainActor
private func add(_ title: String, to vault: Vault, root: String? = nil) throws {
    let root = try #require(try vault.groups().first).id
    let id = try #require(try vault.apply(.addEntry(groupId: root)).createdId)
    _ = try vault.apply(.editEntry(entryId: id, changes: [.setField(name: "Title", value: title, protect: nil)]))
}

@MainActor
private func add(_ title: String, to editor: DatabaseEditor) throws {
    let root = try #require(try editor.vault.groups().first).id
    let id = try #require(try editor.apply(.addEntry(groupId: root)).createdId)
    try editor.apply(.editEntry(entryId: id, changes: [.setField(name: "Title", value: title, protect: nil)]))
}

private func titles(_ data: Data) throws -> [String] {
    let vault = try Vault.open(bytes: data, credentials: .password(fastPassword), cancel: nil)
    defer { vault.lock() }
    return try vault.entries(matching: "").compactMap(\.title)
}

private func fixture() throws -> Data { try Data(contentsOf: fixtureURL(fastFixture)) }

@MainActor @Suite struct CloudTests {
    @Test func opensSavesAndIsRememberedByItsAddress() async throws {
        let cloud = FakeCloud(try fixture())
        let (app, session, _) = try await open(cloud)
        #expect(session.displayName == "Family")
        let editor = try #require(session.editor)
        #expect(editor.savesOverNetwork)
        try add("Cloud Entry", to: editor)
        #expect(await editor.save())
        #expect(try titles(cloud.data).contains("Cloud Entry"))
        session.lock()
        let recent = try #require(app.recents.items.first)
        #expect(CloudAddress.url(fromBookmark: recent.bookmark) == address)
        app.close(session)
        let again = app.open(recent: recent)
        #expect(again.displayName == "Family" && again.fileURL == address)
        await again.unlock(password: fastPassword, keyFile: nil)
        #expect(again.state == .unlocked)
        // Its address without a name finds it in the list.
        app.close(again)
        #expect(app.open(url: address).displayName == "Family")
    }

    @Test func aNewerVersionIsMergedNotReplaced() async throws {
        let cloud = FakeCloud(try fixture())
        let (_, session, _) = try await open(cloud)
        let editor = try #require(session.editor)
        let other = try Vault.open(bytes: cloud.data, credentials: .password(fastPassword), cancel: nil)
        try add("From Elsewhere", to: other)
        let theirs = try other.save(options: SaveOptions(allowUpgrade: true, renewKdfSeed: true), cancel: nil)
        other.lock()
        cloud.inside.withLock { $0.data = theirs }
        try add("From Here", to: editor)
        #expect(await editor.save())
        let all = try titles(cloud.data)
        #expect(all.contains("From Elsewhere") && all.contains("From Here"))
        session.lock()
    }

    @Test func aNewMasterKeyMergesAVersionWithTheOldOne() async throws {
        let cloud = FakeCloud(try fixture())
        let (_, session, _) = try await open(cloud)
        let editor = try #require(session.editor)
        let other = try Vault.open(bytes: cloud.data, credentials: .password(fastPassword), cancel: nil)
        try add("From Elsewhere", to: other)
        let theirs = try other.save(options: SaveOptions(allowUpgrade: true, renewKdfSeed: true), cancel: nil)
        other.lock()
        cloud.inside.withLock { $0.data = theirs }
        let model = ChangeMasterKeyModel(editor: editor)
        model.form.password = "demo-new-key"
        model.form.confirmation = "demo-new-key"
        #expect(await model.apply())
        let now = try Vault.open(bytes: cloud.data, credentials: .password("demo-new-key"), cancel: nil)
        #expect(try now.entries(query: "", options: SearchOptions()).contains { $0.title == "From Elsewhere" })
        now.lock()
        session.lock()
    }

    @Test func aProblemIsShownAndRefreshSavesWhatWaited() async throws {
        let cloud = FakeCloud(try fixture())
        let (_, session, _) = try await open(cloud)
        let editor = try #require(session.editor)
        cloud.inside.withLock { $0.problem = .signIn }
        try add("Waiting", to: editor)
        #expect(await editor.save() == false)
        #expect(editor.lastFailure == .cloud(.signIn) && editor.hasUnsavedChanges)
        cloud.inside.withLock { $0.problem = nil }
        await editor.refresh()
        #expect(editor.lastFailure == nil && !editor.hasUnsavedChanges)
        #expect(try titles(cloud.data).contains("Waiting"))
        session.lock()
    }

    @Test(.timeLimit(.minutes(1)))
    func aLockCutsOffTheNetworkAndKeepsTheEdit() async throws {
        let original = try fixture()
        let cloud = FakeCloud(original)
        let (_, session, backups) = try await open(cloud)
        let editor = try #require(session.editor)
        editor.networkTimeAtLock = .milliseconds(200)
        cloud.inside.withLock { $0.hangs = true }
        try add("Kept Here", to: editor)
        let start = ContinuousClock.now
        #expect(await session.lockSavingFirst())
        #expect(ContinuousClock.now - start < .seconds(20))
        #expect(session.state != .unlocked)
        #expect(cloud.data == original)
        let key = DatabaseEditor.unsavedKey(session.id.uuidString)
        let kept = try #require(try backups.list(key: key).first)
        #expect(try titles(backups.restore(kept, key: key)).contains("Kept Here"))
    }

    @Test func theExtensionGetsTheAddress() async throws {
        let cloud = FakeCloud(try fixture())
        let base = PlatformFileAccess(bookmarks: BookmarkStore(), reader: FileReader())
        let files = CloudFileAccess(base: base, cloud: cloud)
        let bookmark = try #require(files.makeBookmark(for: address, readWrite: true))
        let shared = try #require(files.makeSharedReference(fromBookmark: bookmark, readWrite: true))
        #expect(shared.cloud == address && !shared.isEmpty)
        #expect(try JSONDecoder().decode(SharedFileReference.self, from: JSONEncoder().encode(shared)) == shared)
        let access = CloudAutoFillAccess(
            base: SharedBookmarkFileAccess(bookmarks: BookmarkStore(), reader: FileReader(), owner: nil),
            cloud: cloud)
        #expect(try await access.read(shared).data == cloud.data)
    }

    @Test func everyProblemSaysWhatHappened() {
        #expect(Set(CloudProblem.allCases.map(\.message)).count == CloudProblem.allCases.count)
        #expect(UnlockFailure.from(CloudProblem.offline) == .cloud(.offline))
    }
}
