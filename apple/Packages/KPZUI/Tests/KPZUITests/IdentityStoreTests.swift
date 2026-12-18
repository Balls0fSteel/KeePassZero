// The opt-in identity store (M6 part D): mapping to the system's identities, the union of
// the open and remembered databases, turning it off, removing a recent, and the extension
// being off. Against a fake store and real fixtures; nothing touches the system store.

import AuthenticationServices
import Foundation
import KPZCore
import KPZPlatform
import Synchronization
import Testing

@testable import KPZUI

final class FakeIdentityStore: IdentityStoring {
    struct State {
        var enabled = true
        var replaced: [[StoredIdentity]] = []
        var removals = 0
    }
    let state = Mutex(State())
    var replaced: [[StoredIdentity]] { state.withLock { $0.replaced } }
    var removals: Int { state.withLock { $0.removals } }
    func setEnabled(_ value: Bool) { state.withLock { $0.enabled = value } }
    func isEnabled() async -> Bool { state.withLock { $0.enabled } }
    func replaceAll(_ identities: [StoredIdentity]) async throws {
        state.withLock { $0.replaced.append(identities) }
    }
    func removeAll() async throws { state.withLock { $0.removals += 1 } }
}

@MainActor
private func identityApp(enabled: Bool = true) -> (TestApp, FakeIdentityStore) {
    let test = TestApp()
    let fake = FakeIdentityStore()
    test.app.identitySync.store = fake
    if enabled { test.app.settings.identityStoreEnabled = true }
    return (test, fake)
}

@MainActor
private func settle(_ test: TestApp, _ fake: FakeIdentityStore, pushes: Int) async {
    _ = await waitFor { fake.replaced.count >= pushes ? true : nil }
    await test.app.identitySync.flush()
}

// MARK: - Mapping

@Test func mappingGivesEachKindItsSystemIdentity() throws {
    let db = UUID()
    func stored(_ kind: IdentityKind, _ service: String, id: Data? = nil, handle: Data? = nil)
        -> StoredIdentity
    {
        StoredIdentity(
            database: db,
            record: IdentityRecord(
                entryId: "e1", kind: kind, service: service, userName: "alice", credentialId: id,
                userHandle: handle))
    }
    let expectedID = CredentialRecordID(database: db, entry: "e1").string

    let domain = try #require(
        IdentityMapping.identity(stored(.password, "example.com")) as? ASPasswordCredentialIdentity)
    #expect(domain.serviceIdentifier.type == .domain)
    #expect(domain.serviceIdentifier.identifier == "example.com")
    #expect(domain.user == "alice")
    #expect(domain.recordIdentifier == expectedID)

    let url = try #require(
        IdentityMapping.identity(stored(.password, "https://example.com/login"))
            as? ASPasswordCredentialIdentity)
    #expect(url.serviceIdentifier.type == .URL)
    let path = try #require(
        IdentityMapping.identity(stored(.password, "example.com/login"))
            as? ASPasswordCredentialIdentity)
    #expect(path.serviceIdentifier.identifier == "https://example.com/login")

    let code = try #require(
        IdentityMapping.identity(stored(.oneTimeCode, "example.com"))
            as? ASOneTimeCodeCredentialIdentity)
    #expect(code.label == "alice")
    #expect(code.recordIdentifier == expectedID)

    let passkey = try #require(
        IdentityMapping.identity(
            stored(.passkey, "example.com", id: Data([1, 2]), handle: Data([3])))
            as? ASPasskeyCredentialIdentity)
    #expect(passkey.relyingPartyIdentifier == "example.com")
    #expect(passkey.userName == "alice")
    #expect(passkey.credentialID == Data([1, 2]))
    #expect(passkey.userHandle == Data([3]))
    #expect(passkey.recordIdentifier == expectedID)
    #expect(CredentialRecordID(try #require(passkey.recordIdentifier))?.database == db)

    // No site, or a passkey without its ids: nothing to offer.
    #expect(IdentityMapping.identity(stored(.password, "  ")) == nil)
    #expect(IdentityMapping.identity(stored(.passkey, "example.com")) == nil)
}

// MARK: - Sync

