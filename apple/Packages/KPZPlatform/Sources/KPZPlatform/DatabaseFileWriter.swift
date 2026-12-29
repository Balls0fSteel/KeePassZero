// Safe saving (D11, SECURITY_DESIGN.md "Saving"): one coordinated write that re-checks the
// file, writes the new bytes to a temporary file on the same volume, flushes them, reads
// them back for the caller to verify, backs up the original and only then replaces it.
// Any failure before the replace leaves the original byte for byte as it was.

import CryptoKit
import Darwin
import Foundation

/// The steps of a save, in order. A failure names its step (`PlatformError.writeFailed`)
/// and tests inject faults by step.
public enum SaveStep: String, Sendable, CaseIterable {
    /// Reading the target's current identity and bytes.
    case check
    /// Writing the new bytes to the temporary file.
    case write
    /// Flushing the temporary file to the disk (F_FULLFSYNC).
    case sync
    /// Reading the temporary file back from the disk.
    case readBack
    /// The caller's verification of the bytes read back.
    case verify
    /// Copying the original into the backups.
    case backup
    /// Replacing the original with the temporary file (or moving a new file in place).
    case replace
}

/// Writes database files safely, off the calling thread. The caller opens security-scoped
/// access first (`BookmarkStore.withAccess`) and passes a verification closure (KPZPlatform
/// does not decrypt; the app's closure decrypts and compares with the vault in memory).
public struct DatabaseFileWriter: Sendable {
    /// A current file larger than this is not read back for the change check
    /// (`PlatformError.readFailed`).
    public var maximumSize: Int64

    /// Test seam: called before each step; a throw fails that step as a real failure would.
    let faultInjection: (@Sendable (SaveStep) throws -> Void)?
    /// Test seam: told the temporary file's URL once it is chosen.
    let temporaryFileObserver: (@Sendable (URL) -> Void)?

    public init(maximumSize: Int64 = 512 * 1024 * 1024) {
        self.init(maximumSize: maximumSize, faultInjection: nil, temporaryFileObserver: nil)
    }

    init(
        maximumSize: Int64 = 512 * 1024 * 1024,
        faultInjection: (@Sendable (SaveStep) throws -> Void)?,
        temporaryFileObserver: (@Sendable (URL) -> Void)? = nil
    ) {
        self.maximumSize = maximumSize
        self.faultInjection = faultInjection
        self.temporaryFileObserver = temporaryFileObserver
    }

    /// Saves `data` over the file at `url`, which must still be the version `expected`
    /// (from `FileReader.read` or the previous save). In one coordinated write
    /// (`.forReplacing`):
    ///
    /// 1. reads the current file; if it differs from `expected`, throws
    ///    `PlatformError.fileChanged` with its bytes and identity and writes nothing;
    /// 2. writes `data` to a new file in the item-replacement directory and flushes it;
    /// 3. reads that file back and calls `verify` with the bytes (a throw is `.verifyFailed`);
    /// 4. copies the current file into `backups` (when `keep` > 0; a failure fails the save);
    /// 5. checks the original bytes and metadata again, then replaces it with
    ///    `FileManager.replaceItemAt`, which keeps its metadata.
    ///
    /// Returns the new identity, with the digest of `data`. A failure before step 5 leaves
    /// the original untouched; the temporary file is always removed. `presenter` is the
    /// open file's `FileChangeWatcher`, so this write is not reported back to it.
    ///
    /// Errors: `.fileChanged`, `.fileMissing`, `.accessDenied` (the file is not writable
    /// here, checked before anything is written, or the replace was not permitted),
    /// `.readFailed` (current file too large), `.writeFailed(step)`, `.verifyFailed`.
    public func save(
        data: Data, to url: URL, expected: FileIdentity,
        verify: @escaping @Sendable (Data) async throws -> Void,
        backups: BackupPolicy?, presenter: FileChangeWatcher? = nil
    ) async throws -> FileIdentity {
        try await Self.onBackground {
            try self.coordinatedWrite(url, options: .forReplacing, presenter: presenter) {
                target in
                try self.saveLocked(
                    data: data, target: target, expected: expected, verify: verify,
                    backups: backups)
            }
        }
    }

