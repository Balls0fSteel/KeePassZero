// Hardware keys in the app (M7, D15, D27): unlock, cancel, the access-denied message,
// remembered slot, new database with the key alone, change key (add, replace, remove),
// Touch ID refusal, the weak-KDF warning and "nothing is created until asked". Keys are
// software fakes (a `HardwareKey` that answers HMAC-SHA1); the HID transport is a fake
// backend. No response, challenge or password reaches output.

import CryptoKit
import Foundation
import KPZCore
import KPZPlatform
import Synchronization
import Testing

@testable import KPZUI

// MARK: - Fakes

/// A challenge-response key in software. Can be unplugged, made to wait for a touch (until
/// `touch()` or `cancel()`), and counts how often it was asked.
final class FakeKey: HardwareKey, @unchecked Sendable {
    private struct State {
        var plugged = true
        var waitsForTouch = false
        var touched = false
        var cancelled = false
        var asked = 0
        var waiting = false
    }
    private let secret: SymmetricKey
    private let state = Mutex(State())

    init(secret: String) { self.secret = SymmetricKey(data: Data(secret.utf8)) }

    var asked: Int { state.withLock { $0.asked } }
    var isWaiting: Bool { state.withLock { $0.waiting } }
    func setPlugged(_ value: Bool) { state.withLock { $0.plugged = value } }
    func requireTouch() { state.withLock { $0.waitsForTouch = true } }
    func touch() { state.withLock { $0.touched = true } }
    func cancel() { state.withLock { $0.cancelled = true } }

    func respond(challenge: Data) throws -> Data {
        state.withLock {
            $0.asked += 1
            $0.waiting = $0.waitsForTouch
        }
        defer { state.withLock { $0.waiting = false } }
        guard state.withLock({ $0.plugged }) else { throw HardwareKeyError.NoDevice }
        let deadline = Date().addingTimeInterval(10)
        while state.withLock({ $0.waitsForTouch && !$0.touched && !$0.cancelled }) {
            if Date() > deadline { throw HardwareKeyError.TouchNotGiven }
            Thread.sleep(forTimeInterval: 0.005)
        }
        if state.withLock({ s -> Bool in
            defer { s.cancelled = false }
            return s.cancelled
        }) { throw HardwareKeyError.Cancelled }
        return Data(HMAC<Insecure.SHA1>.authenticationCode(for: challenge, using: secret))
    }
}

/// A HID backend with a settable list of attached devices; counts how often it was made.
final class FakeHIDBackend: HIDBackend, @unchecked Sendable {
    private let state = Mutex<(devices: [HIDDeviceInfo], handler: (@Sendable () -> Void)?, openError: HIDKeyError?)>(([], nil, nil))
    func set(_ devices: [HIDDeviceInfo]) {
        let handler = state.withLock { s -> (@Sendable () -> Void)? in
            s.devices = devices
            return s.handler
        }
        handler?()
    }
    func failOpen(with error: HIDKeyError?) { state.withLock { $0.openError = error } }
    func attachedDevices() -> [HIDDeviceInfo] { state.withLock { $0.devices } }
    func setChangeHandler(_ handler: (@Sendable () -> Void)?) { state.withLock { $0.handler = handler } }
    func open(deviceID: UInt64) throws -> any HIDDeviceHandle {
        if let error = state.withLock({ $0.openError }) { throw error }
        return NullHandle()
    }
    func invalidate() {}
}

private struct NullHandle: HIDDeviceHandle {
    func setFeatureReport(_ report: [UInt8]) -> Int32 { 0 }
    func getFeatureReport(length: Int) -> (code: Int32, report: [UInt8]) { (0, [UInt8](repeating: 0, count: length)) }
    func close() {}
}

func yubiKeyInfo(id: UInt64 = 1, product: String = "YubiKey OTP+FIDO+CCID") -> HIDDeviceInfo {
    HIDDeviceInfo(
        id: id, vendorID: YubiKeyMatcher.vendorID, productID: 0x0407,
        usagePage: YubiKeyMatcher.usagePageGenericDesktop, usage: YubiKeyMatcher.usageKeyboard,
        product: product)
}

