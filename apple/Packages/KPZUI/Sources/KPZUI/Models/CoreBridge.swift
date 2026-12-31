// The seams between the models and the outside: reading files (KPZPlatform), running core
// calls off the main actor, quick-unlock material (FFI, D20) and the words for failures.
// Tests replace the file access, the quick-unlock client and the clock with fakes.

import Foundation
import KPZCore
import KPZPlatform

// MARK: - Off the main actor

/// Runs a synchronous core call on a background thread. `Vault` is thread-safe behind its
/// own mutex, so any task may call it; the KDF and searches must not block the main actor.
func offMain<T: Sendable>(_ body: @escaping @Sendable () throws -> T) async throws -> T {
    try await Task.detached(priority: .userInitiated) { try body() }.value
}

// MARK: - Files

/// How the models reach files: bookmarks and coordinated reads.
protocol DatabaseFileAccess: Sendable {
    /// Reads a whole file (database or key file), opening security-scoped access around it.
    func read(_ url: URL) async throws -> Data
    /// A bookmark for a file the user picked; nil when the system refuses one. Databases
    /// get read-write bookmarks (M5), key files read-only ones.
    func makeBookmark(for url: URL, readWrite: Bool) -> Data?
    /// Resolves a stored bookmark.
    func resolve(_ bookmark: Data) throws -> ResolvedBookmark
    /// Where the file was when the bookmark was made, also when it is gone; nil when unknown.
    func storedPath(_ bookmark: Data) -> String?
    /// Reads a database with the identity it was read at (change detection, D11).
    func readSnapshot(_ url: URL) async throws -> FileSnapshot
    /// Safe save (D11): throws `PlatformError.fileChanged` with the newer file when the
    /// file is no longer `expected`; on any failure the original is untouched.
    func save(
        _ data: Data, to url: URL, expected: FileIdentity,
        verify: @escaping @Sendable (Data) async throws -> Void,
        backups: BackupPolicy?, watcher: FileChangeWatcher?
    ) async throws -> FileIdentity
    /// Writes a new database; never replaces an existing file.
    func create(
        _ data: Data, at url: URL, verify: @escaping @Sendable (Data) async throws -> Void
    ) async throws -> FileIdentity
    /// Bookmarks the AutoFill extension can resolve, for the file of the app's bookmark
    /// `bookmark`; nil when there is no app group or the system refuses.
    func makeSharedReference(fromBookmark bookmark: Data, readWrite: Bool) -> SharedFileReference?
    /// Whether the file may be written, and if not, whether choosing it again would help.
    func writeAccess(_ url: URL) -> FileWriteAccess
}

extension DatabaseFileAccess {
    func makeSharedReference(fromBookmark bookmark: Data, readWrite: Bool) -> SharedFileReference? {
        nil
    }

    func writeAccess(_ url: URL) -> FileWriteAccess { .writable }

    func storedPath(_ bookmark: Data) -> String? { nil }

    func makeBookmark(for url: URL) -> Data? { makeBookmark(for: url, readWrite: false) }

    func readSnapshot(_ url: URL) async throws -> FileSnapshot {
        let data = try await read(url)
        return FileSnapshot(data: data, identity: FileIdentity(size: Int64(data.count), modificationDate: nil))
    }
}

/// The real access: `BookmarkStore` and `FileReader` from KPZPlatform.
struct PlatformFileAccess: DatabaseFileAccess {
    var bookmarks: BookmarkStore
    var reader: FileReader
    /// The app group's owner file for document-scoped bookmarks; nil without an app group
    /// (then no shared bookmarks are made).
    var sharedOwner: URL? = nil

    func makeSharedReference(fromBookmark bookmark: Data, readWrite: Bool) -> SharedFileReference? {
        #if os(macOS)
            guard sharedOwner != nil else { return nil }
        #endif
        // The phone has no app group: its extension gets plain bookmarks through the keychain.
        guard let url = try? bookmarks.resolve(bookmark).url else { return nil }
        return try? bookmarks.withAccess(to: url) {
            bookmarks.makeSharedReference(for: url, readWrite: readWrite, owner: sharedOwner)
        }
    }

