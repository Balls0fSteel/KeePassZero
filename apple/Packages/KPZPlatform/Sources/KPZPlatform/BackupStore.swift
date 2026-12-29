// Rolling backups of saved databases (D11, SECURITY_DESIGN.md "Saving" step 5): before a
// save replaces a file, its current bytes (already encrypted) are copied into the app's own
// container, newest N kept. Folders are named by a key the caller passes, never by the
// database's file name or path.

import Foundation

/// One stored backup.
public struct BackupItem: Sendable, Hashable, Identifiable {
    /// The backup's file name (a UTC timestamp); unique within its key.
    public var id: String
    /// When the backup was taken.
    public var date: Date
    /// Size in bytes.
    public var size: Int64

    public init(id: String, date: Date, size: Int64) {
        self.id = id
        self.date = date
        self.size = size
    }
}

/// What a save does with backups: copy the current file into `store` under `key`, keeping
/// the newest `keep` (0 turns backups off for this save).
public struct BackupPolicy: Sendable {
    public var store: BackupStore
    public var key: String
    public var keep: Int

    public init(store: BackupStore, key: String, keep: Int) {
        self.store = store
        self.key = key
        self.keep = keep
    }
}

/// Backups in `<root>/<key>/<UTC timestamp>.kdbx`. Errors carry no paths.
public struct BackupStore: Sendable {
    /// The `Backups` folder.
    public let root: URL

    /// A store in `root` (tests pass a temporary directory).
    public init(root: URL) {
        self.root = root
    }

    /// The app's store: `Application Support/<bundle id>/Backups` (inside the sandbox
    /// container for the sandboxed app).
    public static func standard() throws -> BackupStore {
        let support: URL
        do {
            support = try FileManager.default.url(
                for: .applicationSupportDirectory, in: .userDomainMask,
                appropriateFor: nil, create: true)
        } catch {
            throw PlatformError.writeFailed(.backup)
        }
        let folder = Bundle.main.bundleIdentifier ?? "KeePassZero"
        return BackupStore(
            root: support.appendingPathComponent(folder, isDirectory: true)
                .appendingPathComponent("Backups", isDirectory: true))
    }

    /// True for keys this store accepts: 1 to 128 ASCII letters, digits, `-` and `_`
    /// (for example a recent-list UUID string or a hex digest).
    public static func isValidKey(_ key: String) -> Bool {
        guard (1...128).contains(key.utf8.count) else { return false }
        return key.utf8.allSatisfy { byte in
            (byte >= 0x30 && byte <= 0x39) || (byte >= 0x41 && byte <= 0x5A)
                || (byte >= 0x61 && byte <= 0x7A) || byte == 0x2D || byte == 0x5F
        }
    }

    /// Stores `data` as a new backup under `key` and then deletes all but the newest
    /// `keep`. Does nothing when `keep` is 0 or less. Throws `.writeFailed(.backup)` when
    /// the backup could not be written; a failed clean-up of old backups is ignored.
    public func add(_ data: Data, key: String, keep: Int, now: Date = Date()) throws {
        guard keep > 0 else { return }
        guard data.count <= FileReader().maximumSize else { throw PlatformError.writeFailed(.backup) }
        let folder = try folder(for: key, create: true)
        let stamp = Self.formatter.string(from: now)
        var written: String?
        for attempt in 0..<100 where written == nil {
            let name = attempt == 0 ? "\(stamp).kdbx" : "\(stamp)-\(attempt).kdbx"
            let url = folder.appendingPathComponent(name, isDirectory: false)
            do {
                try data.write(to: url, options: [.withoutOverwriting])
                written = name
            } catch let error as CocoaError where error.code == .fileWriteFileExists {
                continue
            } catch {
                guard DatabaseFileWriter.isDiskFull(error) else { throw PlatformError.writeFailed(.backup) }
                // The part that found room is no backup.
                try? FileManager.default.removeItem(at: url)
                throw PlatformError.diskFull
            }
        }
        guard let written else { throw PlatformError.writeFailed(.backup) }
        // Verify this exact copy before retiring any older one.
        let url = folder.appendingPathComponent(written)
        guard (try? FileReader.readExactly(url, size: Int64(data.count))) == data else {
            throw PlatformError.writeFailed(.backup)
        }
        if keep != Int.max { try? prune(key: key, keep: keep, sparing: written) }
    }

    /// The backups under `key`, newest first. Empty when there are none.
    public func list(key: String) throws -> [BackupItem] {
        let folder = try folder(for: key, create: false)
        let names = try contents(of: folder)
        var items: [(item: BackupItem, sequence: Int)] = []
        for name in names {
            guard let (date, sequence) = Self.parse(name) else { continue }
            let url = folder.appendingPathComponent(name, isDirectory: false)
            let size = (try? url.resourceValues(forKeys: [.fileSizeKey]))?.fileSize ?? 0
            items.append((BackupItem(id: name, date: date, size: Int64(size)), sequence))
        }
        return items.sorted {
            ($0.item.date, $0.sequence) > ($1.item.date, $1.sequence)
        }.map(\.item)
    }

