// KPZCore through the XCFramework: open a fixture, list, reveal, one-time code, edit,
// save, reopen, lock, and no secret in any snapshot (ROADMAP M3 "Done when").

import CryptoKit
import Foundation
import Testing

@testable import KPZCore

/// The repository's `tests/fixtures`, found from this file's path.
private func fixture(_ name: String) throws -> Data {
    var url = URL(filePath: #filePath)
    // This file, KPZCoreTests, Tests, KPZCore, Packages, apple.
    for _ in 0..<6 { url.deleteLastPathComponent() }
    return try Data(contentsOf: url.appending(path: "tests/fixtures/\(name)"))
}

/// KDBX 4.0, AES-KDF 10 rounds, password `demopass`: one entry `test entry` / `jdoe`
/// whose password is `hunter2`.
private let fast = "k40_aeskdf10_aes_pw.kdbx"
private let fastPassword = "demopass"
private let fastEntryPassword = "hunter2"

/// 2023-11-14T22:13:20Z.
private let now = Date(unixSeconds: 1_700_000_000)

private func openFast() throws -> Vault {
    try Vault.open(bytes: fixture(fast), credentials: .password(fastPassword))
}

// MARK: - No secrets in snapshots

/// Every `String` and `Data` reachable from `value` (records, arrays, optionals, enums).
private func leaves(of value: Any) -> [Data] {
    switch value {
    case let s as String: return [Data(s.utf8)]
    case let d as Data: return [d]
    default:
        return Mirror(reflecting: value).children.flatMap { leaves(of: $0.value) }
    }
}

private func expectNoSecret(
    _ value: Any, _ secret: String, _ what: String, sourceLocation: SourceLocation = #_sourceLocation
) {
    let needle = Data(secret.utf8)
    let found = leaves(of: value).contains { $0.range(of: needle) != nil }
    #expect(!found, "\(what) holds the secret", sourceLocation: sourceLocation)
    #expect(
        !String(describing: value).contains(secret), "\(what) prints the secret",
        sourceLocation: sourceLocation)
}

/// The walk itself must find a secret where one is.
@Test func leafWalkFindsNestedStrings() {
    let field = FieldInfo(name: "n", protected: false, sensitive: false, hasValue: true, value: "x-SECRET-x")
    #expect(leaves(of: [field]).contains { $0.range(of: Data("SECRET".utf8)) != nil })
}

// MARK: - Tests

@Test func opensListsAndReveals() throws {
    let vault = try openFast()
    let info = try vault.info()
    #expect(info.versionMajor == 4 && info.versionMinor == 0)
    #expect(info.cipher == .aes256)
    #expect(info.kdf == .aesKdf(rounds: 10))
    #expect(info.entryCount == 1)

    let entries = try vault.entries()
    try #require(entries.count == 1)
    let entry = entries[0]
    #expect(entry.title == "test entry")
    #expect(entry.userName == "jdoe")
    #expect(entry.hasPassword)

    let detail = try vault.entry(id: entry.id)
    let password = try #require(detail.fields.first { $0.name == "Password" })
    #expect(password.sensitive && password.hasValue && password.value == nil)

    #expect(try vault.reveal(id: entry.id, field: "Password") == Data(fastEntryPassword.utf8))
    #expect(try vault.revealString(id: entry.id, field: "UserName") == "jdoe")

    for (what, value) in [
        ("info", info as Any), ("groups", try vault.groups()), ("entries", entries), ("detail", detail),
    ] {
        expectNoSecret(value, fastEntryPassword, what)
        expectNoSecret(value, fastPassword, what)
    }
}

@Test func wrongPasswordIsWrongKey() throws {
    #expect(throws: VaultError.WrongKey) {
        try Vault.open(bytes: fixture(fast), credentials: .password("not it"))
    }
    #expect(throws: VaultError.NotKdbx) {
        try Vault.open(bytes: fixture("bad_random_data.kdbx"), credentials: .password("x"))
    }
}

@Test func cancelledTokenStopsTheKdf() throws {
    let token = CancelToken()
    let vault = try Vault.open(bytes: fixture(fast), credentials: .password(fastPassword), cancel: token)
    let bytes = try vault.save(cancel: token)
    token.cancel()
    #expect(token.isCancelled())
    #expect(throws: VaultError.Cancelled) {
        try Vault.open(bytes: fixture(fast), credentials: .password(fastPassword), cancel: token)
    }
    #expect(throws: VaultError.Cancelled) { try vault.save(cancel: token) }
    #expect(throws: VaultError.Cancelled) { try vault.verifySaved(bytes: bytes, cancel: token) }
    #expect(throws: VaultError.Cancelled) { try vault.merge(otherBytes: bytes, cancel: token) }
}