    func writeAccess(_ url: URL) -> FileWriteAccess {
        let started = bookmarks.startAccess(url)
        defer { if started { bookmarks.stopAccess(url) } }
        return FileWriteAccess.of(url)
    }

    func read(_ url: URL) async throws -> Data {
        // A URL from the open panel or a resolved bookmark is security-scoped; others
        // (tests, files inside the container) are readable without it.
        let started = bookmarks.startAccess(url)
        defer { if started { bookmarks.stopAccess(url) } }
        return try await reader.read(url).data
    }

    func makeBookmark(for url: URL, readWrite: Bool) -> Data? {
        let started = bookmarks.startAccess(url)
        defer { if started { bookmarks.stopAccess(url) } }
        return try? bookmarks.makeBookmark(for: url, readWrite: readWrite)
    }

    func resolve(_ bookmark: Data) throws -> ResolvedBookmark {
        try bookmarks.resolve(bookmark)
    }

    func storedPath(_ bookmark: Data) -> String? { BookmarkStore.storedPath(bookmark) }

    func readSnapshot(_ url: URL) async throws -> FileSnapshot {
        let started = bookmarks.startAccess(url)
        defer { if started { bookmarks.stopAccess(url) } }
        return try await reader.read(url)
    }

    func save(
        _ data: Data, to url: URL, expected: FileIdentity,
        verify: @escaping @Sendable (Data) async throws -> Void,
        backups: BackupPolicy?, watcher: FileChangeWatcher?
    ) async throws -> FileIdentity {
        let started = bookmarks.startAccess(url)
        defer { if started { bookmarks.stopAccess(url) } }
        return try await DatabaseFileWriter(maximumSize: reader.maximumSize).save(
            data: data, to: url, expected: expected, verify: verify, backups: backups,
            presenter: watcher)
    }

    func create(
        _ data: Data, at url: URL, verify: @escaping @Sendable (Data) async throws -> Void
    ) async throws -> FileIdentity {
        let started = bookmarks.startAccess(url)
        defer { if started { bookmarks.stopAccess(url) } }
        return try await DatabaseFileWriter(maximumSize: reader.maximumSize).create(
            data: data, at: url, verify: verify)
    }
}

/// Files at cloud services beside the ones of `base` (D39), told apart by their address.
struct CloudFileAccess: DatabaseFileAccess {
    var base: any DatabaseFileAccess
    var cloud: any CloudFiles

    func read(_ url: URL) async throws -> Data {
        CloudAddress.isCloud(url) ? try await cloud.read(url).data : try await base.read(url)
    }

    func makeBookmark(for url: URL, readWrite: Bool) -> Data? {
        CloudAddress.bookmark(for: url) ?? base.makeBookmark(for: url, readWrite: readWrite)
    }

    func resolve(_ bookmark: Data) throws -> ResolvedBookmark {
        if let url = CloudAddress.url(fromBookmark: bookmark) {
            return ResolvedBookmark(url: url, isStale: false)
        }
        return try base.resolve(bookmark)
    }

    func storedPath(_ bookmark: Data) -> String? {
        CloudAddress.url(fromBookmark: bookmark) == nil ? base.storedPath(bookmark) : nil
    }

    func readSnapshot(_ url: URL) async throws -> FileSnapshot {
        CloudAddress.isCloud(url) ? try await cloud.read(url) : try await base.readSnapshot(url)
    }

    func save(
        _ data: Data, to url: URL, expected: FileIdentity,
        verify: @escaping @Sendable (Data) async throws -> Void,
        backups: BackupPolicy?, watcher: FileChangeWatcher?
    ) async throws -> FileIdentity {
        guard CloudAddress.isCloud(url) else {
            return try await base.save(
                data, to: url, expected: expected, verify: verify, backups: backups,
                watcher: watcher)
        }
        return try await cloud.save(
            data, to: url, expected: expected, verify: verify, backups: backups)
    }

    func create(
        _ data: Data, at url: URL, verify: @escaping @Sendable (Data) async throws -> Void
    ) async throws -> FileIdentity {
        guard !CloudAddress.isCloud(url) else { throw CloudProblem.unexpected }
        return try await base.create(data, at: url, verify: verify)
    }