    /// Creates a new database file at `url` with `data`, never replacing a file that is
    /// there: writes and flushes a temporary file, reads it back and verifies it as `save`
    /// does, then moves it in place with an exclusive rename. Throws `.fileExists` when a
    /// file is at `url` (before or appearing meanwhile); the rest as `save`.
    public func create(
        data: Data, at url: URL,
        verify: @escaping @Sendable (Data) async throws -> Void,
        presenter: FileChangeWatcher? = nil
    ) async throws -> FileIdentity {
        try await Self.onBackground {
            try self.coordinatedWrite(url, options: [], presenter: presenter) { target in
                try self.createLocked(data: data, target: target, verify: verify)
            }
        }
    }

    // MARK: - Steps

    private func saveLocked(
        data: Data, target: URL, expected: FileIdentity,
        verify: @escaping @Sendable (Data) async throws -> Void, backups: BackupPolicy?
    ) throws -> FileIdentity {
        let current = try step(.check) { () throws -> FileSnapshot in
            guard FileManager.default.fileExists(atPath: target.path) else {
                throw PlatformError.fileMissing
            }
            // A file this process may only read (a read-only scope, a locked file, no
            // permission) is refused before any temporary file or backup is written.
            guard FileManager.default.isWritableFile(atPath: target.path) else {
                throw PlatformError.accessDenied
            }
            var identity = try FileReader.identity(at: Self.fresh(target))
            guard identity.size <= maximumSize else { throw PlatformError.readFailed }
            let bytes = try FileReader.readExactly(target, size: identity.size)
            identity.contentDigest = Self.digest(bytes)
            return FileSnapshot(data: bytes, identity: identity)
        }
        if current.identity.differs(from: expected) {
            throw PlatformError.fileChanged(current)
        }
        // A file this app could not read back is never written (the reader's limit).
        guard Int64(data.count) <= maximumSize else { throw PlatformError.writeFailed(.write) }

        let folder = try replacementDirectory(for: target)
        defer { try? FileManager.default.removeItem(at: folder) }
        let temporary = folder.appendingPathComponent(
            "\(UUID().uuidString).tmp", isDirectory: false)
        defer { try? FileManager.default.removeItem(at: temporary) }
        try writeVerified(data, to: temporary, verify: verify)

        if let backups, backups.keep > 0 {
            try step(.backup) {
                try backups.store.add(current.data, key: backups.key, keep: backups.keep)
            }
        }

        try step(.replace) {
            // A writer that does not coordinate may have changed the file while ours was
            // written and verified. Sync clients can preserve both size and date.
            // Compare in chunks to avoid another database-sized allocation on success.
            let unchanged = try Self.matches(target, current.data)
            var now = try FileReader.identity(at: Self.fresh(target))
            if !unchanged || now.differs(from: current.identity) {
                guard now.size <= maximumSize else { throw PlatformError.readFailed }
                let bytes = try FileReader.readExactly(target, size: now.size)
                now.contentDigest = Self.digest(bytes)
                throw PlatformError.fileChanged(FileSnapshot(data: bytes, identity: now))
            }
            _ = try FileManager.default.replaceItemAt(target, withItemAt: temporary)
        }
        return newIdentity(at: target, data: data)
    }

    private static func matches(_ url: URL, _ expected: Data) throws -> Bool {
        let file = try FileHandle(forReadingFrom: url)
        defer { try? file.close() }
        var offset = expected.startIndex
        while let chunk = try file.read(upToCount: 1024 * 1024), !chunk.isEmpty {
            guard chunk.count <= expected.endIndex - offset,
                chunk == expected[offset..<(offset + chunk.count)]
            else { return false }
            offset += chunk.count
        }
        return offset == expected.endIndex
    }

