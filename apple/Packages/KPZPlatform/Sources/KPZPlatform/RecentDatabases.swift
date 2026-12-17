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

    public init(
        id: UUID = UUID(), displayName: String, bookmark: Data, keyFileBookmark: Data? = nil,
        lastOpened: Date = .now
    ) {
        self.id = id
        self.displayName = displayName
        self.bookmark = bookmark
        self.keyFileBookmark = keyFileBookmark
        self.lastOpened = lastOpened
    }
}

/// The ordered recent list (newest first), persisted in UserDefaults.
@MainActor
@Observable
public final class RecentDatabases {
    /// The list, newest first. Empty while disabled.
    public private(set) var items: [RecentDatabase] = []

    /// When false nothing is stored and the stored list is cleared.
    public var isEnabled: Bool {
        didSet {
            // TODO(wave1): persist; clear items and the stored list when turned off.
        }
    }

    /// The most entries kept.
    public let limit: Int

    @ObservationIgnored private let defaults: UserDefaults
    @ObservationIgnored private let key: String

    /// - Parameters:
    ///   - defaults: where the list lives (tests pass their own suite).
    ///   - key: the UserDefaults key.
    ///   - limit: the most entries kept.
    public init(
        defaults: UserDefaults = .standard, key: String = "recentDatabases", limit: Int = 10,
        isEnabled: Bool = true
    ) {
        self.defaults = defaults
        self.key = key
        self.limit = limit
        self.isEnabled = isEnabled
        // TODO(wave1): load items from defaults (JSON), drop undecodable data quietly.
    }

    /// Adds or moves `database` to the top (matched by id), trims to `limit`, persists.
    public func record(_ database: RecentDatabase) {
        // TODO(wave1): implement and persist.
    }

    /// Removes one entry.
    public func remove(id: UUID) {
        // TODO(wave1): implement and persist.
    }

    /// Removes every entry.
    public func clear() {
        // TODO(wave1): implement and persist.
    }
}