    func makeSharedReference(fromBookmark bookmark: Data, readWrite: Bool) -> SharedFileReference? {
        if let url = CloudAddress.url(fromBookmark: bookmark) {
            return SharedFileReference(cloud: url)
        }
        return base.makeSharedReference(fromBookmark: bookmark, readWrite: readWrite)
    }

    func writeAccess(_ url: URL) -> FileWriteAccess {
        CloudAddress.isCloud(url) ? .writable : base.writeAccess(url)
    }
}

/// True when two URLs name the same file: the same file-system object where the system can
/// tell, else the same resolved path.
func sameFile(_ a: URL, _ b: URL) -> Bool {
    guard a.isFileURL, b.isFileURL else { return a == b }
    let pathA = a.standardizedFileURL.resolvingSymlinksInPath().path
    let pathB = b.standardizedFileURL.resolvingSymlinksInPath().path
    if pathA == pathB { return true }
    let key: Set<URLResourceKey> = [.fileResourceIdentifierKey]
    guard let idA = try? a.resourceValues(forKeys: key).fileResourceIdentifier,
        let idB = try? b.resourceValues(forKeys: key).fileResourceIdentifier
    else { return false }
    return idA.isEqual(idB)
}

// MARK: - Quick unlock material (D20)

/// The core side of quick unlock: the secret material of an unlocked vault, and opening a
/// file from it. Kept behind this protocol so tests use a fake and the FFI can change.
protocol QuickUnlockClient: Sendable {
    /// False while the core offers no quick-unlock material (then the feature is hidden).
    var isSupported: Bool { get }
    /// The material to keep for `vault` (composite key, transformed key, KDF fingerprint).
    /// Secret: it goes straight to the `QuickUnlockStore`.
    func material(of vault: Vault) throws -> Data
    /// Opens `bytes` with `material`. Runs the KDF only when the file's KDF changed.
    func open(bytes: Data, material: Data, cancel: CancelToken?) throws -> Vault
    /// True when `vault`, opened with `open(bytes:material:cancel:)`, had to run the KDF
    /// because the file's KDF changed: the stored material should be refreshed.
    func materialIsStale(after vault: Vault) -> Bool
    /// True when `material` opens `bytes` without running the KDF (the file's KDF seed and
    /// parameters are the ones the material was made for). Cheap: no derivation.
    func skipsKdf(bytes: Data, material: Data) -> Bool
}

extension QuickUnlockClient {
    func materialIsStale(after vault: Vault) -> Bool { false }
}

/// The binding to the core: `quickUnlockMaterial()` and `Vault.openWithQuickUnlock` (D20).
struct CoreQuickUnlockClient: QuickUnlockClient {
    var isSupported: Bool { true }

    func material(of vault: Vault) throws -> Data {
        try vault.quickUnlockMaterial()
    }

    func open(bytes: Data, material: Data, cancel: CancelToken?) throws -> Vault {
        try Vault.openWithQuickUnlock(bytes: bytes, material: material, cancel: cancel)
    }

    func materialIsStale(after vault: Vault) -> Bool {
        (try? vault.unlockPath()) == .quickUnlockWithKdf
    }

    func skipsKdf(bytes: Data, material: Data) -> Bool {
        quickUnlockSkipsKdf(bytes: bytes, material: material)
    }
}

// MARK: - Failures in words

/// Why an unlock failed, in words the user can act on (UX.md, Unlock form). No case carries
/// data, so a message never holds a path, a name or a secret.
public enum UnlockFailure: Sendable, Equatable {
    case wrongKey
    case invalidKeyFile
    case noCredentials
    case notKeePass
    case damaged
    case unsupported
    case tooLarge
    case noAccess
    case unreadable
    case quickUnlockExpired
    case quickUnlockFailed
    /// AutoFill: the file's key derivation needs more memory than the extension may use.
    case unlockInApp
    /// AutoFill: the extension cannot reach the file (the app has not shared it yet).
    case openInAppFirst
    /// AutoFill: the database is opened with a hardware key; the extension has no access
    /// to keys (D27), so it neither asks for a password nor reports a wrong one.
    case needsHardwareKey
    /// The hardware key (M7): see `HardwareKeyProblem`.
    case hardwareKey(HardwareKeyProblem)
    /// The cloud service (D39).
    case cloud(CloudProblem)
    case other