@Test func lockedVaultRefusesCalls() throws {
    let vault = try openFast()
    vault.lock()
    #expect(vault.isLocked())
    #expect(throws: VaultError.Locked) { try vault.entries() }
    #expect(throws: VaultError.Locked) { try vault.save() }
}

@Test func editSaveReopen() throws {
    let secret = "SENTINEL-7f3a-swift"
    let vault = try openFast()
    let root = try vault.info().rootGroupId
    let id = try #require(try vault.apply(.addEntry(groupId: root), now: now).createdId)
    let result = try vault.apply(
        .editEntry(
            entryId: id,
            changes: [
                .setField(name: "Title", value: "Made in Swift", protect: nil),
                .setField(name: "Password", value: secret, protect: nil),
                .setField(name: "PIN", value: secret, protect: true),
                .setAttachment(name: "a.txt", data: Data(secret.utf8), protected: true),
            ]),
        now: now)
    #expect(result.revision == 2)
    #expect(try vault.revision() == 2)

    let detail = try vault.entry(id: id)
    #expect(detail.title == "Made in Swift")
    #expect(detail.created == now.unixSeconds)
    #expect(detail.fields.first { $0.name == "Password" }?.protected == true)
    for (what, value) in [
        ("detail", detail as Any), ("entries", try vault.entries()), ("groups", try vault.groups()),
        ("info", try vault.info()), ("apply", result),
    ] {
        expectNoSecret(value, secret, what)
    }

    let bytes = try vault.save()
    try vault.verifySaved(bytes: bytes)
    let reopened = try Vault.open(bytes: bytes, credentials: .password(fastPassword))
    #expect(try reopened.entries().count == 2)
    #expect(try reopened.revealString(id: id, field: "Password") == secret)
    #expect(try reopened.attachment(id: id, name: "a.txt") == Data(secret.utf8))
    expectNoSecret(try reopened.entry(id: id), secret, "reopened detail")
}

@Test func createSaveOpen() throws {
    let vault = try Vault.create(
        settings: NewVaultSettings(name: "Swift", kdf: .aesKdf(rounds: 10)),
        credentials: .password("p"), now: now)
    let bytes = try vault.save()
    let info = try Vault.open(bytes: bytes, credentials: .password("p")).info()
    #expect(info.name == "Swift")
    #expect(info.cipher == .chaCha20)
}

// MARK: - One-time codes

/// RFC 6238 TOTP with SHA-1, as an oracle independent of the Rust code.
private func referenceTotp(secretBase32: String, at time: Int64, digits: Int = 6, period: Int64 = 30)
    -> String
{
    let alphabet = Array("ABCDEFGHIJKLMNOPQRSTUVWXYZ234567")
    var bits = 0
    var value = 0
    var key = [UInt8]()
    for c in secretBase32.uppercased() where c != "=" {
        guard let index = alphabet.firstIndex(of: c) else { continue }
        value = (value << 5) | index
        bits += 5
        if bits >= 8 {
            key.append(UInt8((value >> (bits - 8)) & 0xFF))
            bits -= 8
        }
    }
    var counter = UInt64(time / period).bigEndian
    let message = withUnsafeBytes(of: &counter) { Data($0) }
    let mac = Array(HMAC<Insecure.SHA1>.authenticationCode(for: message, using: SymmetricKey(data: key)))
    let offset = Int(mac[mac.count - 1] & 0x0F)
    let number =
        (UInt32(mac[offset] & 0x7F) << 24) | (UInt32(mac[offset + 1]) << 16)
        | (UInt32(mac[offset + 2]) << 8) | UInt32(mac[offset + 3])
    let code = String(number % UInt32(pow(10, Double(digits))))
    return String(repeating: "0", count: digits - code.count) + code
}

@Test func referenceTotpMatchesKnownValue() {
    // Computed independently for the fixture's example secret at `now`.
    #expect(referenceTotp(secretBase32: "JBSWY3DPEHPK3PXP", at: now.unixSeconds) == "324550")
}

@Test func oneTimeCodeFromFixture() throws {
    // KeePassXC file with an `otp` field holding an otpauth:// URI; Argon2d with 64 MiB.
    let vault = try Vault.open(
        bytes: fixture("k40_argon2d64m_aes_pw_totp.kdbx"), credentials: .password("test"))
    let entry = try #require(try vault.entries().first)
    let otpField = try #require(try vault.entry(id: entry.id).fields.first { $0.name == "otp" })
    #expect(otpField.sensitive && otpField.value == nil)

    let uri = try vault.revealString(id: entry.id, field: "otp")
    let secret = try #require(
        URLComponents(string: uri)?.queryItems?.first { $0.name == "secret" }?.value)
    let expected = referenceTotp(secretBase32: secret, at: now.unixSeconds)

    let code = try #require(try vault.totp(id: entry.id, at: now))
    #expect(code.code == expected)
    #expect(code.period == 30)
    #expect(code.remaining == 10)
    expectNoSecret(try vault.entries(), secret, "entries")
}

