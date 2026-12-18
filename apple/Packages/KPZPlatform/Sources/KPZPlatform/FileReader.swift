// Coordinated reads through NSFileCoordinator, so files in iCloud Drive and other file
// providers are downloaded and not read half-written (ARCHITECTURE.md, KPZPlatform).

import CryptoKit
import Foundation

/// What identifies one version of a file: if any part changes, the file changed (D11).
public struct FileIdentity: Sendable, Equatable, Hashable {
    /// Size in bytes.
    public var size: Int64
    /// Content modification date, when the file system gives one.
    public var modificationDate: Date?
    /// SHA-256 of the contents, when they were read (nil from `FileReader.identity(of:)`,
    /// which does not read them). Two identities with digests differ when the digests do.
    public var contentDigest: Data?

    public init(size: Int64, modificationDate: Date?, contentDigest: Data? = nil) {
        self.size = size
        self.modificationDate = modificationDate
        self.contentDigest = contentDigest
    }

    /// True when `other` describes a different version of the file. Size and date are
    /// compared always, the digests only when both sides have one.
    public func differs(from other: FileIdentity) -> Bool {
        if size != other.size || modificationDate != other.modificationDate { return true }
        if let mine = contentDigest, let theirs = other.contentDigest { return mine != theirs }
        return false
    }
}

/// A file's bytes and the identity they were read at. Prints as redacted (it travels in
/// `PlatformError.fileChanged`, and errors must not show contents).
public struct FileSnapshot: Sendable, Equatable, CustomStringConvertible,
    CustomDebugStringConvertible
{
    public var data: Data
    public var identity: FileIdentity

    public init(data: Data, identity: FileIdentity) {
        self.data = data
        self.identity = identity
    }

    public var description: String { "FileSnapshot(redacted)" }
    public var debugDescription: String { description }
}

/// Reads whole files with file coordination. The caller opens security-scoped access first
/// (`BookmarkStore.withAccess`).
public struct FileReader: Sendable {
    /// Files larger than this are refused before reading (the core has its own limit too).
    public var maximumSize: Int64

    public init(maximumSize: Int64 = 512 * 1024 * 1024) {
        self.maximumSize = maximumSize
    }

    /// Reads the file at `url` under a coordinated read, off the calling thread. Size and
    /// modification date are taken inside the coordinated block, with the bytes.
    ///
    /// Throws `PlatformError.readFailed` (also for files over `maximumSize`, directories and
    /// files that change size while read) or `.accessDenied` when the system refuses.
    public func read(_ url: URL) async throws -> FileSnapshot {
        let limit = maximumSize
        return try await Self.coordinated(url) { readURL in
            let before = try Self.identity(at: readURL)
            guard before.size <= limit else { throw PlatformError.readFailed }
            let data = try Self.readExactly(readURL, size: before.size)
            var identity = before
            identity.contentDigest = Data(SHA256.hash(data: data))
            return FileSnapshot(data: data, identity: identity)
        }
    }

    /// The file's current identity without reading its contents (change detection).
    public func identity(of url: URL) throws -> FileIdentity {
        var coordinationError: NSError?
        var result: Result<FileIdentity, PlatformError> = .failure(.readFailed)
        NSFileCoordinator(filePresenter: nil).coordinate(
            readingItemAt: url, options: [.immediatelyAvailableMetadataOnly],
            error: &coordinationError
        ) { readURL in
            result = Result { try Self.identity(at: readURL) }
                .mapError { $0 as? PlatformError ?? .readFailed }
        }
        if coordinationError != nil { throw PlatformError.readFailed }
        return try result.get()
    }

    // MARK: - Private

    /// Reads exactly `size` bytes from one open handle. Never takes in more than `size + 1`
    /// bytes, so a file that grows or is replaced after its size was taken cannot exceed
    /// the limit in memory; any other length is `readFailed`.
    static func readExactly(_ url: URL, size: Int64) throws -> Data {
        guard size >= 0, size < Int64(Int.max) else { throw PlatformError.readFailed }
        let handle: FileHandle
        do {
            handle = try FileHandle(forReadingFrom: url)
        } catch let error as CocoaError where error.code == .fileReadNoPermission {
            throw PlatformError.accessDenied
        } catch {
            throw PlatformError.readFailed
        }
        defer { try? handle.close() }
        var data = Data(capacity: Int(size))
        let wanted = Int(size) + 1
        do {
            while data.count < wanted {
                let chunk = min(wanted - data.count, 8 * 1024 * 1024)
                guard let part = try handle.read(upToCount: chunk), !part.isEmpty else { break }
                data.append(part)
            }
        } catch {
            throw PlatformError.readFailed
        }
        guard Int64(data.count) == size else { throw PlatformError.readFailed }
        return data
    }

    static func identity(at url: URL) throws -> FileIdentity {
        let values: URLResourceValues
        do {
            values = try url.resourceValues(forKeys: [
                .fileSizeKey, .contentModificationDateKey, .isRegularFileKey,
            ])
        } catch let error as CocoaError where error.code == .fileReadNoPermission {
            throw PlatformError.accessDenied
        } catch {
            throw PlatformError.readFailed
        }
        guard values.isRegularFile == true, let size = values.fileSize else {
            throw PlatformError.readFailed
        }
        return FileIdentity(size: Int64(size), modificationDate: values.contentModificationDate)
    }

    /// Runs `body` inside a coordinated read on a background queue.
    private static func coordinated<T: Sendable>(
        _ url: URL, _ body: @escaping @Sendable (URL) throws -> T
    ) async throws -> T {
        try await withCheckedThrowingContinuation { continuation in
            DispatchQueue.global(qos: .userInitiated).async {
                var coordinationError: NSError?
                var result: Result<T, PlatformError> = .failure(.readFailed)
                NSFileCoordinator(filePresenter: nil).coordinate(
                    readingItemAt: url, options: [], error: &coordinationError
                ) { readURL in
                    result = Result { try body(readURL) }
                        .mapError { $0 as? PlatformError ?? .readFailed }
                }
                if coordinationError != nil { result = .failure(.readFailed) }
                continuation.resume(with: result)
            }
        }
    }
}
