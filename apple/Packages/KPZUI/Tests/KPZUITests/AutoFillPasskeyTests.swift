// Passkeys in the AutoFill extension's model (M6 part C): the sign-in list (relying party,
// allowed credentials), the signature handed to the system (checked with CryptoKit), the
// identity-store target, and registration, which completes only after the safe save
// reached the file: a failed save completes nothing and leaves the file as it was.

import CryptoKit
import Foundation
import KPZCore
import KPZPlatform
import Testing

@testable import KPZUI

private let passkeyPassword = "passkey-fixture-pw"
private let testNow = Date(unixSeconds: 1_700_000_000)

/// A throwaway database in a temporary folder: a password entry for example.com, two
/// passkeys for example.com and one for other.org.
private struct PasskeyDatabase {
    let folder: URL
    let url: URL
    /// Entry id and registration answer (credential id, authenticator data with the public
    /// key) of each passkey.
    let first: (entry: String, answer: PasskeyRegistration)
    let second: (entry: String, answer: PasskeyRegistration)
    let other: (entry: String, answer: PasskeyRegistration)
    let passwordEntry: String

    init() throws {
        folder = FileManager.default.temporaryDirectory.appending(
            path: "KPZUITests-passkeys-\(UUID().uuidString)", directoryHint: .isDirectory)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        url = folder.appending(path: "passkeys.kdbx")
        let vault = try Vault.create(
            settings: NewVaultSettings(name: "Passkeys", kdf: .aesKdf(rounds: 10)),
            credentials: .password(passkeyPassword), now: testNow)
        let root = try vault.info().rootGroupId

        func passkey(_ rp: String, _ user: String) throws -> (String, PasskeyRegistration) {
            let made = try vault.apply(
                .createPasskey(
                    groupId: root, entryId: nil, rpId: rp, userName: user,
                    userHandle: Data(user.utf8)),
                now: testNow)
            let id = try #require(made.createdId)
            return (id, try vault.passkeyRegistration(entryId: id))
        }
        first = try passkey("example.com", "alice")
        second = try passkey("example.com", "bob")
        other = try passkey("other.org", "carol")

        let added = try vault.apply(.addEntry(groupId: root), now: testNow)
        passwordEntry = try #require(added.createdId)
        try vault.apply(
            .editEntry(
                entryId: passwordEntry,
                changes: [
                    .setField(name: "Title", value: "Example login", protect: nil),
                    .setField(name: "UserName", value: "alice", protect: nil),
                    .setField(name: "Password", value: "sentinel-pk-pw", protect: nil),
                    .setField(name: "URL", value: "https://example.com/login", protect: nil),
                ]),
            now: testNow)
        try vault.save(options: SaveOptions(allowUpgrade: false, renewKdfSeed: true), cancel: nil)
            .write(to: url)
        vault.lock()
    }

    func bytes() throws -> Data { try Data(contentsOf: url) }

    func open() throws -> Vault {
        try Vault.open(bytes: bytes(), credentials: .password(passkeyPassword), cancel: nil)
    }

    func remove() { try? FileManager.default.removeItem(at: folder) }
}

@MainActor
private final class PasskeyHarness {
    let database: PasskeyDatabase
    let model: AutoFillModel
    let recent: RecentDatabase
    let settings: AppSettings
    let backups: BackupStore
    var results: [AutoFillResult] = []
    var cancels = 0
    var failures: [AutoFillFailure] = []

    init(files: FakeAutoFillFiles = FakeAutoFillFiles()) throws {
        database = try PasskeyDatabase()
        let suite = "KPZUITests.autofill-passkeys.\(UUID().uuidString)"
        let defaults = UserDefaults(suiteName: suite)!
        defaults.removePersistentDomain(forName: suite)
        settings = AppSettings(defaults: defaults)
        let path = Data(database.url.path.utf8)
        recent = RecentDatabase(
            displayName: "Passkeys", bookmark: path, shared: SharedFileReference(plain: path))
        let backups = BackupStore(root: database.folder.appending(path: "Backups"))
        self.backups = backups
        model = AutoFillModel(
            settings: settings, databases: [recent],
            quickUnlockStore: InMemoryQuickUnlockStore(isAvailable: false),
            quickUnlockClient: CoreQuickUnlockClient(), files: files, now: { testNow },
            backupStore: { backups })
        model.onComplete = { [unowned self] in self.results.append($0) }
        model.onCancel = { [unowned self] in self.cancels += 1 }
        model.onFail = { [unowned self] in self.failures.append($0) }
    }

    func unlock() async {
        model.unlockForm.password = passkeyPassword
        await model.unlock()
    }

    deinit { database.remove() }
}

private let clientDataHash = Data(SHA256.hash(data: Data("client data".utf8)))