/// The M3 acceptance test (ROADMAP): open a fixture through the XCFramework, list
/// entries, reveal a field, get a correct one-time code in every convention, resolve a
/// reference; no secret in any snapshot.
@Test func roadmapAcceptanceOnTheCodesFixture() throws {
    let vault = try Vault.open(
        bytes: fixture("gen_k41_chacha20_argon2id_pw_otp_refs.kdbx"),
        credentials: .password("fixturepass"))
    let entries = try vault.entries()
    #expect(entries.count == 6)
    func id(_ title: String) throws -> String {
        try #require(entries.first { $0.title == title }).id
    }
    let sha1 = try id("RFC 6238 SHA-1")
    #expect(try vault.revealString(id: sha1, field: "Password") == "sentinel-pw-7Q2x")

    // RFC 6238 Appendix B at T = 59.
    let t59 = Date(unixSeconds: 59)
    let expected = [
        "RFC 6238 SHA-1": "94287082", "KeePass TimeOtp": "94287082",
        "RFC 6238 SHA-256": "46119246", "Legacy seed": "287082",
    ]
    for (title, code) in expected {
        let otp = try #require(try vault.totp(id: try id(title), at: t59), "\(title)")
        #expect(otp.code == code, "\(title)")
        #expect(otp.remaining == 1)
    }
    let steam = try #require(try vault.totp(id: try id("Steam"), at: t59))
    #expect(steam.code.count == 5)

    let reference = try id("Reference")
    #expect(String(decoding: try vault.resolve(id: reference, field: "Password"), as: UTF8.self)
        == "sentinel-pw-7Q2x")

    for e in entries {
        expectNoSecret(try vault.entry(id: e.id), "sentinel-pw-7Q2x", "detail")
        expectNoSecret(try vault.entry(id: e.id), "GEZDGNBVGY3TQOJQ", "detail")
    }
    expectNoSecret(entries, "sentinel-pw-7Q2x", "entries")
    expectNoSecret(entries, "GEZDGNBVGY3TQOJQ", "entries")
}

@Test func generatorAndStrengthUseData() throws {
    let profile = PasswordProfile.charset(
        profile: CharsetProfile(
            length: 24, lower: true, upper: true, digits: true, symbols: false, include: "",
            exclude: "", excludeLookalikes: false, eachClass: true))
    let password: Data = try generatePassword(profile: profile)
    #expect(password.count == 24)
    #expect(estimateStrength(password: password).bits > 100)
    #expect(estimateStrength(password: Data("password".utf8)).rating == .veryWeak)
}

@Test func urlPasswordStaysOutOfSnapshots() throws {
    let vault = try openFast()
    let root = try vault.info().rootGroupId
    let id = try #require(try vault.apply(.addEntry(groupId: root), now: now).createdId)
    let url = "https://alice:SENTINEL-url-pw@example.com/"  // privacy-check: allow
    try vault.apply(
        .editEntry(entryId: id, changes: [.setField(name: "URL", value: url, protect: nil)]),
        now: now)
    #expect(try vault.entry(id: id).url == "https://alice@example.com/")  // privacy-check: allow
    expectNoSecret(try vault.entries(), "SENTINEL-url-pw", "entries")
    #expect(try vault.revealString(id: id, field: "URL") == url)
}

// MARK: - M4: quick unlock and the library view

@Test func quickUnlockMaterialRoundTrip() throws {
    let bytes = try fixture(fast)
    let vault = try Vault.open(bytes: bytes, credentials: .password(fastPassword))
    #expect(try vault.unlockPath() == .credentials)
    let material: Data = try vault.quickUnlockMaterial()
    #expect(material.count == 97 && material.first == 1)

    let quick = try Vault.openWithQuickUnlock(bytes: bytes, material: material)
    #expect(try quick.unlockPath() == .quickUnlockWithoutKdf)
    #expect(try quick.entries().map(\.title) == ["test entry"])

    // A save renews the KDF seed: the old material takes the composite path, and the
    // verified vault hands out fresh material.
    let saved = try vault.save()
    try vault.verifySaved(bytes: saved)
    let fresh = try vault.quickUnlockMaterial()
    #expect(fresh != material)
    let slow = try Vault.openWithQuickUnlock(bytes: saved, material: material)
    #expect(try slow.unlockPath() == .quickUnlockWithKdf)
    #expect(try slow.quickUnlockMaterial() == fresh)

    #expect(throws: VaultError.WrongKey) {
        _ = try Vault.openWithQuickUnlock(bytes: bytes, material: Data(repeating: 1, count: 97))
    }
    #expect(throws: VaultError.WrongKey) {
        _ = try Vault.openWithQuickUnlock(bytes: bytes, material: Data())
    }
}