    /// The keys that have backups (for a settings view).
    public func keys() -> [String] {
        (try? availableKeys()) ?? []
    }

    /// The recovery browser must distinguish an empty store from a read failure.
    public func availableKeys() throws -> [String] {
        try contents(of: root).filter(Self.isValidKey).sorted()
    }

    private func contents(of folder: URL) throws -> [String] {
        do {
            return try FileManager.default.contentsOfDirectory(atPath: folder.path)
        } catch let error as CocoaError where error.code == .fileReadNoSuchFile || error.code == .fileNoSuchFile {
            return []
        } catch {
            throw PlatformError.readFailed
        }
    }

    /// The bytes of one backup, to restore it (the caller opens or saves them as a
    /// database). Throws `.notFound` when it is gone and `.readFailed` when unreadable.
    public func restore(_ item: BackupItem, key: String) throws -> Data {
        let folder = try folder(for: key, create: false)
        guard Self.parse(item.id) != nil, !item.id.contains("/") else {
            throw PlatformError.notFound
        }
        let url = folder.appendingPathComponent(item.id, isDirectory: false)
        guard FileManager.default.fileExists(atPath: url.path) else {
            throw PlatformError.notFound
        }
        do {
            let size = try FileReader.identity(at: url).size
            guard size <= FileReader().maximumSize else { throw PlatformError.readFailed }
            return try FileReader.readExactly(url, size: size)
        } catch {
            throw PlatformError.readFailed
        }
    }

    /// Export the encrypted bytes to a new file, even if the original database
    /// is gone. Never replace a file or consume the recovery copy.
    public func exportCopy(_ item: BackupItem, key: String, to destination: URL) async throws {
        let data = try await Task.detached { try restore(item, key: key) }.value
        _ = try await DatabaseFileWriter().create(data: data, at: destination) { copy in
            guard copy == data else { throw PlatformError.readFailed }
        }
    }

    /// Remove only a successfully recovered item, leaving later copies alone.
    public func remove(_ item: BackupItem, key: String) throws {
        let folder = try folder(for: key, create: false)
        guard Self.parse(item.id) != nil, !item.id.contains("/") else {
            throw PlatformError.notFound
        }
        do {
            try FileManager.default.removeItem(at: folder.appendingPathComponent(item.id))
        } catch {
            throw PlatformError.writeFailed(.backup)
        }
    }

    /// Deletes all but the newest `keep` backups under `key`.
    public func prune(key: String, keep: Int) throws {
        try prune(key: key, keep: keep, sparing: nil)
    }

    /// As `prune`, never deleting `sparing` (the copy just written, even when the clock
    /// went back and it sorts as the oldest).
    func prune(key: String, keep: Int, sparing: String?) throws {
        let folder = try folder(for: key, create: false)
        var items = try list(key: key)
        if let sparing, let index = items.firstIndex(where: { $0.id == sparing }) {
            items.insert(items.remove(at: index), at: 0)
        }
        for item in items.dropFirst(max(0, keep)) {
            try? FileManager.default.removeItem(
                at: folder.appendingPathComponent(item.id, isDirectory: false))
        }
    }

    /// Deletes every backup under `key`, or every backup of every database when `key` is
    /// nil.
    public func deleteAll(key: String? = nil) throws {
        let target = try key.map { try folder(for: $0, create: false) } ?? root
        guard FileManager.default.fileExists(atPath: target.path) else { return }
        do {
            try FileManager.default.removeItem(at: target)
        } catch {
            throw PlatformError.writeFailed(.backup)
        }
    }

    // MARK: - Private

    private func folder(for key: String, create: Bool) throws -> URL {
        guard Self.isValidKey(key) else { throw PlatformError.writeFailed(.backup) }
        let url = root.appendingPathComponent(key, isDirectory: true)
        if create {
            do {
                try FileManager.default.createDirectory(
                    at: url, withIntermediateDirectories: true,
                    attributes: [.posixPermissions: 0o700])
            } catch {
                throw PlatformError.writeFailed(.backup)
            }
        }
        return url
    }

    /// `yyyyMMdd'T'HHmmss.SSS'Z'` in UTC: sorts by name in time order.
    private static let formatter: DateFormatter = {
        let formatter = DateFormatter()
        formatter.locale = Locale(identifier: "en_US_POSIX")
        formatter.timeZone = TimeZone(identifier: "UTC")
        formatter.dateFormat = "yyyyMMdd'T'HHmmss.SSS'Z'"
        return formatter
    }()

    /// The date and same-millisecond sequence number in a backup's name, or nil for a
    /// name this store did not write.
    private static func parse(_ name: String) -> (Date, Int)? {
        guard name.hasSuffix(".kdbx") else { return nil }
        let parts = name.dropLast(5).split(
            separator: "-", maxSplits: 1, omittingEmptySubsequences: false)
        guard let date = formatter.date(from: String(parts[0])) else { return nil }
        if parts.count == 1 { return (date, 0) }
        guard let sequence = Int(parts[1]), sequence > 0 else { return nil }
        return (date, sequence)
    }
}
