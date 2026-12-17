// Coordinated reads through NSFileCoordinator, so files in iCloud Drive and other file
// providers are downloaded and not read half-written (ARCHITECTURE.md, KPZPlatform).

import Foundation

/// What identifies one version of a file: if either part changes, the file changed (D11).
public struct FileIdentity: Sendable, Equatable, Hashable {
    /// Size in bytes.
    public var size: Int64
    /// Content modification date, when the file system gives one.
    public var modificationDate: Date?

    public init(size: Int64, modificationDate: Date?) {
        self.size = size
        self.modificationDate = modificationDate
    }
}

/// A file's bytes and the identity they were read at.
public struct FileSnapshot: Sendable {
    public var data: Data
    public var identity: FileIdentity

    public init(data: Data, identity: FileIdentity) {
        self.data = data
        self.identity = identity
    }
}

/// Reads whole files with file coordination. The caller opens security-scoped access first.
public struct FileReader: Sendable {
    /// Files larger than this are refused before reading (the core has its own limit too).
    public var maximumSize: Int64

    public init(maximumSize: Int64 = 512 * 1024 * 1024) {
        self.maximumSize = maximumSize
    }

    /// Reads the file at `url` under a coordinated read, off the main thread.
    public func read(_ url: URL) async throws -> FileSnapshot {
        // TODO(wave1): NSFileCoordinator.coordinate(readingItemAt:options: [] ...) on a
        // background queue; read size + contentModificationDate from resource values inside
        // the coordinated block; refuse > maximumSize; map errors to PlatformError.readFailed.
        throw PlatformError.notImplemented
    }

    /// The file's current identity without reading its contents (change detection).
    public func identity(of url: URL) throws -> FileIdentity {
        // TODO(wave1): coordinated resource-values read.
        throw PlatformError.notImplemented
    }
}