@Test func libraryFiltersAndTags() throws {
    let vault = try Vault.create(
        settings: NewVaultSettings(name: "Library", kdf: .aesKdf(rounds: 10)),
        credentials: .password("p"), now: now)
    let root = try vault.info().rootGroupId
    let work = try #require(try vault.apply(.addGroup(parentId: root, name: "Work"), now: now).createdId)
    let id = try #require(try vault.apply(.addEntry(groupId: work), now: now).createdId)
    try vault.apply(
        .editEntry(
            entryId: id,
            changes: [
                .setField(name: "otp", value: "otpauth://totp/x?secret=JBSWY3DPEHPK3PXP", protect: nil),
                .setTags(tags: "Finance"),
                .setExpiry(expiresAt: now.unixSeconds + 86_400),
            ]),
        now: now)

    #expect(try vault.entries(options: SearchOptions(groupId: root)).isEmpty)
    #expect(try vault.entries(options: SearchOptions(groupId: root, includeSubgroups: true)).count == 1)
    let codes = try vault.entries(options: SearchOptions(hasOtp: true))
    #expect(codes.map(\.id) == [id] && codes[0].hasOtp)
    #expect(try vault.entries(options: SearchOptions(tag: "finance")).count == 1)
    #expect(
        try vault.entries(options: SearchOptions(expiresBeforeUnix: now.unixSeconds + 7 * 86_400))
            .count == 1)
    #expect(try vault.tags().map(\.name) == ["Finance"])
    let rootInfo = try #require(try vault.groups().first)
    #expect(rootInfo.totalEntryCount == 1 && rootInfo.entryCount == 0)
}

// MARK: - Hardware key (callback interface)

/// A software challenge-response slot behind the `HardwareKey` callback interface.
private final class FakeKey: HardwareKey, @unchecked Sendable {
    private let secret: SymmetricKey
    private let lock = NSLock()
    private var plugged = true
    private var challenges: [Data] = []

    init(secret: String) { self.secret = SymmetricKey(data: Data(secret.utf8)) }

    var asked: [Data] { lock.withLock { challenges } }
    func setPlugged(_ value: Bool) { lock.withLock { plugged = value } }

    func respond(challenge: Data) throws -> Data {
        let present = lock.withLock { () -> Bool in
            challenges.append(challenge)
            return plugged
        }
        guard present else { throw HardwareKeyError.NoDevice }
        return Data(HMAC<Insecure.SHA1>.authenticationCode(for: challenge, using: secret))
    }
}

@Test func hardwareKeyDatabaseUnlocksAndSavesThroughTheBinding() throws {
    let key = FakeKey(secret: "slot-secret")
    let vault = try Vault.createWithHardwareKey(
        settings: NewVaultSettings(name: "HW", kdf: .aesKdf(rounds: 10)),
        credentials: .password("pw"), device: key, nowUnix: now.unixSeconds)
    #expect(try vault.usesHardwareKey())
    let bytes = try vault.save(options: SaveOptions(allowUpgrade: false, renewKdfSeed: true))
    try vault.verifySaved(bytes: bytes)
    #expect(key.asked.count == 1)

    let reopened = try Vault.openWithHardwareKey(
        bytes: bytes, credentials: .password("pw"), device: key)
    #expect(try reopened.usesHardwareKey())
    // The first save of an opened database repeats the open-time challenge (proof that the
    // same device is still there), then asks for the renewed seed.
    let next = try reopened.save(options: SaveOptions(allowUpgrade: false, renewKdfSeed: true))
    try reopened.verifySaved(bytes: next)
    #expect(key.asked.count == 4)
    #expect(Set(key.asked).count == 2)  // the open and the proof used the first seed, the save a new one

    // No device: typed error, and a quick-unlock request is refused.
    key.setPlugged(false)
    #expect(throws: VaultError.HardwareKeyMissing) {
        _ = try reopened.save(options: SaveOptions(allowUpgrade: false, renewKdfSeed: true))
    }
    #expect(throws: VaultError.HardwareKeyMissing) {
        _ = try Vault.openWithHardwareKey(bytes: next, credentials: .password("pw"), device: key)
    }
    #expect(throws: VaultError.Unsupported) { _ = try reopened.quickUnlockMaterial() }
    // Another slot's response is a wrong key.
    #expect(throws: VaultError.WrongKey) {
        _ = try Vault.openWithHardwareKey(
            bytes: next, credentials: .password("pw"), device: FakeKey(secret: "other"))
    }
}