/// An app whose key service has a fake HID backend and, unless `realTransport`, devices
/// that are the given fake keys (by slot).
final class SlotLog: Sendable {
    private let slots = Mutex<[Int]>([])
    func add(_ slot: Int) { slots.withLock { $0.append(slot) } }
    var all: [Int] { slots.withLock { $0 } }
}

@MainActor
struct KeyApp {
    let t = TestApp()
    let backend = FakeHIDBackend()
    let hid: YubiKeyHID
    let service: HardwareKeyService
    /// The slots a device was made for, in order.
    let madeSlots = SlotLog()

    init(key: FakeKey? = nil, realTransport: Bool = false) {
        let backend = backend
        hid = YubiKeyHID(backendFactory: { backend })
        service = HardwareKeyService(hid: hid)
        t.app.services.hardwareKeys = service
        if let key, !realTransport {
            let slots = madeSlots
            service.deviceFactory = { _, slot in
                slots.add(slot)
                return HardwareKeyDevice(key: key, slot: slot, cancel: { key.cancel() })
            }
        }
    }
}

/// A KDBX 4 file in a fresh folder protected by `password` and `key`; returns its URL.
@MainActor
func keyDatabase(key: FakeKey, password: String?, rounds: UInt64 = 10) throws -> URL {
    let vault = try Vault.createWithHardwareKey(
        settings: NewVaultSettings(name: "Demo Key", kdf: .aesKdf(rounds: rounds)),
        credentials: Credentials(password: password.map { Data($0.utf8) }, keyFile: nil),
        device: key, nowUnix: 1_700_000_000)
    defer { vault.lock() }
    let bytes = try vault.save(options: SaveOptions(), cancel: nil)
    let dir = FileManager.default.temporaryDirectory.appending(path: "KPZUIKey-\(UUID().uuidString)")
    try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
    let url = dir.appending(path: "key.kdbx")
    try bytes.write(to: url)
    return url
}

@MainActor
func openWithKey(_ url: URL, key: FakeKey, password: String?) throws -> Vault {
    try Vault.openWithHardwareKey(
        bytes: Data(contentsOf: url),
        credentials: Credentials(password: password.map { Data($0.utf8) }, keyFile: nil),
        device: key, cancel: nil)
}

// MARK: - Nothing until asked

@MainActor
@Test func noHidBackendIsCreatedUntilTheControlIsTurnedOn() async throws {
    let k = KeyApp(key: FakeKey(secret: "demo-secret"))
    let session = try await k.t.unlocked()
    #expect(session.state == .unlocked)
    #expect(!k.hid.hasBackend)
    #expect(!session.unlockForm.hardwareKey.isOn)
    session.lock()
    #expect(!k.hid.hasBackend)

    // Turning the control on starts the list; turning it off shuts the backend down.
    session.unlockForm.hardwareKey.isOn = true
    #expect(k.hid.hasBackend)
    session.unlockForm.hardwareKey.isOn = false
    #expect(!k.hid.hasBackend)
}

@MainActor
@Test func theKeyListFollowsPlugAndUnplug() async throws {
    let k = KeyApp(key: FakeKey(secret: "demo-secret"))
    let session = k.t.app.open(url: fixtureURL(fastFixture))
    let choice = session.unlockForm.hardwareKey
    choice.isOn = true
    #expect(choice.noKeyFound)
    k.backend.set([yubiKeyInfo(id: 7)])
    let found = await waitFor { choice.keys.isEmpty ? nil : choice.keys }
    #expect(found?.first?.id == 7)
    #expect(choice.effectiveKeyID == 7)
    k.backend.set([])
    _ = await waitFor { choice.keys.isEmpty ? true : nil }
    #expect(choice.noKeyFound)
    choice.isOn = false
    #expect(choice.keys.isEmpty)
}

// MARK: - Unlock