@MainActor
@Test func unlockHandsOverIdentitiesWithoutAnySecret() async throws {
    let (test, fake) = identityApp()
    let session = await test.unlocked(otpFixture, password: otpPassword)
    await settle(test, fake, pushes: 1)
    let pushed = try #require(fake.replaced.last)
    #expect(!pushed.isEmpty)
    #expect(pushed.contains { $0.record.kind == .oneTimeCode })
    #expect(pushed.allSatisfy { $0.database == session.id })

    // Compare against everything the database holds: only service, user name and ids appear.
    let vault = try Vault.open(
        bytes: Data(contentsOf: fixtureURL(otpFixture)), credentials: .password(otpPassword),
        cancel: nil)
    defer { vault.lock() }
    let everything = pushed.map { "\($0)" }.joined(separator: "\n")
    for stored in pushed {
        let detail = try vault.entry(id: stored.record.entryId)
        let secret = String(decoding: try vault.reveal(id: stored.record.entryId, field: "Password"), as: UTF8.self)
        if !secret.isEmpty, secret != stored.record.userName, secret != stored.record.service {
            #expect(!everything.contains(secret))
        }
        for field in ["otp", "TimeOtp-Secret-Base32"] {
            let seed = String(decoding: (try? vault.reveal(id: stored.record.entryId, field: field)) ?? Data(), as: UTF8.self)
            if !seed.isEmpty { #expect(!everything.contains(seed)) }
        }
        if let notes = detail.notes, !notes.isEmpty, notes != stored.record.userName {
            #expect(!everything.contains(notes))
        }
        #expect(stored.record.userName == (detail.userName ?? "") || stored.record.kind != .password)
    }
}

@MainActor
@Test func settingOffByDefaultMeansNoCalls() async {
    let (test, fake) = identityApp(enabled: false)
    _ = await test.unlocked()
    await test.app.identitySync.flush()
    #expect(fake.replaced.isEmpty)
    #expect(fake.removals == 0)
    #expect(test.defaults.data(forKey: IdentityStoreSync.recordsKey) == nil)
}

@MainActor
@Test func theUnionCoversEveryDatabaseAndSurvivesALock() async throws {
    let (test, fake) = identityApp()
    let first = await test.unlocked(fastFixture, password: fastPassword)
    await settle(test, fake, pushes: 1)
    let second = await test.unlocked(otpFixture, password: otpPassword)
    await settle(test, fake, pushes: 2)
    // Both parts are kept (a database with no site entries has an empty one).
    #expect(Set(test.app.identitySync.parts.keys) == [first.id, second.id])
    #expect(Set(try #require(fake.replaced.last).map(\.database)) == [second.id])

    // Locking keeps the parts: unlocking the first again replaces only its part.
    second.lock()
    first.lock()
    first.unlockForm.password = fastPassword
    await first.unlock()
    await settle(test, fake, pushes: 3)
    #expect(Set(try #require(fake.replaced.last).map(\.database)) == [second.id])

    // A new app over the same defaults remembers the parts.
    let reread = IdentityStoreSync(settings: test.app.settings, store: fake)
    #expect(Set(reread.parts.keys) == [first.id, second.id])
}

@MainActor
@Test func turningTheSettingOffRemovesEverything() async throws {
    let (test, fake) = identityApp()
    _ = await test.unlocked()
    await settle(test, fake, pushes: 1)
    #expect(test.defaults.data(forKey: IdentityStoreSync.recordsKey) != nil)
    test.app.settings.identityStoreEnabled = false
    await test.app.identitySync.flush()
    #expect(fake.removals == 1)
    #expect(test.defaults.data(forKey: IdentityStoreSync.recordsKey) == nil)
    #expect(!test.app.identitySync.hasParts)
}

@MainActor
@Test func turningTheSettingOnHandsOverTheUnlockedDatabases() async throws {
    let (test, fake) = identityApp(enabled: false)
    let session = await test.unlocked()
    test.app.settings.identityStoreEnabled = true
    await settle(test, fake, pushes: 1)
    #expect(try #require(fake.replaced.last).allSatisfy { $0.database == session.id })
    #expect(test.app.identitySync.hasParts)
}

@MainActor
@Test func removingARecentDropsItsPart() async throws {
    let (test, fake) = identityApp()
    let first = await test.unlocked(fastFixture, password: fastPassword)
    let second = await test.unlocked(otpFixture, password: otpPassword)
    await settle(test, fake, pushes: 2)
    test.app.removeRecent(id: first.id)
    await settle(test, fake, pushes: 3)
    #expect(Set(try #require(fake.replaced.last).map(\.database)) == [second.id])
    #expect(test.app.identitySync.parts[first.id] == nil)
    // Still open in its tab: its next save or unlock does not bring the part back.
    await first.refreshIdentities()
    await test.app.identitySync.flush()
    #expect(test.app.identitySync.parts[first.id] == nil)
    #expect(fake.replaced.count == 3)
    // Turning the recent list off drops the rest.
    test.app.settings.recentListEnabled = false
    await test.app.identitySync.flush()
    #expect(fake.removals == 1)
    #expect(!test.app.identitySync.hasParts)
}

@MainActor
@Test func nothingIsPushedWhileOurExtensionIsOff() async {
    let (test, fake) = identityApp()
    fake.setEnabled(false)
    _ = await test.unlocked(otpFixture, password: otpPassword)
    await test.app.identitySync.flush()
    try? await Task.sleep(for: .milliseconds(100))
    await test.app.identitySync.flush()
    #expect(fake.replaced.isEmpty)
}

@MainActor
@Test func aDatabaseTrimmedOffTheRecentListLosesItsPart() async throws {
    let (test, fake) = identityApp()
    let first = await test.unlocked(otpFixture, password: otpPassword)
    await settle(test, fake, pushes: 1)
    #expect(test.app.identitySync.parts[first.id] != nil)
    // Ten more databases push the first one off the end of the list (limit 10).
    let folder = FileManager.default.temporaryDirectory.appending(
        path: "KPZUITests-trim-\(UUID().uuidString)", directoryHint: .isDirectory)
    for index in 0..<10 {
        test.app.open(url: folder.appending(path: "db\(index).kdbx"))
    }
    #expect(!test.app.recents.contains(id: first.id))
    #expect(test.app.identitySync.parts[first.id] == nil)
    await test.app.identitySync.flush()
    // Open in its tab, it gets none back.
    await first.refreshIdentities()
    #expect(test.app.identitySync.parts[first.id] == nil)
}

@MainActor
@Test func nothingIsKeptWhileTheRecentListIsOff() async {
    let (test, fake) = identityApp()
    test.app.settings.recentListEnabled = false
    let session = await test.unlocked(otpFixture, password: otpPassword)
    await session.refreshIdentities()
    await test.app.identitySync.flush()
    #expect(!test.app.identitySync.hasParts)
    #expect(fake.replaced.isEmpty)
}

@MainActor
@Test func aPasskeyMergedInFromElsewhereReachesTheIdentityStore() async throws {
    let folder = FileManager.default.temporaryDirectory.appending(
        path: "KPZUITests-merge-\(UUID().uuidString)", directoryHint: .isDirectory)
    try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
    defer { try? FileManager.default.removeItem(at: folder) }
    let url = folder.appending(path: "db.kdbx")
    try FileManager.default.copyItem(at: fixtureURL(fastFixture), to: url)
    let (test, fake) = identityApp()
    test.app.services.backupStore = { BackupStore(root: folder.appending(path: "Backups")) }
    test.app.settings.autoSave = false
    let session = test.app.open(url: url)
    session.unlockForm.password = fastPassword
    await session.unlock()
    await settle(test, fake, pushes: 1)
    #expect(test.app.identitySync.parts[session.id]?.contains { $0.kind == .passkey } != true)

    // The AutoFill extension (another process) saves a new passkey to the file.
    let other = try Vault.open(
        bytes: Data(contentsOf: url), credentials: .password(fastPassword), cancel: nil)
    let root = try other.info().rootGroupId
    _ = try other.apply(
        .createPasskey(
            groupId: root, entryId: nil, rpId: "merge.example", userName: "dana",
            userHandle: Data("dana".utf8)),
        now: .now)
    try other.save(options: SaveOptions(allowUpgrade: false, renewKdfSeed: false), cancel: nil)
        .write(to: url)
    other.lock()

    try await #require(session.editor).fileChangedElsewhere()
    let part = await waitFor {
        test.app.identitySync.parts[session.id]?.first { $0.kind == .passkey }
    }
    #expect(part?.service == "merge.example")
    #expect(part?.userName == "dana")
    session.lock()
}