private func registration(
    rp: String = "new.example", user: String = "dave", algorithms: [Int] = [-7, -257],
    excluded: [Data] = []
) -> PasskeyRegistrationRequest {
    PasskeyRegistrationRequest(
        relyingParty: rp, userName: user, userHandle: Data("handle-\(user)".utf8),
        clientDataHash: clientDataHash, supportedAlgorithms: algorithms,
        excludedCredentials: excluded)
}

/// The P-256 public key in the attested credential data of `authenticatorData`: the COSE
/// key's x (-2) and y (-3) coordinates, each a 32-byte byte string.
private func publicKey(in authenticatorData: Data) throws -> P256.Signing.PublicKey {
    let bytes = [UInt8](authenticatorData)
    // rpIdHash 32, flags 1, counter 4, AAGUID 16, credential id length 2.
    let idLength = Int(bytes[53]) << 8 | Int(bytes[54])
    let cose = Array(bytes[(55 + idLength)...])
    func coordinate(_ label: UInt8) throws -> [UInt8] {
        for i in 0..<(cose.count - 34) where cose[i] == label && cose[i + 1] == 0x58 && cose[i + 2] == 0x20 {
            return Array(cose[(i + 3)..<(i + 35)])
        }
        throw VaultError.InvalidArgument
    }
    return try P256.Signing.PublicKey(rawRepresentation: coordinate(0x21) + coordinate(0x22))
}

// MARK: - Pure parts

@Test func passkeyFilterKeepsTheRelyingPartyAndTheAllowedIDs() {
    let a = PasskeyInfo(entryId: "a", credentialId: Data([1]), userName: "", userHandle: Data(), rpId: "Example.com")
    let b = PasskeyInfo(entryId: "b", credentialId: Data([2]), userName: "", userHandle: Data(), rpId: "example.com")
    let c = PasskeyInfo(entryId: "c", credentialId: Data([3]), userName: "", userHandle: Data(), rpId: "other.org")
    #expect(PasskeyFilter.offered([a, b, c], relyingParty: "example.com", allowed: []).map(\.entryId) == ["a", "b"])
    #expect(PasskeyFilter.offered([a, b, c], relyingParty: "EXAMPLE.com", allowed: [Data([2]), Data([3])]).map(\.entryId) == ["b"])
    #expect(PasskeyFilter.offered([a, b, c], relyingParty: "example.com", allowed: [Data([9])]).isEmpty)
    #expect(PasskeyFilter.holdsExcluded([a, b], excluded: [Data([2])]))
    #expect(!PasskeyFilter.holdsExcluded([a, b], excluded: [Data([3])]))
}

@Test func registrationRequestsAcceptES256OnlyWhenListed() {
    #expect(registration(algorithms: [-7]).acceptsES256)
    #expect(registration(algorithms: []).acceptsES256)
    #expect(!registration(algorithms: [-257, -8]).acceptsES256)
}

@Test func passkeyResultsPrintRedacted() throws {
    let assertion = PasskeyAssertion(
        credentialId: Data([1]), authenticatorData: Data([2]), signature: Data([3]),
        userHandle: Data("sentinel-handle".utf8))
    let result = AutoFillResult.passkeyAssertion(
        relyingParty: "example.com", clientDataHash: clientDataHash, assertion: assertion)
    #expect(!"\(result)".contains("example.com"))
    #expect(!String(reflecting: result).contains("example.com"))
}

// MARK: - Sign-in

