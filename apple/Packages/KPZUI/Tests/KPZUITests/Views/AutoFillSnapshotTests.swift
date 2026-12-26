// Headless snapshots of the AutoFill sheet (M6): the database list, the unlock form, the
// sign-in list with passkeys and the registration form, light, at the sheet's size.
// Written to $KPZ_SNAPSHOT_DIR (never into the repository). Demo data only.

import Foundation
import KPZCore
import KPZPlatform
import SwiftUI
import Testing

@testable import KPZUI

private let demoPassword = "demo-autofill-pw"
private let demoNow = Date(unixSeconds: 1_765_000_000)
private let sheetSize = CGSize(width: 480, height: 440)

/// A demo database in a temporary folder: two passkeys and a login for example.test.
@MainActor
private func demoDatabase() throws -> (folder: URL, recent: RecentDatabase) {
    let folder = FileManager.default.temporaryDirectory.appending(
        path: "KPZUISnapshots-autofill-\(UUID().uuidString)", directoryHint: .isDirectory)
    try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
    let url = folder.appending(path: "demo.kdbx")
    let vault = try Vault.create(
        settings: NewVaultSettings(name: "Demo", kdf: .aesKdf(rounds: 10)),
        credentials: .password(demoPassword), now: demoNow)
    defer { vault.lock() }
    let root = try vault.info().rootGroupId
    for user in ["demo-alice", "demo-bob"] {
        let made = try vault.apply(
            .createPasskey(
                groupId: root, entryId: nil, rpId: "example.test", userName: user,
                userHandle: Data(user.utf8)),
            now: demoNow)
        let id = try #require(made.createdId)
        try vault.apply(
            .editEntry(
                entryId: id, changes: [.setField(name: "Title", value: "Demo Site", protect: nil)]),
            now: demoNow)
    }
    let login = try #require(try vault.apply(.addEntry(groupId: root), now: demoNow).createdId)
    try vault.apply(
        .editEntry(
            entryId: login,
            changes: [
                .setField(name: "Title", value: "Demo Site Login", protect: nil),
                .setField(name: "UserName", value: "demo-alice", protect: nil),
                .setField(name: "Password", value: "demo-secret", protect: nil),
                .setField(name: "URL", value: "https://example.test/login", protect: nil),
            ]),
        now: demoNow)
    _ = try vault.apply(.addGroup(parentId: root, name: "Demo Group"), now: demoNow)
    try vault.save(options: SaveOptions(allowUpgrade: false, renewKdfSeed: true), cancel: nil)
        .write(to: url)
    let path = Data(url.path.utf8)
    return (
        folder,
        RecentDatabase(
            displayName: "Demo Passwords", bookmark: path, shared: SharedFileReference(plain: path))
    )
}

@MainActor
private func demoModel(_ recent: RecentDatabase, extra: [RecentDatabase] = []) -> AutoFillModel {
    let suite = "KPZUISnapshots.autofill.\(UUID().uuidString)"
    let defaults = UserDefaults(suiteName: suite)!
    defaults.removePersistentDomain(forName: suite)
    return AutoFillModel(
        settings: AppSettings(defaults: defaults), databases: [recent] + extra,
        quickUnlockStore: InMemoryQuickUnlockStore(isAvailable: false),
        quickUnlockClient: CoreQuickUnlockClient(), files: FakeAutoFillFiles(), now: { demoNow })
}

@MainActor
private func write(_ model: AutoFillModel, _ name: String) throws {
    let url = try Snapshot.write(
        AutoFillView(model: model), name: name, size: sheetSize, colorScheme: .light,
        mode: .hostingView)
    #expect(FileManager.default.fileExists(atPath: url.path))
}

private let clientDataHash = Data(repeating: 7, count: 32)

@MainActor
@Test func autoFillSheetSnapshots() async throws {
    let (folder, recent) = try demoDatabase()
    defer { try? FileManager.default.removeItem(at: folder) }
    let second = RecentDatabase(
        displayName: "Demo Work", bookmark: Data([1]), shared: SharedFileReference(plain: Data([1])))
    let assertion = PasskeyAssertionRequest(
        relyingParty: "example.test", clientDataHash: clientDataHash)

    // The database list (two databases), for a passkey sign-in.
    let list = demoModel(recent, extra: [second])
    list.beginPasskeyAssertion(assertion)
    #expect(list.phase == .choosing)
    try write(list, "autofill-databases-light")

    // The unlock form.
    list.select(recent)
    try write(list, "autofill-unlock-light")

    // The sign-in list: passkeys first, then the site's password.
    list.unlockForm.password = demoPassword
    await list.unlock()
    #expect(list.passkeys.count == 2)
    try write(list, "autofill-passkeys-light")

    // The site accepts none of the database's passkeys.
    let unaccepted = demoModel(recent, extra: [second])
    unaccepted.beginPasskeyAssertion(
        PasskeyAssertionRequest(
            relyingParty: "example.test", clientDataHash: clientDataHash,
            allowedCredentials: [Data(repeating: 9, count: 32)]))
    unaccepted.select(recent)
    unaccepted.unlockForm.password = demoPassword
    await unaccepted.unlock()
    #expect(unaccepted.hasOnlyUnacceptedPasskeys)
    try write(unaccepted, "autofill-passkeys-unaccepted-light")

    // The registration form.
    let register = demoModel(recent)
    register.beginPasskeyRegistration(
        PasskeyRegistrationRequest(
            relyingParty: "example.test", userName: "", userHandle: Data("demo-new".utf8),
            clientDataHash: clientDataHash, supportedAlgorithms: [-7]))
    register.unlockForm.password = demoPassword
    await register.unlock()
    #expect(register.phase == .unlocked)
    try write(register, "autofill-registration-light")

    // A login to save: the entry it updates, and a new one.
    for (user, name) in [("demo-alice", "autofill-login-update-light"), ("demo-carol", "autofill-login-new-light")] {
        let login = demoModel(recent)
        login.beginPasswordSaving(PasswordSaveRequest(
            site: AutoFillService(identifier: "https://example.test/join", isURL: true),
            userName: user, password: "demo-new"))
        login.unlockForm.password = demoPassword
        await login.unlock()
        #expect(login.phase == .unlocked)
        try write(login, name)
    }

    // A refusal for one database, with "Other Database".
    let refused = demoModel(recent, extra: [second])
    refused.beginPasskeyRegistration(
        PasskeyRegistrationRequest(
            relyingParty: "example.test", userName: "demo-alice",
            userHandle: Data("demo-alice".utf8), clientDataHash: clientDataHash,
            supportedAlgorithms: [-7], excludedCredentials: []))
    refused.select(recent)
    refused.unlockForm.password = demoPassword
    await refused.unlock()
    try write(refused, "autofill-registration-ready-two-databases-light")

    // Recent list off.
    let suite = "KPZUISnapshots.autofill-off.\(UUID().uuidString)"
    let defaults = UserDefaults(suiteName: suite)!
    defer { defaults.removePersistentDomain(forName: suite) }
    let settings = AppSettings(defaults: defaults)
    settings.recentListEnabled = false
    let off = AutoFillModel(
        settings: settings, databases: [], quickUnlockStore: InMemoryQuickUnlockStore(),
        quickUnlockClient: CoreQuickUnlockClient(), files: FakeAutoFillFiles(), now: { demoNow })
    off.begin(mode: .password, services: [])
    try write(off, "autofill-recent-list-off-light")
}