@MainActor
@Test func unlockWithAHardwareKeyThenSaveAsksTheKeyAgain() async throws {
    let key = FakeKey(secret: "demo-secret")
    let url = try keyDatabase(key: key, password: "demo-pass")
    let k = KeyApp(key: key)
    k.t.app.services.backupStore = { BackupStore(root: url.deletingLastPathComponent().appending(path: "B")) }
    k.t.app.settings.autoSave = false
    let session = k.t.app.open(url: url)
    session.unlockForm.hardwareKey.isOn = true
    session.unlockForm.password = "demo-pass"
    await session.unlock()
    #expect(session.state == .unlocked)
    #expect(try session.editor?.vault.usesHardwareKey() == true)
    #expect(session.usesHardwareKey)
    #expect(k.t.app.settings.hardwareKeySlot(for: session.id) == 2)
    // The key service stays up while the database is open, though the form reset.
    #expect(!session.unlockForm.hardwareKey.isOn)
    #expect(k.hid.hasBackend)
    let askedAtUnlock = key.asked

    // An edit and a save: the key is asked again, and the file opens with the key.
    let editor = try #require(session.editor)
    let root = try #require(try editor.vault.groups().first).id
    _ = try editor.apply(.addEntry(groupId: root))
    #expect(await editor.save())
    #expect(key.asked > askedAtUnlock)
    let reopened = try openWithKey(url, key: key, password: "demo-pass")
    #expect(try reopened.usesHardwareKey())
    reopened.lock()

    // Touch ID stays off for it, and the UI has a reason.
    #expect(!session.quickUnlockPossible)
    #expect(session.setQuickUnlockEnabled(true) == false)
    #expect(!session.unlockForm.canQuickUnlock)

    session.lock()
    #expect(!k.hid.hasBackend || session.unlockForm.hardwareKey.isOn)
}

@MainActor
@Test func theSlotIsRememberedPerDatabaseAndPreSetsTheForm() async throws {
    let key = FakeKey(secret: "demo-secret")
    let url = try keyDatabase(key: key, password: "demo-pass")
    let k = KeyApp(key: key)
    let session = k.t.app.open(url: url)
    session.unlockForm.hardwareKey.isOn = true
    session.unlockForm.hardwareKey.slot = 1
    session.unlockForm.password = "demo-pass"
    await session.unlock()
    #expect(session.state == .unlocked)
    #expect(k.madeSlots.all == [1])
    #expect(k.t.app.settings.hardwareKeySlot(for: session.id) == 1)
    session.lock()
    // Pre-set at the next unlock; only an id and a slot number are stored.
    #expect(session.unlockForm.hardwareKey.isOn)
    #expect(session.unlockForm.hardwareKey.slot == 1)
    let stored = k.t.defaults.dictionary(forKey: AppSettings.Key.hardwareKeyDatabases.rawValue)
    #expect(stored?.values.allSatisfy { $0 is Int } == true)
    // Another database is not affected.
    let other = k.t.app.open(url: fixtureURL(fastFixture))
    #expect(!other.unlockForm.hardwareKey.isOn)
    #expect(!other.usesHardwareKey)
    session.lock()
}

@MainActor
@Test func noKeyAttachedShowsAClearMessage() async throws {
    let key = FakeKey(secret: "demo-secret")
    let url = try keyDatabase(key: key, password: "demo-pass")
    let k = KeyApp(key: key)
    key.setPlugged(false)
    let session = k.t.app.open(url: url)
    session.unlockForm.hardwareKey.isOn = true
    session.unlockForm.password = "demo-pass"
    await session.unlock()
    #expect(session.state == .locked)
    #expect(session.unlockForm.failure == .hardwareKey(.missing))
    #expect(session.unlockForm.errorMessage?.contains("No hardware key") == true)
    #expect(k.t.app.settings.hardwareKeySlot(for: session.id) == nil)
}