@MainActor
@Test func signInListsTheRelyingPartysPasskeysThenItsPasswords() async throws {
    let harness = try PasskeyHarness()
    let model = harness.model
    model.beginPasskeyAssertion(
        PasskeyAssertionRequest(relyingParty: "example.com", clientDataHash: clientDataHash))
    #expect(model.phase == .locked)
    await harness.unlock()
    #expect(model.phase == .unlocked)
    #expect(model.passkeys.map(\.userName) == ["alice", "bob"])
    #expect(model.passkeys.allSatisfy { $0.relyingParty == "example.com" })
    #expect(model.suggested.map(\.id) == [harness.database.passwordEntry])
    #expect(model.others.isEmpty)

    // Search narrows both lists and shows other entries.
    model.searchText = "bob"
    #expect(model.passkeys.map(\.userName) == ["bob"])
    model.searchText = ""

    // A password picked in a passkey sign-in fills as a password.
    model.choose(try #require(model.suggested.first))
    #expect(harness.results == [.password(user: "alice", password: "sentinel-pk-pw")])
    #expect(!model.isUnlocked)
}

@MainActor
@Test func signInOffersOnlyAllowedCredentials() async throws {
    let harness = try PasskeyHarness()
    let wanted = harness.database.second.answer.credentialId
    harness.model.beginPasskeyAssertion(
        PasskeyAssertionRequest(
            relyingParty: "example.com", clientDataHash: clientDataHash,
            allowedCredentials: [wanted, harness.database.other.answer.credentialId]))
    await harness.unlock()
    #expect(harness.model.passkeys.map(\.id) == [harness.database.second.entry])
    // A passkey outside the allowed list is never signed, even when asked by id.
    #expect(harness.model.fill(entryID: harness.database.first.entry) == nil)
    #expect(harness.model.fill(entryID: harness.database.other.entry) == nil)
}

@MainActor
@Test func choosingAPasskeyGivesAValidES256Signature() async throws {
    let harness = try PasskeyHarness()
    harness.model.beginPasskeyAssertion(
        PasskeyAssertionRequest(relyingParty: "example.com", clientDataHash: clientDataHash))
    await harness.unlock()
    let row = try #require(harness.model.passkeys.first { $0.userName == "alice" })
    harness.model.choose(row)

    guard case .passkeyAssertion(let rp, let hash, let assertion) = try #require(harness.results.first)
    else {
        Issue.record("not a passkey assertion")
        return
    }
    #expect(rp == "example.com")
    #expect(hash == clientDataHash)
    #expect(assertion.credentialId == harness.database.first.answer.credentialId)
    #expect(assertion.userHandle == Data("alice".utf8))
    let key = try publicKey(in: harness.database.first.answer.authenticatorData)
    let signature = try P256.Signing.ECDSASignature(derRepresentation: assertion.signature)
    #expect(key.isValidSignature(signature, for: assertion.authenticatorData + clientDataHash))
    // The signature covers this request only.
    #expect(!key.isValidSignature(signature, for: assertion.authenticatorData + Data(count: 32)))
    // rpIdHash is SHA-256 of the relying party id.
    #expect(assertion.authenticatorData.prefix(32) == Data(SHA256.hash(data: Data("example.com".utf8))))
    #expect(!harness.model.isUnlocked)
}

@MainActor
@Test func anIdentityStoreRecordSignsInRightAfterTheUnlock() async throws {
    let harness = try PasskeyHarness()
    let target = CredentialRecordID(database: harness.recent.id, entry: harness.database.second.entry)
    harness.model.beginPasskeyAssertion(
        PasskeyAssertionRequest(
            relyingParty: "example.com", clientDataHash: clientDataHash,
            allowedCredentials: [harness.database.second.answer.credentialId]),
        target: target)
    #expect(harness.model.selected?.id == harness.recent.id)
    await harness.unlock()
    guard case .passkeyAssertion(_, _, let assertion) = try #require(harness.results.first) else {
        Issue.record("not a passkey assertion")
        return
    }
    #expect(assertion.credentialId == harness.database.second.answer.credentialId)
    #expect(!harness.model.isUnlocked)
}

@MainActor
@Test func aStaleIdentityStoreRecordLeavesTheListWithAMessage() async throws {
    let harness = try PasskeyHarness()
    // The record names the first passkey, but the system offered the second one's id.
    let target = CredentialRecordID(database: harness.recent.id, entry: harness.database.first.entry)
    harness.model.beginPasskeyAssertion(
        PasskeyAssertionRequest(
            relyingParty: "example.com", clientDataHash: clientDataHash,
            allowedCredentials: [harness.database.second.answer.credentialId]),
        target: target)
    await harness.unlock()
    #expect(harness.results.isEmpty)
    #expect(harness.model.isUnlocked)
    #expect(harness.model.fillError != nil)
}

// MARK: - Registration

@MainActor
@Test func registrationSavesThePasskeyBeforeCompleting() async throws {
    let harness = try PasskeyHarness()
    harness.settings.backupCount = 3
    let before = try harness.database.bytes()
    harness.model.beginPasskeyRegistration(registration())
    await harness.unlock()
    #expect(harness.model.phase == .unlocked)
    let root = try harness.database.open().info().rootGroupId
    #expect(harness.model.groupID == root)
    #expect(harness.model.groups.contains { $0.id == root })

    await harness.model.registerPasskey()
    #expect(harness.model.failure == nil)
    guard
        case .passkeyRegistration(let rp, let hash, let answer, let identity) = try #require(
            harness.results.first)
    else {
        Issue.record("not a passkey registration")
        return
    }
    #expect(rp == "new.example")
    #expect(hash == clientDataHash)
    #expect(identity.record.database == harness.recent.id)
    #expect(identity.credentialID == answer.credentialId)
    #expect(identity.userName == "dave")
    #expect(!harness.model.isUnlocked)

    // The file holds the passkey: a fresh open finds it, with the same credential id, and
    // it signs.
    let reopened = try harness.database.open()
    let saved = try reopened.passkeys(rpId: "new.example")
    #expect(saved.map(\.credentialId) == [answer.credentialId])
    #expect(saved.first?.entryId == identity.record.entry)
    let signed = try reopened.passkeyAssert(
        entryId: identity.record.entry, clientDataHash: clientDataHash, nowUnix: testNow.unixSeconds)
    let key = try publicKey(in: answer.authenticatorData)
    #expect(
        key.isValidSignature(
            try P256.Signing.ECDSASignature(derRepresentation: signed.signature),
            for: signed.authenticatorData + clientDataHash))
    // The earlier passkeys are still there, and the replaced file was backed up as it was.
    #expect(try reopened.passkeys(rpId: "example.com").count == 2)
    let kept = try harness.backups.list(key: harness.recent.id.uuidString)
    #expect(kept.count == 1)
    #expect(try harness.backups.restore(kept[0], key: harness.recent.id.uuidString) == before)
}