    private func createLocked(
        data: Data, target: URL, verify: @escaping @Sendable (Data) async throws -> Void
    ) throws -> FileIdentity {
        try step(.check) {
            if FileManager.default.fileExists(atPath: target.path) {
                throw PlatformError.fileExists
            }
        }
        let folder = try replacementDirectory(for: target.deletingLastPathComponent())
        defer { try? FileManager.default.removeItem(at: folder) }
        let temporary = folder.appendingPathComponent(
            "\(UUID().uuidString).tmp", isDirectory: false)
        defer { try? FileManager.default.removeItem(at: temporary) }
        try writeVerified(data, to: temporary, verify: verify)

        try step(.replace) {
            // Exclusive: fails with EEXIST rather than replace a file that appeared.
            guard renamex_np(temporary.path, target.path, UInt32(RENAME_EXCL)) == 0 else {
                throw errno == EEXIST ? PlatformError.fileExists : .writeFailed(.replace)
            }
        }
        return newIdentity(at: target, data: data)
    }

    /// Steps 2 and 3: write, flush, read back, verify.
    private func writeVerified(
        _ data: Data, to temporary: URL,
        verify: @escaping @Sendable (Data) async throws -> Void
    ) throws {
        temporaryFileObserver?(temporary)
        let fd = try step(.write) { () throws -> Int32 in
            let fd = open(temporary.path, O_WRONLY | O_CREAT | O_EXCL | O_CLOEXEC, 0o600)
            guard fd >= 0 else { throw PlatformError.writeFailed(.write) }
            return fd
        }
        var isOpen = true
        defer { if isOpen { close(fd) } }
        try step(.write) { try Self.writeAll(data, to: fd) }
        try step(.sync) {
            // F_FULLFSYNC asks the drive to flush its cache too; fsync where unsupported.
            if fcntl(fd, F_FULLFSYNC) == -1, fsync(fd) != 0 {
                if errno == ENOSPC || errno == EDQUOT { throw PlatformError.diskFull }
                throw PlatformError.writeFailed(.sync)
            }
        }
        isOpen = false
        guard close(fd) == 0 else { throw PlatformError.writeFailed(.write) }

        let back = try step(.readBack) {
            try FileReader.readExactly(temporary, size: Int64(data.count))
        }
        guard back == data else { throw PlatformError.writeFailed(.readBack) }

        do {
            try faultInjection?(.verify)
            try Self.runBlocking { try await verify(back) }
        } catch {
            throw PlatformError.verifyFailed
        }
    }

    private func replacementDirectory(for url: URL) throws -> URL {
        try step(.write) {
            try FileManager.default.url(
                for: .itemReplacementDirectory, in: .userDomainMask, appropriateFor: url,
                create: true)
        }
    }

    /// The identity after a successful write. If the file system will not say, size alone
    /// with the digest (the next save then sees a different date and reports the file as
    /// changed, which a merge with identical bytes resolves).
    private func newIdentity(at target: URL, data: Data) -> FileIdentity {
        var identity =
            (try? FileReader.identity(at: Self.fresh(target)))
            ?? FileIdentity(size: Int64(data.count), modificationDate: nil)
        identity.contentDigest = Self.digest(data)
        return identity
    }

    /// Runs `body` as step `step`: the fault seam first, then the body. Platform errors
    /// pass through; a permission refusal becomes `.accessDenied` (so a caller can try
    /// another way in, and the user hears the file is read-only); anything else becomes
    /// `.writeFailed(step)`, or `.diskFull` when there was no room.
    private func step<T>(_ step: SaveStep, _ body: () throws -> T) throws -> T {
        do {
            try faultInjection?(step)
            return try body()
        } catch let error as PlatformError {
            throw error
        } catch where Self.isPermissionDenied(error) {
            throw PlatformError.accessDenied
        } catch where Self.isDiskFull(error) {
            throw PlatformError.diskFull
        } catch {
            throw PlatformError.writeFailed(step)
        }
    }