@MainActor
@Test func aWrongPasswordWithTheKeyIsTheUsualWrongKeyMessage() async throws {
    let key = FakeKey(secret: "demo-secret")
    let url = try keyDatabase(key: key, password: "demo-pass")
    let k = KeyApp(key: key)
    let session = k.t.app.open(url: url)
    session.unlockForm.hardwareKey.isOn = true
    session.unlockForm.password = "not-the-pass"
    await session.unlock()
    #expect(session.unlockForm.failure == .wrongKey)
    // The right password with another key is wrong too.
    let other = FakeKey(secret: "another-secret")
    k.service.deviceFactory = { _, slot in HardwareKeyDevice(key: other, slot: slot) }
    session.unlockForm.password = "demo-pass"
    await session.unlock()
    #expect(session.unlockForm.failure == .wrongKey)
}

@MainActor
@Test func notTouchedAndTimedOutHaveTheirOwnMessages() async throws {
    let key = FakeKey(secret: "demo-secret")
    let url = try keyDatabase(key: key, password: "demo-pass")
    let k = KeyApp(key: key)
    let session = k.t.app.open(url: url)
    session.unlockForm.hardwareKey.isOn = true
    final class Throwing: HardwareKey {
        let error: HardwareKeyError
        init(_ e: HardwareKeyError) { error = e }
        func respond(challenge: Data) throws -> Data { throw error }
    }
    for (error, problem) in [
        (HardwareKeyError.TouchNotGiven, HardwareKeyProblem.notTouched),
        (.Timeout, .timedOut), (.Failed, .failed),
    ] {
        k.service.deviceFactory = { _, slot in HardwareKeyDevice(key: Throwing(error), slot: slot) }
        session.unlockForm.password = "demo-pass"
        await session.unlock()
        #expect(session.unlockForm.failure == .hardwareKey(problem))
    }
}

@MainActor
@Test func cancellingWhileTheKeyWaitsForATouchEndsTheAttemptQuietly() async throws {
    let key = FakeKey(secret: "demo-secret")
    key.requireTouch()
    let url = try keyDatabase(key: FakeKey(secret: "demo-secret"), password: "demo-pass")
    let k = KeyApp(key: key)
    let session = k.t.app.open(url: url)
    session.unlockForm.hardwareKey.isOn = true
    session.unlockForm.password = "demo-pass"
    let attempt = Task { await session.unlock() }
    // The form shows the touch prompt while the key waits.
    let waiting = await waitFor { session.unlockForm.isWaitingForKey ? true : nil }
    #expect(waiting == true)
    #expect(key.isWaiting)
    session.unlockForm.cancel()
    await attempt.value
    #expect(session.state == .locked)
    #expect(session.unlockForm.errorMessage == nil)
    #expect(!session.unlockForm.isWaitingForKey)
    #expect(!session.unlockForm.isBusy)
    // The wait ended: a later attempt works (touch given beforehand).
    key.touch()
    session.unlockForm.password = "demo-pass"
    await session.unlock()
    #expect(session.state == .unlocked)
    session.lock()
}

// MARK: - The real transport path (adapter, YubiKeyOtp, fake HID)

@MainActor
@Test func accessDeniedByTheSystemPointsAtInputMonitoring() async throws {
    let key = FakeKey(secret: "demo-secret")
    let url = try keyDatabase(key: key, password: "demo-pass")
    let k = KeyApp(realTransport: true)
    k.backend.set([yubiKeyInfo()])
    k.backend.failOpen(with: .accessDenied(-536_870_174))
    let session = k.t.app.open(url: url)
    session.unlockForm.hardwareKey.isOn = true
    session.unlockForm.password = "demo-pass"
    await session.unlock()
    #expect(session.state == .locked)
    #expect(session.unlockForm.failure == .hardwareKey(.accessDenied))
    #expect(session.unlockForm.errorMessage?.contains("Input Monitoring") == true)
}

@MainActor
@Test func noDeviceOnTheRealTransportIsNoKeyFound() async throws {
    let key = FakeKey(secret: "demo-secret")
    let url = try keyDatabase(key: key, password: "demo-pass")
    let k = KeyApp(realTransport: true)  // nothing attached
    let session = k.t.app.open(url: url)
    session.unlockForm.hardwareKey.isOn = true
    session.unlockForm.password = "demo-pass"
    await session.unlock()
    #expect(session.unlockForm.failure == .hardwareKey(.missing))
}