@MainActor
@Test func aFailedSaveCompletesNothingAndLeavesTheFileAsItWas() async throws {
    let harness = try PasskeyHarness(files: FakeAutoFillFiles(failVerify: true))
    let before = try harness.database.bytes()
    harness.model.beginPasskeyRegistration(registration())
    await harness.unlock()
    await harness.model.registerPasskey()
    #expect(harness.results.isEmpty)
    #expect(harness.model.failure == .saveFailed(.writeFailed))
    #expect(harness.model.isUnlocked)  // the sheet stays, with the message and Try Again
    #expect(try harness.database.bytes() == before)
    #expect(try harness.database.open().passkeys(rpId: "new.example").isEmpty)

    // A second try makes no second passkey and fails the same way.
    await harness.model.registerPasskey()
    #expect(harness.results.isEmpty)
    #expect(try harness.database.bytes() == before)

    // Closing the sheet now reports a failure, not a cancel and not a success.
    harness.model.cancel()
    #expect(harness.failures == [.saveFailed(.writeFailed)])
    #expect(harness.cancels == 0)
    #expect(harness.results.isEmpty)
}

@MainActor
@Test func aFileChangedMeanwhileIsMergedBeforeTheSave() async throws {
    let harness = try PasskeyHarness()
    harness.model.beginPasskeyRegistration(registration())
    await harness.unlock()

    // Another app adds an entry after the extension read the file.
    let elsewhere = try harness.database.open()
    let root = try elsewhere.info().rootGroupId
    let added = try #require(try elsewhere.apply(.addEntry(groupId: root), now: testNow).createdId)
    try elsewhere.save(options: SaveOptions(allowUpgrade: false, renewKdfSeed: true), cancel: nil)
        .write(to: harness.database.url)
    elsewhere.lock()

    await harness.model.registerPasskey()
    #expect(harness.model.failure == nil)
    #expect(harness.results.count == 1)
    let reopened = try harness.database.open()
    #expect(try reopened.passkeys(rpId: "new.example").count == 1)
    #expect(try reopened.entries(matching: "").contains { $0.id == added })
}

@MainActor
@Test func anExcludedCredentialInTheDatabaseRefusesTheRegistration() async throws {
    let harness = try PasskeyHarness()
    let before = try harness.database.bytes()
    harness.model.beginPasskeyRegistration(
        registration(
            rp: "example.com", user: "alice",
            excluded: [Data([0, 1, 2]), harness.database.first.answer.credentialId]))
    await harness.unlock()
    #expect(harness.model.phase == .refused)
    #expect(harness.model.failure == .excludedCredential)
    #expect(!harness.model.isUnlocked)
    await harness.model.registerPasskey()  // nothing to do
    #expect(try harness.database.bytes() == before)
    harness.model.cancel()
    #expect(harness.failures == [.excludedCredential])
    #expect(harness.results.isEmpty)
}

@MainActor
@Test func anExcludedListWithoutOurCredentialsGoesOn() async throws {
    let harness = try PasskeyHarness()
    harness.model.beginPasskeyRegistration(
        registration(rp: "example.com", user: "erin", excluded: [Data([0, 1, 2])]))
    await harness.unlock()
    #expect(harness.model.phase == .unlocked)
    await harness.model.registerPasskey()
    #expect(harness.results.count == 1)
    #expect(try harness.database.open().passkeys(rpId: "example.com").count == 3)
}

@MainActor
@Test func aSiteWithoutES256IsRefusedBeforeAnyUnlock() async throws {
    let harness = try PasskeyHarness()
    harness.model.beginPasskeyRegistration(registration(algorithms: [-257, -8]))
    #expect(harness.model.phase == .refused)
    #expect(harness.model.failure == .unsupportedAlgorithm)
    #expect(harness.model.failure?.message.isEmpty == false)
    harness.model.cancel()
    #expect(harness.failures == [.unsupportedAlgorithm])
    #expect(harness.results.isEmpty)
}
