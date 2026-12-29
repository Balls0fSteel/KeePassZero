// The app's state: open databases (one per tab, D8), the recent list, settings and the
// platform services the models use.

import CryptoKit
import Foundation
import KPZCore
import KPZPlatform
import Observation

/// What the app keeps to reopen a tab after a relaunch (locked, UX.md). No secrets.
public struct RestorableSession: Codable, Sendable, Equatable, Identifiable {
    public var id: UUID
    public var displayName: String
    /// Bookmark of the database file.
    public var bookmark: Data
    /// Bookmark of the remembered key file, if any.
    public var keyFileBookmark: Data?

    public init(id: UUID, displayName: String, bookmark: Data, keyFileBookmark: Data? = nil) {
        self.id = id
        self.displayName = displayName
        self.bookmark = bookmark
        self.keyFileBookmark = keyFileBookmark
    }
}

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

    #if os(macOS)
        /// Browser support (M8): the local socket, pairings, questions, manifest install.
        public let browser: BrowserBridge
    #endif

    /// The recent list lives in an app group the AutoFill extension reads: the app keeps
    /// bookmarks there that the extension can resolve (`RecentDatabase.shared`).
    @ObservationIgnored public internal(set) var sharesWithExtension = false

    /// A one-time-code setup link waiting for an entry, or why the last one was refused
    /// (CodeSetup.swift). In memory only.
    public internal(set) var codeSetup: CodeSetupRequest?
    public internal(set) var codeSetupProblem: CodeSetupProblem?
    @ObservationIgnored var codeSetupTimer: Task<Void, Never>?

    @ObservationIgnored let services: SessionServices
    @ObservationIgnored private var triggerTask: Task<Void, Never>?

    /// - Parameter defaults: kept for callers; per-database preferences (quick unlock on or
    ///   off) live in `settings`.
    public convenience init(
        settings: AppSettings, recents: RecentDatabases, clipboard: any ClipboardService,
        quickUnlock: any QuickUnlockStore, bookmarks: BookmarkStore = BookmarkStore(),
        fileReader: FileReader = FileReader(), defaults: UserDefaults = .standard,
        sharedContainer: SharedContainer? = nil, cloud: (any CloudFiles)? = nil
    ) {
        #if os(iOS)
        // The phone shares file references via the app's keychain access group.
        let shares = true
        #else
        let shares = sharedContainer?.isShared == true
        #endif
        let files = PlatformFileAccess(
            bookmarks: bookmarks, reader: fileReader,
            sharedOwner: sharedContainer?.bookmarkOwnerFile())
        self.init(
            settings: settings, recents: recents, clipboard: clipboard, quickUnlock: quickUnlock,
            bookmarks: bookmarks, fileReader: fileReader,
            quickUnlockClient: CoreQuickUnlockClient(),
            files: cloud.map { CloudFileAccess(base: files, cloud: $0) } ?? files,
            defaults: defaults, now: { .now }, sharedContainer: sharedContainer)
        sharesWithExtension = shares
    }

    /// The full initializer: tests pass fakes for files, quick unlock and the clock.
    init(
        settings: AppSettings, recents: RecentDatabases, clipboard: any ClipboardService,
        quickUnlock: any QuickUnlockStore, bookmarks: BookmarkStore, fileReader: FileReader,
        quickUnlockClient: any QuickUnlockClient, files: any DatabaseFileAccess,
        defaults: UserDefaults, now: @escaping @Sendable () -> Date,
        sharedContainer: SharedContainer? = nil
    ) {
        self.settings = settings
        #if os(macOS)
            self.browser = BrowserBridge(settings: settings, sharedContainer: sharedContainer)
        #endif
        self.recents = recents
        self.clipboard = clipboard
        self.quickUnlock = quickUnlock
        self.bookmarks = bookmarks
        self.fileReader = fileReader
        self.services = SessionServices(
            settings: settings, clipboard: clipboard, quickUnlockStore: quickUnlock,
            quickUnlockClient: quickUnlockClient,
            quickUnlockRegistry: QuickUnlockRegistry(settings: settings), files: files, now: now)
        settings.onChange = { [weak self] key in self?.settingChanged(key) }
        services.identitySync.isInRecentList = { [weak recents] id in
            recents?.contains(id: id) ?? false
        }
        #if os(macOS)
            browser.sessions = { [weak self] in self?.sessions ?? [] }
        #endif
    }

    /// The hardware keys attached to this Mac (M7). Starts only when a form turns the
    /// control on; shut down when none needs it.
    public var hardwareKeys: HardwareKeyService { services.hardwareKeys }

    /// The identity store follows the setting and the recent list (M6).
    var identitySync: IdentityStoreSync { services.identitySync }

    private func settingChanged(_ key: AppSettings.Key) {
        switch key {
        case .identityStoreEnabled:
            if settings.identityStoreEnabled {
                for session in sessions { Task { await session.refreshIdentities() } }
            } else {
                identitySync.removeAll()
            }
        case .browserSupportEnabled:
            #if os(macOS)
                browser.refresh()
            #endif
        case .recentListEnabled:
            // AutoFill reaches databases through the recent list: without it, no identities.
            if !settings.recentListEnabled {
                settings.storage.removeObject(forKey: Self.positionsKey)
                identitySync.removeAll()
            }
        default: break
        }
    }

    /// Removes a database from the recent list and drops its identities.
    public func removeRecent(id: UUID) {
        recents.remove(id: id)
        forgetPosition(id)
        identitySync.forget(database: id)
    }

    /// A model with in-memory services and its own defaults suite, for previews and tests.
    public static func preview() -> AppModel {
        let defaults = UserDefaults(suiteName: "KPZUI.preview") ?? .standard
        return AppModel(
            settings: AppSettings(defaults: defaults),
            recents: RecentDatabases(defaults: defaults),
            clipboard: InMemoryClipboard(),
            quickUnlock: InMemoryQuickUnlockStore(isAvailable: false),
            defaults: defaults)
    }

    // MARK: Opening

    /// Opens the database at `url` (picked by the user) in a new session, locked, or
    /// returns the session that already shows it (UX.md: opening it again selects its tab).
    /// Makes a bookmark and records the file in the recent list when that is on. `fileName`:
    /// for a cloud address, which does not hold it.
    @discardableResult
    public func open(url: URL, fileName: String? = nil) -> DatabaseSession {
        // Choosing an open database again renews its access: a bookmark from the read-only
        // M4 build becomes read-write (for the app and for AutoFill).
        if let open = sessions.first(where: { $0.refers(to: url) }) {
            open.grantWriteAccess(to: url)
            return open
        }
        // A read-only file gives no read-write bookmark. Without any, the next open would
        // take it for another database and not offer the changes kept for it.
        let bookmark = services.files.makeBookmark(for: url, readWrite: true)
            ?? services.files.makeBookmark(for: url, readWrite: false)
        let (known, isSameFile) = recent(for: url)
        if let known, let open = sessions.first(where: { $0.id == known.id }) {
            open.grantWriteAccess(to: url)
            return open
        }
        let name = fileName ?? (CloudAddress.isCloud(url) ? known?.displayName ?? "" : url.lastPathComponent)
        let session = DatabaseSession(
            id: known?.id ?? newID(for: url),
            displayName: fileName == nil && CloudAddress.isCloud(url)
                ? name : (name as NSString).deletingPathExtension,
            fileURL: url, bookmark: bookmark, keyFileBookmark: known?.keyFileBookmark,
            services: services)
        // Known by its place alone, it can be another database than the one Touch ID was
        // turned on for: that has to be asked for again (D20).
        if !isSameFile { session.setQuickUnlockEnabled(false) }
        add(session)
        record(session)
        return session
    }

    /// The recent database at `url`: the same file, or (`isSameFile` false) one that was
    /// deleted and made again at the same place, so its bookmark leads nowhere now.
    private func recent(for url: URL) -> (known: RecentDatabase?, isSameFile: Bool) {
        var gone: RecentDatabase?
        for recent in recents.items {
            if let resolved = try? services.files.resolve(recent.bookmark) {
                if sameFile(resolved.url, url) { return (recent, true) }
                guard resolved.url.pathComponents.contains(".Trash") else { continue }
            }
            if gone == nil, url.isFileURL, let path = services.files.storedPath(recent.bookmark),
                sameFile(URL(filePath: path), url)
            {
                gone = recent
            }
        }
        return (gone, false)
    }

    /// The id of a database the recent list does not know. While that list is off, or when
    /// changes wait under it, the id follows from the file's place: what a lock kept is
    /// filed under the id and has to be found again.
    private func newID(for url: URL) -> UUID {
        let place = url.isFileURL
            ? url.standardizedFileURL.resolvingSymlinksInPath().path : url.absoluteString
        var bytes = Array(SHA256.hash(data: Data(place.utf8)).prefix(16))
        bytes[6] = bytes[6] & 0x0F | 0x80  // version 8 (custom), RFC 9562
        bytes[8] = bytes[8] & 0x3F | 0x80
        let id = bytes.withUnsafeBytes { UUID(uuid: $0.loadUnaligned(as: uuid_t.self)) }
        // Taken by a database that was moved away from here.
        guard !recents.contains(id: id), !sessions.contains(where: { $0.id == id }) else { return UUID() }
        let kept = try? services.backupStore()?.list(key: DatabaseEditor.unsavedKey(id.uuidString))
        return !recents.isEnabled || kept?.isEmpty == false ? id : UUID()
    }

    /// Opens a recent database from its bookmark (or selects its tab).
    @discardableResult
    public func open(recent: RecentDatabase) -> DatabaseSession {
        if let open = sessions.first(where: { $0.id == recent.id }) { return open }
        let url = try? services.files.resolve(recent.bookmark).url
        if let url, let open = sessions.first(where: { $0.refers(to: url) }) { return open }
        let session = DatabaseSession(
            id: recent.id, displayName: recent.displayName, fileURL: url,
            bookmark: recent.bookmark, keyFileBookmark: recent.keyFileBookmark,
            services: services)
        add(session)
        record(session)
        return session
    }

    /// Why `createDatabase` failed. No paths or values (rule 4).
    public enum CreateError: Error, Sendable {
        /// Something is already at the chosen place; it is never replaced.
        case fileExists
        /// The key file could not be read.
        case keyFile
    }

    /// Creates a new database at `url` (from a save panel): KDBX 4.1 with the core's
    /// defaults (ChaCha20, Argon2id 64 MiB, 2 iterations, 2 lanes), written with the safe
    /// path and verified, then opened in a new tab and unlocked with the same credentials.
    /// An empty password with a key file means key file only.
    public func createDatabase(
        at url: URL, name: String, password: String, keyFile: URL?
    ) async throws -> DatabaseSession {
        try await createDatabase(
            at: url, name: name, password: password, keyFile: keyFile, kdf: nil)
    }

    /// `kdf` nil takes the core's default (tests pass a cheap one). With `hardwareKey` the
    /// database is made with that key (the first save asks it), and the new tab then
    /// unlocks with the same choice, asking the key again; `willUnlock` gets the session
    /// before that, so the sheet can show the touch prompt.
    func createDatabase(
        at url: URL, name: String, password: String, keyFile: URL?, kdf: KdfSettings?,
        hardwareKey: NewDatabaseKey? = nil,
        willUnlock: (@MainActor (DatabaseSession) -> Void)? = nil
    ) async throws -> DatabaseSession {
        try await writeDatabase(
            at: url, name: name, password: password, keyFile: keyFile, kdf: kdf,
            device: hardwareKey?.device)
        let session = open(url: url)
        session.unlockForm.rememberKeyFile = keyFile != nil
        if let hardwareKey {
            let choice = session.unlockForm.hardwareKey
            choice.slot = hardwareKey.slot
            choice.selectedKeyID = hardwareKey.keyID
            choice.isOn = true
        }
        willUnlock?(session)
        await session.unlock(password: password, keyFile: keyFile)
        return session
    }

    /// Writes a new database at `url` and verifies it, without opening it (the iPhone hands
    /// the finished file to the Files app first).
    func writeDatabase(
        at url: URL, name: String, password: String, keyFile: URL?, kdf: KdfSettings?,
        device: HardwareKeyDevice? = nil
    ) async throws {
        if FileManager.default.fileExists(atPath: url.path) { throw CreateError.fileExists }
        let keyData: Data?
        if let keyFile {
            do { keyData = try await readKeyFile(keyFile) } catch { throw CreateError.keyFile }
        } else {
            keyData = nil
        }
        let credentials = Credentials(
            password: password.isEmpty && (keyData != nil || device != nil)
                ? nil : Data(password.utf8),
            keyFile: keyData)
        let settings = NewVaultSettings(name: name, kdf: kdf)
        let now = services.now()
        let vault = try await offMain {
            if let device {
                try Vault.createWithHardwareKey(
                    settings: settings, credentials: credentials, device: device,
                    nowUnix: now.unixSeconds)
            } else {
                try Vault.create(settings: settings, credentials: credentials, now: now)
            }
        }
        defer { vault.lock() }
        // For a hardware-key database the save asks the key (a touch may be awaited).
        let bytes = try await offMain { try vault.save(options: SaveOptions(), cancel: nil) }
        device?.close()  // the new tab opens its own session on the key
        _ = try await services.files.create(
            bytes, at: url,
            verify: { read in try await offMain { try vault.verifySaved(bytes: read, cancel: nil) } })
    }

    /// Closes a tab: locks and forgets the session; it never unlocks again.
    public func close(_ session: DatabaseSession) {
        if !session.isClosed { session.close() }
        sessions.removeAll { $0 === session }
    }

    // MARK: Locking

    /// Locks every open database (Shift-Command-L, lock triggers). A database with unsaved
    /// changes saves first (or keeps them in the container) and locks right after.
    public func lockAll() {
        for session in sessions { session.lockSoon() }
    }

    /// Any open database has changes not yet in its file.
    public var hasUnsavedChanges: Bool {
        sessions.contains { $0.editor?.isDirty == true }
    }

    /// Writes every database's unsaved changes, or keeps them in the container (quit).
    /// Every editor stops taking edits before the first save starts. False when one could
    /// do neither: quitting must stop.
    public func saveAllBeforeLock() async -> Bool {
        let editors = sessions.compactMap(\.editor)
        for editor in editors { editor.beginClosing() }
        return await withTaskGroup(of: Bool.self) { group in
            for editor in editors {
                group.addTask { await editor.saveBeforeLockSettled() }
            }
            var all = true
            for await ok in group { all = all && ok }
            return all
        }
    }

    /// Locks everything when `reason` is a trigger the settings turn on.
    public func handle(_ reason: LockReason) {
        let lock: Bool =
            switch reason {
            case .sleep: settings.lockOnSleep
            case .screenLocked: settings.lockOnScreenLock
            case .sessionResigned: settings.lockOnUserSwitch
            case .idle: settings.idleLockMinutes > 0
            case .quit: true
            }
        if lock {
            endCodeSetup()  // a setup link holds a secret too
            lockAll()
        }
    }

    /// Listens to `triggers` until `stopObserving()` (one consumer of its stream).
    public func observe(_ triggers: LockTriggers) {
        triggerTask?.cancel()
        let reasons = triggers.reasons
        triggerTask = Task { [weak self] in
            for await reason in reasons {
                guard let self else { return }
                self.handle(reason)
            }
        }
    }

    public func stopObserving() {
        triggerTask?.cancel()
        triggerTask = nil
    }

    // MARK: Restoring tabs

    /// The open tabs as the app saves them at quit (only those with a bookmark).
    public var restorableSessions: [RestorableSession] {
        sessions.compactMap { session in
            guard let bookmark = session.bookmark else { return nil }
            return RestorableSession(
                id: session.id, displayName: session.displayName, bookmark: bookmark,
                keyFileBookmark: session.keyFileBookmark)
        }
    }

    /// Reopens saved tabs, locked. Tabs already open are skipped.
    public func restore(_ saved: [RestorableSession]) {
        for item in saved where !sessions.contains(where: { $0.id == item.id }) {
            let url = try? services.files.resolve(item.bookmark).url
            if let url, sessions.contains(where: { $0.refers(to: url) }) { continue }
            add(
                DatabaseSession(
                    id: item.id, displayName: item.displayName, fileURL: url,
                    bookmark: item.bookmark, keyFileBookmark: item.keyFileBookmark,
                    services: services))
        }
    }

    // MARK: Internals

    static let positionsKey = "databasePositions"

    private var positions: [String: Data] {
        get { settings.storage.dictionary(forKey: Self.positionsKey) as? [String: Data] ?? [:] }
        set { settings.storage.set(newValue, forKey: Self.positionsKey) }
    }

    private func forgetPosition(_ id: UUID) {
        positions.removeValue(forKey: id.uuidString)
    }

    private func add(_ session: DatabaseSession) {
        let id = session.id
        if settings.recentListEnabled, let data = positions[id.uuidString] {
            session.position = try? PropertyListDecoder().decode(LibraryModel.Position.self, from: data)
        }
        session.savePosition = { [weak self] value in
            guard let self, self.settings.recentListEnabled,
                self.recents.contains(id: id) else { return }
            self.positions[id.uuidString] = try? PropertyListEncoder().encode(value)
        }
        session.onKeyFileBookmarkChange = { [weak self] in self?.record($0) }
        sessions.append(session)
    }

    /// Records or refreshes the session in the recent list (when the list is on).
    private func record(_ session: DatabaseSession) {
        guard settings.recentListEnabled, recents.isEnabled, let bookmark = session.bookmark
        else { return }
        let shared = sharedReferences(database: bookmark, keyFile: session.keyFileBookmark)
        let trimmed = recents.record(
            RecentDatabase(
                id: session.id, displayName: session.displayName, bookmark: bookmark,
                keyFileBookmark: session.keyFileBookmark, lastOpened: services.now(),
                shared: shared.database, sharedKeyFile: shared.keyFile))
        // Trimmed off the end of the list: AutoFill can no longer reach them.
        for id in trimmed {
            forgetPosition(id)
            identitySync.forget(database: id)
        }
    }

    // MARK: Sharing with the AutoFill extension

    /// Makes fresh bookmarks the AutoFill extension can resolve for every recent database
    /// (the plain ones last until the Mac restarts). Call at launch; does nothing without
    /// an app group.
    public func refreshSharedBookmarks() {
        guard sharesWithExtension else { return }
        for item in recents.items {
            let shared = sharedReferences(database: item.bookmark, keyFile: item.keyFileBookmark)
            // A failure keeps what is stored: the document-scoped one may still resolve.
            recents.updateShared(
                id: item.id, database: shared.database ?? item.shared,
                keyFile: shared.keyFile ?? item.sharedKeyFile)
        }
    }

    private func sharedReferences(database: Data, keyFile: Data?) -> (
        database: SharedFileReference?, keyFile: SharedFileReference?
    ) {
        guard sharesWithExtension else { return (nil, nil) }
        return (
            services.files.makeSharedReference(fromBookmark: database, readWrite: true),
            keyFile.flatMap { services.files.makeSharedReference(fromBookmark: $0, readWrite: false) }
        )
    }
}