private final class ScriptedReports: HIDFeatureReports {
    let error: HIDKeyError
    init(_ error: HIDKeyError) { self.error = error }
    func setFeature(_ report: [UInt8]) throws { throw error }
    func getFeature() throws -> [UInt8] { throw error }
}

@Test func theAdapterMapsTransportErrorsAndKeepsAccessDeniedApart() throws {
    let opened = Mutex(0)
    for (error, expected, denied) in [
        (HIDKeyError.noDevice, HardwareKeyError.NoDevice, false),
        (.accessDenied(-1), .Failed, true),
        (.ioFailure(-2), .Failed, false),
        (.badReportLength, .Failed, false),
    ] {
        let flag = DeniedFlag()
        let adapter = HIDReportsAdapter(denied: flag) {
            opened.withLock { $0 += 1 }
            return ScriptedReports(error)
        }
        #expect(throws: expected) { try adapter.setFeature(report: Data(repeating: 0, count: 8)) }
        #expect(throws: expected) { _ = try adapter.getFeature() }
        #expect(flag.value == denied)
    }
    #expect(opened.withLock { $0 } == 8)  // again after each error: the key may be back

    // A failing open maps the same way and sets the flag.
    let flag = DeniedFlag()
    let failing = HIDReportsAdapter(denied: flag) { throw HIDKeyError.accessDenied(5) }
    #expect(throws: HardwareKeyError.Failed) { _ = try failing.getFeature() }
    #expect(flag.value)
    let gone = HIDReportsAdapter(denied: DeniedFlag()) { throw HIDKeyError.noDevice }
    #expect(throws: HardwareKeyError.NoDevice) { _ = try gone.getFeature() }
}

@Test func theAdapterOpensOnlyAtTheFirstReport() {
    let opened = Mutex(0)
    _ = HIDReportsAdapter(denied: DeniedFlag()) {
        opened.withLock { $0 += 1 }
        throw HIDKeyError.noDevice
    }
    #expect(opened.withLock { $0 } == 0)
}

// MARK: - New database

@MainActor
@Test func aNewDatabaseWithTheKeyAloneNeedsAConfirmationAndOpensWithTheKey() async throws {
    let key = FakeKey(secret: "demo-secret")
    let k = KeyApp(key: key)
    let model = NewDatabaseModel(hardwareKeys: k.service)
    model.kdf = .aesKdf(rounds: 1_000)
    model.name = "Demo Key Only"
    #expect(!model.isComplete)  // no key, no password
    model.hardwareKey.isOn = true
    #expect(model.isComplete)  // the key alone
    #expect(model.question == .hardwareKeyAlone)
    model.form.password = "demo-pass"
    model.form.confirmation = "demo-pass"
    #expect(model.question == nil)
    model.form.clear()
    #expect(model.question == .hardwareKeyAlone)

    let dir = FileManager.default.temporaryDirectory.appending(path: "KPZUIKeyNew-\(UUID().uuidString)")
    try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
    k.t.app.services.backupStore = { BackupStore(root: dir.appending(path: "Backups")) }
    let url = dir.appending(path: "new.kdbx")
    let session = try #require(await model.create(at: url, in: k.t.app))
    #expect(session.state == .unlocked)
    #expect(try session.editor?.vault.usesHardwareKey() == true)
    #expect(k.t.app.settings.hardwareKeySlot(for: session.id) == 2)
    let reopened = try openWithKey(url, key: key, password: nil)
    #expect(try reopened.databaseSettings().name == "Demo Key Only")
    reopened.lock()
    // Without the key the file does not open.
    #expect(throws: VaultError.self) {
        try Vault.open(bytes: Data(contentsOf: url), credentials: .password("demo-pass"), cancel: nil)
    }
    session.lock()
}

