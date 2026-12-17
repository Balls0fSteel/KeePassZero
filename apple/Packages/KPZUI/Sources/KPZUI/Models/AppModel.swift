// The app's state: open databases (one per tab, D8), the recent list, settings and the
// platform services the models use.

import Foundation
import KPZPlatform
import Observation

/// Everything the window and the menus need. One per app.
@MainActor
@Observable
public final class AppModel {
    /// Open databases, in tab order.
    public private(set) var sessions: [DatabaseSession] = []
    /// Recently opened databases (welcome view).
    public let recents: RecentDatabases
    /// The user's settings.
    public let settings: AppSettings

    @ObservationIgnored public let clipboard: any ClipboardService
    @ObservationIgnored public let quickUnlock: any QuickUnlockStore
    @ObservationIgnored public let bookmarks: BookmarkStore
    @ObservationIgnored public let fileReader: FileReader

    public init(
        settings: AppSettings, recents: RecentDatabases, clipboard: any ClipboardService,
        quickUnlock: any QuickUnlockStore, bookmarks: BookmarkStore = BookmarkStore(),
        fileReader: FileReader = FileReader()
    ) {
        self.settings = settings
        self.recents = recents
        self.clipboard = clipboard
        self.quickUnlock = quickUnlock
        self.bookmarks = bookmarks
        self.fileReader = fileReader
    }

    /// A model with in-memory services and its own defaults suite, for previews and tests.
    public static func preview() -> AppModel {
        let defaults = UserDefaults(suiteName: "KPZUI.preview") ?? .standard
        return AppModel(
            settings: AppSettings(defaults: defaults),
            recents: RecentDatabases(defaults: defaults),
            clipboard: InMemoryClipboard(),
            quickUnlock: InMemoryQuickUnlockStore(isAvailable: false))
    }

    /// Opens the database at `url` (picked by the user) in a new session, locked, or
    /// returns the session that already shows it (UX.md: opening it again selects its tab).
    @discardableResult
    public func open(url: URL) -> DatabaseSession {
        // TODO(wave1): bookmark, record in recents, match an open session by file identity.
        let session = DatabaseSession(displayName: url.deletingPathExtension().lastPathComponent)
        sessions.append(session)
        return session
    }

    /// Opens a recent database from its bookmark.
    @discardableResult
    public func open(recent: RecentDatabase) -> DatabaseSession {
        // TODO(wave1): resolve the bookmark, refresh it if stale.
        let session = DatabaseSession(id: recent.id, displayName: recent.displayName)
        sessions.append(session)
        return session
    }

    /// Closes a tab: locks and forgets the session.
    public func close(_ session: DatabaseSession) {
        session.lock()
        sessions.removeAll { $0 === session }
    }

    /// Locks every open database (Shift-Command-L, lock triggers).
    public func lockAll() {
        for session in sessions { session.lock() }
    }
}
