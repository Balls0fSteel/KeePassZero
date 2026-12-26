// Saving a login from AutoFill (D43): a new entry, an update with the old password in the
// history, nothing twice, and success only once the file holds it.

import Foundation
import KPZCore
import KPZPlatform
import SwiftUI
import Testing

@testable import KPZUI

private let filePassword = "login-fixture-pw"
private let testNow = Date(unixSeconds: 1_700_000_000)
private let earlier = Date(unixSeconds: 1_690_000_000)

@MainActor
private final class LoginHarness {
    let folder: URL
    let url: URL
    let entry: String
    let group: String
    let model: AutoFillModel
    let recent: RecentDatabase
    let settings: AppSettings
    var results: [AutoFillResult] = []
    var cancels = 0
    var failures: [AutoFillFailure] = []

    init(files: FakeAutoFillFiles = FakeAutoFillFiles()) throws {
        folder = FileManager.default.temporaryDirectory.appending(
            path: "KPZUITests-logins-\(UUID().uuidString)", directoryHint: .isDirectory)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        url = folder.appending(path: "logins.kdbx")
        let vault = try Vault.create(
            settings: NewVaultSettings(name: "Logins", kdf: .aesKdf(rounds: 10)),
            credentials: .password(filePassword), now: earlier)
        let root = try vault.info().rootGroupId
        entry = try #require(try vault.apply(.addEntry(groupId: root), now: earlier).createdId)
        try vault.apply(
            .editEntry(entryId: entry, changes: [
                .setField(name: "Title", value: "Example", protect: nil),
                .setField(name: "UserName", value: "Alice", protect: nil),
                .setField(name: "Password", value: "old-one", protect: true),
                .setField(name: "URL", value: "https://example.com/login", protect: nil),
            ]), now: earlier)
        group = try #require(
            try vault.apply(.addGroup(parentId: root, name: "Web"), now: earlier).createdId)
        try vault.save(options: SaveOptions(allowUpgrade: false, renewKdfSeed: true), cancel: nil)
            .write(to: url)
        vault.lock()

        let suite = "KPZUITests.autofill-logins.\(UUID().uuidString)"
        let defaults = UserDefaults(suiteName: suite)!
        defaults.removePersistentDomain(forName: suite)
        settings = AppSettings(defaults: defaults)
        let path = Data(url.path.utf8)
        recent = RecentDatabase(
            displayName: "Logins", bookmark: path, shared: SharedFileReference(plain: path))
        let backups = BackupStore(root: folder.appending(path: "Backups"))
        model = AutoFillModel(
            settings: settings, databases: [recent],
            quickUnlockStore: InMemoryQuickUnlockStore(isAvailable: false),
            quickUnlockClient: CoreQuickUnlockClient(), files: files, now: { testNow },
            backupStore: { backups })
        model.onComplete = { [unowned self] in self.results.append($0) }
        model.onCancel = { [unowned self] in self.cancels += 1 }
        model.onFail = { [unowned self] in self.failures.append($0) }
    }

    func start(user: String, password: String, site: String? = "https://example.com/signup?token=1",
               name: String? = nil) async {
        model.beginPasswordSaving(PasswordSaveRequest(
            site: site.map { AutoFillService(identifier: $0, isURL: $0.contains("://")) },
            name: name, userName: user, password: password))
        model.unlockForm.password = filePassword
        await model.unlock()
    }

    /// The file's entries as another app would read them.
    func saved<T>(_ read: (Vault, [EntrySummary]) throws -> T) throws -> T {
        let vault = try Vault.open(
            bytes: Data(contentsOf: url), credentials: .password(filePassword), cancel: nil)
        defer { vault.lock() }
        return try read(vault, vault.entries(matching: "", options: SearchOptions(hasOtp: false)))
    }

    deinit { try? FileManager.default.removeItem(at: folder) }
}

private func text(_ vault: Vault, _ id: String, _ field: String) throws -> String {
    String(decoding: try vault.resolve(id: id, field: field), as: UTF8.self)
}

@MainActor
@Test func aNewLoginBecomesAnEntryInTheChosenGroup() async throws {
    let harness = try LoginHarness()
    await harness.start(user: "bob", password: "fresh")
    let model = harness.model
    #expect(model.phase == .unlocked)
    #expect(model.updatable.isEmpty)  // Another user name: never offered for an update.
    #expect(model.updateID == nil)
    model.groupID = harness.group
    await model.saveLogin()

    guard case .passwordSaved(let identity) = try #require(harness.results.first) else {
        Issue.record("not saved")
        return
    }
    #expect(!model.isUnlocked)
    #expect(model.newLogin == nil)
    try harness.saved { (vault: Vault, entries: [EntrySummary]) throws in
        #expect(entries.count == 2)
        let made = try #require(entries.first { $0.userName == "bob" })
        #expect(made.title == "example.com")
        // Not the page: its address can carry a token.
        #expect(made.url == "https://example.com")
        try #expect(text(vault, made.id, "Password") == "fresh")
        #expect(identity?.record == CredentialRecordID(database: harness.recent.id, entry: made.id))
        try #expect(vault.matchUrl(url: "https://example.com/", options: MatchOptions())
            .contains { $0.entryId == made.id })
    }
}