@MainActor
@Test func creatingWithAnUnpluggedKeyFailsWithoutLeavingAFile() async throws {
    let key = FakeKey(secret: "demo-secret")
    key.setPlugged(false)
    let k = KeyApp(key: key)
    let model = NewDatabaseModel(hardwareKeys: k.service)
    model.kdf = .aesKdf(rounds: 1_000)
    model.name = "Demo"
    model.hardwareKey.isOn = true
    let dir = FileManager.default.temporaryDirectory.appending(path: "KPZUIKeyNew-\(UUID().uuidString)")
    try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
    let url = dir.appending(path: "new.kdbx")
    #expect(await model.create(at: url, in: k.t.app) == nil)
    #expect(model.failure == .hardwareKey(.missing))
    #expect(!FileManager.default.fileExists(atPath: url.path))
}

// MARK: - Change master key

@MainActor
private func openPlain(_ k: KeyApp) async throws -> (DatabaseSession, URL) {
    let dir = FileManager.default.temporaryDirectory.appending(path: "KPZUIKeyChange-\(UUID().uuidString)")
    try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
    let url = dir.appending(path: "db.kdbx")
    try FileManager.default.copyItem(at: fixtureURL(fastFixture), to: url)
    k.t.app.services.backupStore = { BackupStore(root: dir.appending(path: "Backups")) }
    k.t.app.settings.autoSave = false
    let session = k.t.app.open(url: url)
    session.unlockForm.password = fastPassword
    await session.unlock()
    #expect(session.state == .unlocked)
    return (session, url)
}

@MainActor
@Test func changeMasterKeyAddsReplacesAndRemovesAHardwareKey() async throws {
    let first = FakeKey(secret: "first-secret")
    let k = KeyApp(key: first)
    let (session, url) = try await openPlain(k)
    let editor = try #require(session.editor)

    // Add.
    let add = ChangeMasterKeyModel(editor: editor)
    #expect(!add.hadHardwareKey)
    #expect(!add.hardwareKey.isOn)
    add.hardwareKey.isOn = true
    add.form.password = "demo-added"
    add.form.confirmation = "demo-added"
    #expect(add.isComplete)
    #expect(await add.apply())
    #expect(editor.usesHardwareKey)
    #expect(k.t.app.settings.hardwareKeySlot(for: session.id) == 2)
    #expect(!session.quickUnlockPossible)
    var reopened = try openWithKey(url, key: first, password: "demo-added")
    reopened.lock()

    // Keep the key, change the password only.
    let keep = ChangeMasterKeyModel(editor: editor)
    #expect(keep.hadHardwareKey && keep.hardwareKey.isOn && !keep.replaceKey)
    keep.form.password = "demo-kept"
    keep.form.confirmation = "demo-kept"
    #expect(await keep.apply())
    reopened = try openWithKey(url, key: first, password: "demo-kept")
    reopened.lock()

    // Replace with another key (another secret).
    let second = FakeKey(secret: "second-secret")
    k.service.deviceFactory = { _, slot in HardwareKeyDevice(key: second, slot: slot, cancel: { second.cancel() }) }
    let replace = ChangeMasterKeyModel(editor: editor)
    replace.replaceKey = true
    replace.hardwareKey.slot = 1
    replace.form.password = "demo-replaced"
    replace.form.confirmation = "demo-replaced"
    #expect(await replace.apply())
    reopened = try openWithKey(url, key: second, password: "demo-replaced")
    reopened.lock()
    #expect(throws: VaultError.self) { _ = try openWithKey(url, key: first, password: "demo-replaced") }
    #expect(k.t.app.settings.hardwareKeySlot(for: session.id) == 1)

    // Removing the key with nothing else would leave nothing: refused in the form.
    let remove = ChangeMasterKeyModel(editor: editor)
    remove.hardwareKey.isOn = false
    #expect(remove.removalLeavesNothing)
    #expect(!remove.isComplete)
    remove.form.password = "demo-plain"
    remove.form.confirmation = "demo-plain"
    #expect(!remove.removalLeavesNothing)
    #expect(remove.isComplete)
    #expect(await remove.apply())
    #expect(!editor.usesHardwareKey)
    #expect(k.t.app.settings.hardwareKeySlot(for: session.id) == nil)
    let plain = try Vault.open(
        bytes: Data(contentsOf: url), credentials: .password("demo-plain"), cancel: nil)
    plain.lock()
    session.lock()
}