    /// The text the unlock form shows.
    public var message: String {
        switch self {
        case .wrongKey: String(localized: "Wrong password or key file.", bundle: .module)
        case .invalidKeyFile: String(localized: "This key file cannot be used.", bundle: .module)
        case .noCredentials: String(localized: "Enter the password or choose a key file.", bundle: .module)
        case .notKeePass: String(localized: "This is not a KeePass database.", bundle: .module)
        case .damaged: String(localized: "This file is damaged.", bundle: .module)
        case .unsupported: String(localized: "This format is not supported.", bundle: .module)
        case .tooLarge: String(localized: "This database is too large to open.", bundle: .module)
        case .noAccess:
            String(localized: "VaultBadger has no access to this file. Open it again.", bundle: .module)
        case .unreadable: String(localized: "The file could not be read.", bundle: .module)
        case .quickUnlockExpired:
            String(localized: "Quick unlock has expired. Enter the password.", bundle: .module)
        case .quickUnlockFailed:
            String(localized: "Quick unlock did not work. Enter the password.", bundle: .module)
        case .unlockInApp:
            String(localized: "This database needs more memory to unlock than AutoFill may use. Unlock it in VaultBadger, or enable Quick Unlock for it there.", bundle: .module)
        case .openInAppFirst:
            String(localized: "AutoFill cannot reach this database. Open it once in VaultBadger, then try again.", bundle: .module)
        case .needsHardwareKey:
            String(localized: "This database needs its hardware key. Open it in VaultBadger.", bundle: .module)
        case .hardwareKey(let problem): problem.message
        case .cloud(let problem): problem.message
        case .other: String(localized: "The database could not be opened.", bundle: .module)
        }
    }

    /// The failure for `error`; nil when the user cancelled (no message then).
    static func from(_ error: any Error) -> UnlockFailure? {
        if let error = error as? VaultError {
            switch error {
            case .WrongKey: return .wrongKey
            case .InvalidKeyFile: return .invalidKeyFile
            case .NoCredentials: return .noCredentials
            case .NotKdbx: return .notKeePass
            case .Damaged: return .damaged
            case .Unsupported, .UpgradeRequired: return .unsupported
            case .TooLarge: return .tooLarge
            case .Cancelled: return nil
            default: return .other
            }
        }
        if let error = error as? PlatformError {
            switch error {
            case .accessDenied, .bookmarkFailed: return .noAccess
            case .readFailed, .notFound: return .unreadable
            case .cancelled: return nil
            default: return .other
            }
        }
        if let error = error as? CloudProblem { return .cloud(error) }
        if error is CancellationError { return nil }
        if (error as NSError).domain == NSCocoaErrorDomain { return .unreadable }
        return .other
    }
}

extension CloudProblem {
    /// What happened and what to do, for every place that shows it.
    public var message: String {
        switch self {
        case .offline:
            String(localized: "The cloud service cannot be reached. Check the connection.", bundle: .module)
        case .signIn:
            String(localized: "The cloud service wants you to sign in again.", bundle: .module)
        case .fileMissing:
            String(localized: "The file is no longer in the cloud storage.", bundle: .module)
        case .readOnly:
            String(localized: "The cloud service does not let you change this file.", bundle: .module)
        case .noAccess:
            String(localized: "The cloud service does not let you use this file.", bundle: .module)
        case .noSpace:
            String(localized: "The cloud storage is full.", bundle: .module)
        case .tooLarge:
            String(localized: "This file is too large.", bundle: .module)
        case .notKept:
            String(localized: "The cloud service did not keep the file as it was sent.", bundle: .module)
        case .unexpected:
            String(localized: "The cloud service gave an unexpected answer.", bundle: .module)
        }
    }
}
