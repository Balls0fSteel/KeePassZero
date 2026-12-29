// The recent-databases list on the welcome view (UX.md, Windows and tabs). It stores
// security-scoped bookmarks, never file contents, and can be turned off (AppSettings).

import Foundation
import Observation

/// One database the user opened before.
public struct RecentDatabase: Codable, Sendable, Identifiable, Equatable {
    /// Stable id for this database on this device: keys quick unlock and remembered state.
    public var id: UUID
    /// The name shown in the list (the file name without extension, or the database name).
    public var displayName: String
    /// Security-scoped bookmark of the database file.
    public var bookmark: Data
    /// Bookmark of the key file, when the user chose to remember it (UX.md, Unlock form).
    public var keyFileBookmark: Data?
    /// When it was last opened.
    public var lastOpened: Date
    /// Bookmarks of the database file the AutoFill extension can resolve (the app's own
    /// `bookmark` resolves only in the app); nil without an app group.
    public var shared: SharedFileReference?
    /// The same for the remembered key file.
    public var sharedKeyFile: SharedFileReference?

    public init(
        id: UUID = UUID(), displayName: String, bookmark: Data, keyFileBookmark: Data? = nil,
        lastOpened: Date = .now, shared: SharedFileReference? = nil,
        sharedKeyFile: SharedFileReference? = nil
    ) {
        self.id = id
        self.displayName = displayName
        self.bookmark = bookmark
        self.keyFileBookmark = keyFileBookmark
        self.lastOpened = lastOpened
        self.shared = shared
        self.sharedKeyFile = sharedKeyFile
    }
}

extension Collection<RecentDatabase> {
    /// The folder of each database that shares its name with another one of the list, to tell
    /// them apart. Nothing where the folder is unknown or has no name a user would know.
    public var foldersOfRepeatedNames: [UUID: String] {
        let sameName = Dictionary(grouping: self, by: \.displayName).values.filter { $0.count > 1 }
        var folders: [UUID: String] = [:]
        for item in sameName.joined() {
            guard let path = BookmarkStore.storedPath(item.bookmark) else { continue }
            let folder = URL(filePath: path).deletingLastPathComponent().lastPathComponent
            switch folder {
            case "", "/", "File Provider Storage": continue
            case "com~apple~CloudDocs": folders[item.id] = "iCloud Drive"
            default: folders[item.id] = folder
            }
        }
        return folders
    }
}

/// The ordered recent list (newest first), persisted in UserDefaults as JSON.
@MainActor
@Observable
public final class RecentDatabases {
    /// The list, newest first. Empty while disabled.
    public private(set) var items: [RecentDatabase] = []

    /// When false nothing is stored and the stored list is cleared. Turning it on again
    /// starts with an empty list.
    public var isEnabled: Bool {
        didSet {
            guard isEnabled != oldValue else { return }
            defaults.set(isEnabled, forKey: enabledKey)
            if !isEnabled { clear() }
        }
    }

    /// The most entries kept.
    public let limit: Int

    @ObservationIgnored private let defaults: UserDefaults
    @ObservationIgnored private let key: String
    @ObservationIgnored private var enabledKey: String { key + ".enabled" }

    /// - Parameters:
    ///   - defaults: where the list lives (tests pass their own suite).
    ///   - key: the UserDefaults key.
    ///   - limit: the most entries kept.
    ///   - isEnabled: used when nothing is stored yet; a stored choice wins (the app keeps
    ///     it in step with `AppSettings.recentListEnabled`).
    /// The UserDefaults key the app uses.
    public nonisolated static let defaultKey = "recentDatabases"

    public init(
        defaults: UserDefaults = .standard, key: String = RecentDatabases.defaultKey,
        limit: Int = 10,
        isEnabled: Bool = true
    ) {
        self.defaults = defaults
        self.key = key
        self.limit = max(0, limit)
        let enabled = defaults.object(forKey: key + ".enabled") as? Bool ?? isEnabled
        self.isEnabled = enabled
        guard enabled else {
            defaults.removeObject(forKey: key)
            return
        }
        // Undecodable data (an older format, damage) is dropped quietly: the list is a
        // convenience, and the bookmarks in it can be made again by opening the file.
        if let data = defaults.data(forKey: key),
            let decoded = try? JSONDecoder().decode([RecentDatabase].self, from: data)
        {
            items = Array(decoded.prefix(self.limit))
        }
    }

    /// The entry with `id`, if any.
    public func item(id: UUID) -> RecentDatabase? {
        items.first { $0.id == id }
    }

    /// Adds or moves `database` to the top (matched by id), trims to `limit`, persists.
    /// Does nothing while disabled. Returns the ids trimmed off the end, so the caller can
    /// forget what it keeps per database (the AutoFill identity store).
    @discardableResult
    public func record(_ database: RecentDatabase) -> [UUID] {
        guard isEnabled else { return [] }
        var list = items.filter { $0.id != database.id }
        list.insert(database, at: 0)
        items = Array(list.prefix(limit))
        save()
        return list.dropFirst(limit).map(\.id)
    }

    /// True when `id` is in the list.
    public func contains(id: UUID) -> Bool {
        items.contains { $0.id == id }
    }

    /// Replaces the stored bookmark of an entry (after `BookmarkStore.refreshIfStale`),
    /// keeping its place in the list.
    public func updateBookmark(id: UUID, bookmark: Data) {
        guard let index = items.firstIndex(where: { $0.id == id }) else { return }
        items[index].bookmark = bookmark
        save()
    }

    /// Replaces the bookmarks the AutoFill extension uses for an entry, keeping its place.
    public func updateShared(
        id: UUID, database: SharedFileReference?, keyFile: SharedFileReference?
    ) {
        guard let index = items.firstIndex(where: { $0.id == id }) else { return }
        guard items[index].shared != database || items[index].sharedKeyFile != keyFile else {
            return
        }
        items[index].shared = database
        items[index].sharedKeyFile = keyFile
        save()
    }

    /// Removes one entry.
    public func remove(id: UUID) {
        let before = items.count
        items.removeAll { $0.id == id }
        if items.count != before { save() }
    }

    /// Removes every entry.
    public func clear() {
        items = []
        defaults.removeObject(forKey: key)
        onChange?()
    }

    @ObservationIgnored public var onChange: (() -> Void)?

    private func save() {
        guard isEnabled, let data = try? JSONEncoder().encode(items) else { return }
        defaults.set(data, forKey: key)
        onChange?()
    }
}