@MainActor
@Test func aNewPasswordUpdatesTheEntryAndKeepsTheOldOne() async throws {
    let harness = try LoginHarness()
    await harness.start(user: "alice", password: "changed")
    let model = harness.model
    #expect(model.updatable.map(\.id) == [harness.entry])
    #expect(model.updateID == harness.entry)
    await model.saveLogin()
    #expect(harness.results.count == 1)
    try harness.saved { (vault: Vault, entries: [EntrySummary]) throws in
        #expect(entries.count == 1)
        try #expect(text(vault, harness.entry, "Password") == "changed")
        try #expect(text(vault, harness.entry, "URL") == "https://example.com/login")
        try #expect(vault.entryHistory(id: harness.entry).count == 1)
        try #expect(String(decoding: vault.revealHistory(id: harness.entry, index: 0, field: "Password"), as: UTF8.self) == "old-one")
    }
}

@MainActor
@Test func aKnownLoginIsNotSavedAgain() async throws {
    let harness = try LoginHarness()
    let before = try Data(contentsOf: harness.url)
    await harness.start(user: "alice", password: "old-one")
    #expect(harness.results == [.passwordSaved(identity: nil)])
    #expect(try Data(contentsOf: harness.url) == before)
}

@MainActor
@Test func aFailedSaveTellsNobodyAndARetrySavesOnce() async throws {
    let harness = try LoginHarness(files: FakeAutoFillFiles(failVerify: true))
    let before = try Data(contentsOf: harness.url)
    await harness.start(user: "bob", password: "fresh")
    let model = harness.model
    await model.saveLogin()
    #expect(harness.results.isEmpty)
    #expect(model.failure == .saveFailed(.writeFailed))
    #expect(model.loginApplied)
    let made = model.createdEntryID
    await model.saveLogin()
    #expect(model.createdEntryID == made)
    #expect(try Data(contentsOf: harness.url) == before)
    model.cancel()
    #expect(harness.failures == [.saveFailed(.writeFailed)])
    #expect(harness.results.isEmpty)
    #expect(model.newLogin == nil)
}

@MainActor
@Test func anotherAppsChangeIsMergedIntoTheSave() async throws {
    let harness = try LoginHarness()
    await harness.start(user: "bob", password: "fresh")
    // Another device adds an entry while the page is open.
    let other = try Vault.open(
        bytes: Data(contentsOf: harness.url), credentials: .password(filePassword), cancel: nil)
    let id = try #require(
        try other.apply(.addEntry(groupId: harness.group), now: testNow).createdId)
    try other.apply(
        .editEntry(entryId: id, changes: [.setField(name: "UserName", value: "carol", protect: nil)]),
        now: testNow)
    try other.save(options: SaveOptions(allowUpgrade: false, renewKdfSeed: true), cancel: nil)
        .write(to: harness.url)
    other.lock()
    await harness.model.saveLogin()
    #expect(harness.results.count == 1)
    try harness.saved { _, entries in
        #expect(Set(entries.compactMap(\.userName)) == ["Alice", "bob", "carol"])
    }
}

@Test func saveRequestsNameTheEntryAndPrintNothing() {
    let app = PasswordSaveRequest(site: nil, name: "Bank App", userName: "sentinel-user", password: "sentinel-pw")
    #expect(app.title == "Bank App")
    #expect(app.url == "")
    #expect(!"\(app)".contains("sentinel") && !String(reflecting: app).contains("sentinel"))
    let domain = PasswordSaveRequest(
        site: AutoFillService(identifier: "example.com", isURL: false), userName: "", password: "x")
    #expect(domain.title == "example.com")
    #expect(domain.url == "https://example.com")
    let port = PasswordSaveRequest(
        site: AutoFillService(identifier: "http://localhost:8080/a?b=c", isURL: true), userName: "", password: "x")
    #expect(port.url == "http://localhost:8080")
}

/// The two pages people see on the iPhone when they keep a login, at a phone's width.
@MainActor
@Test func theLoginFormDraws() async throws {
    for (user, name) in [("bob", "new"), ("alice", "update")] {
        let harness = try LoginHarness()
        await harness.start(user: user, password: "changed")
        for scheme in [ColorScheme.light, .dark] {
            _ = try Snapshot.write(
                AutoFillLoginForm(model: harness.model),
                name: "autofill-login-\(name)-\(scheme == .dark ? "dark" : "light")",
                size: CGSize(width: 400, height: 520), colorScheme: scheme, mode: .hostingView)
        }
    }
}