    /// True for the errors the system gives when a write is not permitted: Cocoa's
    /// no-permission codes (`replaceItemAt`) and POSIX EPERM or EACCES, also as the
    /// underlying error.
    static func isPermissionDenied(_ error: any Error) -> Bool {
        let error = error as NSError
        if error.domain == NSCocoaErrorDomain,
            error.code == CocoaError.fileWriteNoPermission.rawValue
                || error.code == CocoaError.fileReadNoPermission.rawValue
        {
            return true
        }
        if error.domain == NSPOSIXErrorDomain, error.code == Int(EPERM) || error.code == Int(EACCES)
        {
            return true
        }
        if let underlying = error.userInfo[NSUnderlyingErrorKey] as? NSError {
            return isPermissionDenied(underlying)
        }
        return false
    }

    /// True when a write found no room: the disk or the user's quota is full.
    static func isDiskFull(_ error: any Error) -> Bool {
        let error = error as NSError
        if error.domain == NSCocoaErrorDomain, error.code == CocoaError.fileWriteOutOfSpace.rawValue { return true }
        if error.domain == NSPOSIXErrorDomain, error.code == Int(ENOSPC) || error.code == Int(EDQUOT) { return true }
        return (error.userInfo[NSUnderlyingErrorKey] as? NSError).map(isDiskFull) ?? false
    }

    // MARK: - Helpers

    private func coordinatedWrite<T>(
        _ url: URL, options: NSFileCoordinator.WritingOptions, presenter: FileChangeWatcher?,
        _ body: (URL) throws -> T
    ) throws -> T {
        var coordinationError: NSError?
        var result: Result<T, any Error>?
        NSFileCoordinator(filePresenter: presenter).coordinate(
            writingItemAt: url, options: options, error: &coordinationError
        ) { target in
            result = Result { try body(target) }
        }
        guard let result else {
            if let coordinationError, coordinationError.domain == NSCocoaErrorDomain,
                coordinationError.code == CocoaError.fileWriteNoPermission.rawValue
                    || coordinationError.code == CocoaError.fileReadNoPermission.rawValue
            {
                throw PlatformError.accessDenied
            }
            throw PlatformError.writeFailed(.check)
        }
        return try result.get()
    }

    private static func writeAll(_ data: Data, to fd: Int32) throws {
        try data.withUnsafeBytes { (buffer: UnsafeRawBufferPointer) in
            guard var pointer = buffer.baseAddress else { return }
            var left = buffer.count
            while left > 0 {
                let written = Darwin.write(fd, pointer, min(left, 1 << 30))
                if written < 0 {
                    if errno == EINTR { continue }
                    if errno == ENOSPC || errno == EDQUOT { throw PlatformError.diskFull }
                    throw PlatformError.writeFailed(.write)
                }
                if written == 0 { throw PlatformError.writeFailed(.write) }
                left -= written
                pointer += written
            }
        }
    }

    /// A URL without cached resource values (they would show the file before the write).
    private static func fresh(_ url: URL) -> URL {
        URL(fileURLWithPath: url.path, isDirectory: false)
    }

    private static func digest(_ data: Data) -> Data {
        Data(SHA256.hash(data: data))
    }

    /// Runs `body` on a global queue (coordination blocks its thread) and resumes with the
    /// result.
    private static func onBackground<T: Sendable>(
        _ body: @escaping @Sendable () throws -> T
    ) async throws -> T {
        try await withCheckedThrowingContinuation { continuation in
            DispatchQueue.global(qos: .userInitiated).async {
                continuation.resume(with: Result { try body() })
            }
        }
    }

    /// Waits on this (non-cooperative) thread for an async closure: the coordinated write
    /// must stay open while the caller verifies.
    private static func runBlocking(_ body: @escaping @Sendable () async throws -> Void) throws {
        let outcome = Outcome()
        let done = DispatchSemaphore(value: 0)
        Task.detached(priority: .userInitiated) {
            do {
                try await body()
            } catch {
                outcome.fail()
            }
            done.signal()
        }
        done.wait()
        if outcome.failed { throw PlatformError.verifyFailed }
    }
}

/// Whether the verification threw, set on another thread.
private final class Outcome: @unchecked Sendable {
    private let lock = NSLock()
    private var value = false

    var failed: Bool { lock.withLock { value } }
    func fail() { lock.withLock { value = true } }
}