@MainActor
@Test func changeMasterKeyWithAnUnpluggedNewKeyChangesNothing() async throws {
    let key = FakeKey(secret: "first-secret")
    key.setPlugged(false)
    let k = KeyApp(key: key)
    let (session, url) = try await openPlain(k)
    let editor = try #require(session.editor)
    let model = ChangeMasterKeyModel(editor: editor)
    model.hardwareKey.isOn = true
    model.form.password = "demo-new"
    model.form.confirmation = "demo-new"
    let keyFile = url.deletingLastPathComponent().appending(path: "new.keyx")
    #expect(await model.form.createKeyFile(at: keyFile) == nil)
    #expect(model.question == nil)
    #expect(await model.apply() == false)
    #expect(model.keyProblem == .missing)
    // Another try must not go on without the key file.
    #expect(model.form.password.isEmpty && model.form.confirmation.isEmpty)
    #expect(model.form.keyFileURL == keyFile && model.form.newKeyFileURL == keyFile)
    #expect(model.question == .noPassword(hardwareKey: true))
    #expect(!editor.usesHardwareKey)
    #expect(!editor.hasUnsavedChanges)
    let still = try Vault.open(
        bytes: Data(contentsOf: url), credentials: .password(fastPassword), cancel: nil)
    still.lock()
    session.lock()
}

// MARK: - A save without the key

@MainActor
@Test func aSaveWithTheKeyUnpluggedFailsWithAWordAndKeepsTheEdits() async throws {
    let key = FakeKey(secret: "demo-secret")
    let url = try keyDatabase(key: key, password: "demo-pass")
    let k = KeyApp(key: key)
    k.t.app.services.backupStore = { BackupStore(root: url.deletingLastPathComponent().appending(path: "B")) }
    k.t.app.settings.autoSave = false
    let session = k.t.app.open(url: url)
    session.unlockForm.hardwareKey.isOn = true
    session.unlockForm.password = "demo-pass"
    await session.unlock()
    let editor = try #require(session.editor)
    let root = try #require(try editor.vault.groups().first).id
    _ = try editor.apply(.addEntry(groupId: root))
    key.setPlugged(false)
    #expect(await editor.save() == false)
    #expect(editor.lastFailure == .hardwareKey(.missing))
    #expect(editor.hasUnsavedChanges)
    key.setPlugged(true)
    #expect(await editor.save())
    #expect(editor.lastFailure == nil)
    session.lock()
}

@MainActor
@Test func lockingWithUnsavedEditsWorksWithTheKeyUnplugged() async throws {
    let key = FakeKey(secret: "demo-secret")
    let url = try keyDatabase(key: key, password: "demo-pass")
    let k = KeyApp(key: key)
    k.t.app.services.backupStore = { BackupStore(root: url.deletingLastPathComponent().appending(path: "B")) }
    k.t.app.settings.autoSave = false
    let session = k.t.app.open(url: url)
    session.unlockForm.hardwareKey.isOn = true
    session.unlockForm.password = "demo-pass"
    await session.unlock()
    let editor = try #require(session.editor)
    let root = try #require(try editor.vault.groups().first).id
    _ = try editor.apply(.addEntry(groupId: root))
    key.setPlugged(false)
    // The save fails without the key; the recovery copy does not need it, so the lock
    // completes and the edit is kept.
    #expect(await session.lockSavingFirst())
    #expect(session.editor == nil)
}

// MARK: - Weak key derivation (D27)

