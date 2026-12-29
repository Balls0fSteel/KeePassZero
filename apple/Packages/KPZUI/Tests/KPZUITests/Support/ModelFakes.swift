// Fakes and fixtures for the model tests: files read directly, bookmarks as paths, quick
// unlock "material" that is the password (test only), a settable clock.

import Foundation
import KPZCore
import KPZPlatform
import Synchronization

@testable import KPZUI

/// The repository's `tests/fixtures`, found from this file's path.
func fixtureURL(_ name: String) -> URL {
    var url = URL(filePath: #filePath)
    // This file, Support, KPZUITests, Tests, KPZUI, Packages, apple.
    for _ in 0..<7 { url.deleteLastPathComponent() }
    return url.appending(path: "tests/fixtures/\(name)")
}

/// KDBX 4.0, AES-KDF 10 rounds: entry `test entry` / `jdoe`, password `hunter2`.
let fastFixture = "k40_aeskdf10_aes_pw.kdbx"
let fastPassword = "demopass"
/// KDBX 4.1, one-time codes with the RFC 6238 seeds, references.
let otpFixture = "gen_k41_chacha20_argon2id_pw_otp_refs.kdbx"
let otpPassword = "fixturepass"
/// Two entries and one in the recycle bin.
let binFixture = "k40_argon2d_aes_pw_recyclebin.kdbx"

/// Reads files directly; a bookmark is the file's path.
final class FakeFileAccess: DatabaseFileAccess {
    private let state = Mutex<(reads: Int, delay: Duration?)>((0, nil))

    var reads: Int { state.withLock { $0.reads } }

    /// Paths this "process" may only read although the file accepts writes (a read-only
    /// bookmark from the M4 build): saves are refused, and a read-write bookmark made for
    /// the path (the user chose it again) lifts it.
    private let readOnlyGrants = Mutex<Set<String>>([])
    func grantReadOnly(_ url: URL) { readOnlyGrants.withLock { _ = $0.insert(url.path) } }
    private func isReadOnlyGrant(_ url: URL) -> Bool { readOnlyGrants.withLock { $0.contains(url.path) } }

    func writeAccess(_ url: URL) -> FileWriteAccess {
        isReadOnlyGrant(url) ? .readOnlyGrant : FileWriteAccess.of(url)
    }

    /// Paths whose file gives no read-write bookmark (no write permission).
    private let readOnlyFiles = Mutex<Set<String>>([])
    func refuseReadWriteBookmark(_ url: URL) { readOnlyFiles.withLock { _ = $0.insert(url.path) } }

    /// How often the file at a path was deleted and made again: older bookmarks lead nowhere.
    private let remade = Mutex<[String: Int]>([:])
    func breakBookmarks(of url: URL) { remade.withLock { $0[url.path, default: 0] += 1 } }
    private func parts(_ bookmark: Data) -> (path: String, made: Int) {
        let parts = String(decoding: bookmark, as: UTF8.self).components(separatedBy: "#")
        return (parts[0], parts.count > 1 ? Int(parts[1]) ?? 0 : 0)
    }
    func storedPath(_ bookmark: Data) -> String? { parts(bookmark).path }

    /// Every read waits this long first (to catch an unlock in flight).
    func setDelay(_ delay: Duration?) { state.withLock { $0.delay = delay } }

    func read(_ url: URL) async throws -> Data {
        let delay = state.withLock { s -> Duration? in
            s.reads += 1
            return s.delay
        }
        if let delay { try await Task.sleep(for: delay) }
        return try Data(contentsOf: url)
    }

    func makeBookmark(for url: URL, readWrite: Bool) -> Data? {
        if readWrite {
            if readOnlyFiles.withLock({ $0.contains(url.path) }) { return nil }
            readOnlyGrants.withLock { _ = $0.remove(url.path) }
        }
        let made = remade.withLock { $0[url.path] ?? 0 }
        return Data((made == 0 ? url.path : "\(url.path)#\(made)").utf8)
    }

    /// The shared bookmark is the path too (plain), as the AutoFill fakes read it.
    func makeSharedReference(fromBookmark bookmark: Data, readWrite: Bool) -> SharedFileReference? {
        SharedFileReference(plain: bookmark)
    }

    func resolve(_ bookmark: Data) throws -> ResolvedBookmark {
        let (path, made) = parts(bookmark)
        guard made == remade.withLock({ $0[path] ?? 0 }) else { throw PlatformError.bookmarkFailed }
        return ResolvedBookmark(url: URL(filePath: path), isStale: false)
    }

    /// Counted as a read; the identity comes from the real reader.
    func readSnapshot(_ url: URL) async throws -> FileSnapshot {
        _ = try await read(url)
        return try await FileReader().read(url)
    }

    /// Saves through the real writer (temporary files in the test folders).
    func save(
        _ data: Data, to url: URL, expected: FileIdentity,
        verify: @escaping @Sendable (Data) async throws -> Void,
        backups: BackupPolicy?, watcher: FileChangeWatcher?
    ) async throws -> FileIdentity {
        if isReadOnlyGrant(url) { throw PlatformError.accessDenied }
        return try await DatabaseFileWriter().save(
            data: data, to: url, expected: expected, verify: verify, backups: backups,
            presenter: watcher)
    }

    func create(
        _ data: Data, at url: URL, verify: @escaping @Sendable (Data) async throws -> Void
    ) async throws -> FileIdentity {
        try await DatabaseFileWriter().create(data: data, at: url, verify: verify)
    }
}

/// Quick unlock against the real core, with the password standing in for the material.
struct FakeQuickUnlockClient: QuickUnlockClient {
    var password: String
    /// What `skipsKdf` answers (the fake's material always runs the KDF when opening).
    var skipsKdf = true
    var isSupported: Bool { true }

    func skipsKdf(bytes: Data, material: Data) -> Bool { skipsKdf }

    func material(of vault: Vault) throws -> Data { Data(("material:" + password).utf8) }

    func open(bytes: Data, material: Data, cancel: CancelToken?) throws -> Vault {
        let text = String(decoding: material, as: UTF8.self)
        guard text.hasPrefix("material:") else { throw VaultError.WrongKey }
        return try Vault.open(
            bytes: bytes, credentials: .password(String(text.dropFirst(9))), cancel: cancel)
    }
}

/// A quick-unlock store whose `load` (the Touch ID prompt) can be held back, and made to
/// fail, to catch what happens meanwhile. Open (no waiting) unless `close()` is called.
final class GatedQuickUnlockStore: QuickUnlockStore {
    let inner: InMemoryQuickUnlockStore
    private let state = Mutex<(open: Bool, waiting: Int, loads: Int, failure: PlatformError?)>(
        (true, 0, 0, nil))

    init(inner: InMemoryQuickUnlockStore) { self.inner = inner }

    /// How many prompts were asked for.
    var loads: Int { state.withLock { $0.loads } }
    /// How many prompts are held back now.
    var waiting: Int { state.withLock { $0.waiting } }
    func close() { state.withLock { $0.open = false } }
    /// Lets held prompts go on; with `failure`, the next one fails with it.
    func open(failing failure: PlatformError? = nil) {
        state.withLock {
            $0.open = true
            $0.failure = failure
        }
    }

    var isAvailable: Bool { inner.isAvailable }
    func store(blob: Data, for id: UUID) throws { try inner.store(blob: blob, for: id) }
    func remove(for id: UUID) throws { try inner.remove(for: id) }
    func storedDate(for id: UUID) throws -> Date? { try inner.storedDate(for: id) }

    func load(for id: UUID, reason: String) async throws -> Data {
        state.withLock {
            $0.loads += 1
            $0.waiting += 1
        }
        defer { state.withLock { $0.waiting -= 1 } }
        while !state.withLock({ $0.open }) { try await Task.sleep(for: .milliseconds(5)) }
        let failure = state.withLock { s -> PlatformError? in
            defer { s.failure = nil }
            return s.failure
        }
        if let failure { throw failure }
        return try await inner.load(for: id, reason: reason)
    }
}

/// Holds the library snapshot of a freshly opened vault back until `open()` (or until the
/// vault is locked), to catch a lock, a cancel or a setting change while it is built.
final class SnapshotGate: Sendable {
    private let state = Mutex<(vault: Vault?, open: Bool)>((nil, false))

    /// The vault whose snapshot is being built, once it started.
    var started: Vault? { state.withLock { $0.vault } }
    func open() { state.withLock { $0.open = true } }

    /// The loader to put in `SessionServices.loadSnapshot`.
    var loader: @Sendable (Vault, CancelToken?) throws -> LibrarySnapshot {
        { [self] vault, cancel in
            state.withLock { $0.vault = vault }
            let deadline = Date().addingTimeInterval(5)
            while !state.withLock({ $0.open }), !vault.isLocked(), Date() < deadline {
                Thread.sleep(forTimeInterval: 0.005)
            }
            return try LibrarySnapshot.load(from: vault, cancel: cancel)
        }
    }
}

/// Waits (up to about five seconds) for `value` to be non-nil.
@MainActor
func waitFor<T>(_ value: @MainActor () -> T?) async -> T? {
    for _ in 0..<500 {
        if let found = value() { return found }
        try? await Task.sleep(for: .milliseconds(10))
    }
    return value()
}

/// Runs code that blocks, such as a browser question waiting for its answer, on a thread of
/// its own, as the app does. A task would hold one of the few threads all tasks share, and a
/// Mac with three cores has only three.
func onThread<T: Sendable>(_ body: @escaping @Sendable () -> T) -> Task<T, Never> {
    Task.detached {
        await withCheckedContinuation { done in
            Thread.detachNewThread { done.resume(returning: body()) }
        }
    }
}

/// A clock tests move by hand.
final class TestClock: Sendable {
    private let time: Mutex<Date>
    init(_ date: Date) { time = Mutex(date) }
    var now: Date { time.withLock { $0 } }
    func set(_ date: Date) { time.withLock { $0 = date } }
    func advance(days: Double) { time.withLock { $0 = $0.addingTimeInterval(days * 86_400) } }
}

/// An app model over fakes and a fresh defaults suite.
@MainActor
struct TestApp {
    let app: AppModel
    let clipboard: InMemoryClipboard
    let store: InMemoryQuickUnlockStore
    /// The store the app uses: `store` behind a gate that can hold the Touch ID prompt.
    let quickUnlockGate: GatedQuickUnlockStore
    let files: FakeFileAccess
    let clock: TestClock
    let defaults: UserDefaults

    init(
        quickUnlockPassword: String = fastPassword, quickUnlockAvailable: Bool = true,
        quickUnlockClient: (any QuickUnlockClient)? = nil,
        now: Date = Date(unixSeconds: 1_700_000_000)
    ) {
        let suite = "KPZUITests.\(UUID().uuidString)"
        let defaults = UserDefaults(suiteName: suite) ?? .standard
        defaults.removePersistentDomain(forName: suite)
        self.defaults = defaults
        clipboard = InMemoryClipboard()
        store = InMemoryQuickUnlockStore(isAvailable: quickUnlockAvailable)
        quickUnlockGate = GatedQuickUnlockStore(inner: store)
        files = FakeFileAccess()
        let clock = TestClock(now)
        self.clock = clock
        app = AppModel(
            settings: AppSettings(defaults: defaults),
            recents: RecentDatabases(defaults: defaults), clipboard: clipboard,
            quickUnlock: quickUnlockGate, bookmarks: BookmarkStore(), fileReader: FileReader(),
            quickUnlockClient: quickUnlockClient
                ?? FakeQuickUnlockClient(password: quickUnlockPassword),
            files: files, defaults: defaults, now: { clock.now })
    }

    /// Opens and unlocks a fixture; returns the session.
    func unlocked(_ name: String = fastFixture, password: String = fastPassword) async
        -> DatabaseSession
    {
        let session = app.open(url: fixtureURL(name))
        session.unlockForm.password = password
        await session.unlock()
        return session
    }
}