@MainActor
@Test func weakKdfSettingsWarnAskOnSaveAndAreNeverRefused() async throws {
    let k = KeyApp()
    let (session, url) = try await openPlain(k)
    let editor = try #require(session.editor)
    let model = try DatabaseSettingsModel(editor: editor)
    // The fixture has 10 AES-KDF rounds: weak, but unchanged, so no question is asked.
    #expect(model.kdfWeakness == .fewRounds)
    #expect(!model.needsWeakKdfConfirmation)
    model.aesRounds = 20
    #expect(model.needsWeakKdfConfirmation)
    model.aesRounds = 2_000_000
    #expect(model.kdfWeakness == nil)
    #expect(!model.needsWeakKdfConfirmation)
    model.kdf = .argon2id
    model.argonMemoryMiB = 8
    model.argonIterations = 1
    #expect(model.kdfWeakness != nil)
    #expect(model.needsWeakKdfConfirmation)
    #expect(model.kdfWeakness?.warning.isEmpty == false)
    model.argonMemoryMiB = 64
    model.argonIterations = 1
    #expect(model.kdfWeakness == .fewIterations)

    // After the confirmation the view calls apply: weak settings are saved, not refused.
    model.kdf = .aesKdf
    model.aesRounds = 20
    #expect(await model.apply())
    let vault = try Vault.open(
        bytes: Data(contentsOf: url), credentials: .password(fastPassword), cancel: nil)
    #expect(try vault.info().kdf == .aesKdf(rounds: 20))
    vault.lock()
    session.lock()
}

// MARK: - Lock cancels a wait, one exchange at a time (review R9)

@MainActor
@Test func lockingCancelsAKeyWaitInProgress() async throws {
    let key = FakeKey(secret: "demo-secret")
    let url = try keyDatabase(key: FakeKey(secret: "demo-secret"), password: "demo-pass")
    let k = KeyApp(key: key)
    let session = k.t.app.open(url: url)
    session.unlockForm.hardwareKey.isOn = true
    session.unlockForm.password = "demo-pass"
    await session.unlock()
    #expect(session.state == .unlocked)
    let editor = try #require(session.editor)
    // A key change asks the key; it waits for a touch that never comes.
    key.requireTouch()
    let change = ChangeMasterKeyModel(editor: editor)
    change.form.password = "demo-other"
    change.form.confirmation = "demo-other"
    let applying = Task { await change.apply() }
    let waiting = await waitFor { key.isWaiting ? true : nil }
    #expect(waiting == true)
    session.lock()
    // The wait ended by cancel, not by its own 10 s limit.
    let ended = await waitFor { key.isWaiting ? nil : true }
    #expect(ended == true)
    #expect(await applying.value == false)
    #expect(session.state == .locked)
}

@Test func aCancelBetweenExchangesIsNotKept() throws {
    let key = FakeKey(secret: "demo-secret")
    let cancels = Mutex(0)
    let device = HardwareKeyDevice(key: key, slot: 2, cancel: { cancels.withLock { $0 += 1 } })
    device.cancel()
    #expect(cancels.withLock { $0 } == 0)
    #expect((try device.respond(challenge: Data(repeating: 1, count: 32))).count == 20)
}

@Test func aNewExchangeWaitsForTheRunningOneAndACancelEndsTheWait() async throws {
    let key = FakeKey(secret: "demo-secret")
    key.requireTouch()
    let gate = ExchangeGate()
    let first = HardwareKeyDevice(key: key, slot: 2, gate: gate, cancel: { key.cancel() })
    let second = HardwareKeyDevice(key: key, slot: 2, gate: gate, cancel: { key.cancel() })
    let challenge = Data(repeating: 2, count: 32)
    let running = onThread { try? first.respond(challenge: challenge) }
    let started = await waitFor { @MainActor in key.isWaiting ? true : nil }
    #expect(started == true)
    let queued = onThread { () -> Bool in
        do { _ = try second.respond(challenge: challenge) } catch HardwareKeyError.Cancelled { return true } catch {}
        return false
    }
    let waits = await waitFor { @MainActor in gate.isAwaited ? true : nil }
    #expect(waits == true)
    // The second one has not reached the key: only one exchange was started.
    #expect(key.asked == 1)
    #expect(gate.isBusy)
    second.cancel()
    #expect(await queued.value)
    #expect(key.asked == 1)
    first.cancel()
    _ = await running.value
    let freed = await waitFor { @MainActor in gate.isBusy ? nil : true }
    #expect(freed == true)
}
