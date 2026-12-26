// App-wide settings over UserDefaults (UX.md, Settings; defaults from docs/work/m4-mac-read.md).

import Foundation
import Observation

/// Where a database window shows the selected entry (UX.md, Main layout).
public enum DetailPosition: String, CaseIterable, Sendable {
    /// A third column beside a list of two-line rows.
    case right
    /// A third column beside the table with its sortable columns.
    case table
    /// Below the table, which then gets the full width.
    case below
}

/// The user's settings. Each property is stored in UserDefaults when it changes.
@MainActor
@Observable
public final class AppSettings {
    /// UserDefaults keys.
    public enum Key: String, CaseIterable, Sendable {
        case idleLockMinutes, lockOnSleep, lockOnScreenLock, lockOnUserSwitch
        case clipboardSeconds, recentListEnabled, quickUnlockDays, searchProtected
        case blockScreenCapture, quickUnlockDatabases, approvedKdfCosts
        case autoSave, backupCount, detailPosition
        /// M6: hand site names and user names to the system's AutoFill identity store.
        /// The AutoFill extension reads this key.
        case identityStoreEnabled
        /// M6: the identity records remembered per database (`IdentityStoreSync`).
        case identityStoreRecords
        /// M8: let browser extensions (KeePassXC-Browser) use the open database through
        /// the local socket. Off by default (D1, D16).
        case browserSupportEnabled
        /// M7: which databases are opened with a hardware key, and in which slot (1 or 2).
        case hardwareKeyDatabases
    }

    /// The range `backupCount` is clamped to.
    public static let backupCountRange = 0...100

    /// Lock after this many minutes without input; 0 turns the idle lock off.
    public var idleLockMinutes: Int { didSet { save(.idleLockMinutes, idleLockMinutes) } }
    /// Lock when the Mac sleeps.
    public var lockOnSleep: Bool { didSet { save(.lockOnSleep, lockOnSleep) } }
    /// Lock when the screen locks or the screen saver starts.
    public var lockOnScreenLock: Bool { didSet { save(.lockOnScreenLock, lockOnScreenLock) } }
    /// Lock when another user takes over the session.
    public var lockOnUserSwitch: Bool { didSet { save(.lockOnUserSwitch, lockOnUserSwitch) } }
    /// Clear copied secrets after this many seconds; 0 never clears.
    public var clipboardSeconds: Int { didSet { save(.clipboardSeconds, clipboardSeconds) } }
    /// Keep the recent-databases list.
    public var recentListEnabled: Bool { didSet { save(.recentListEnabled, recentListEnabled) } }
    /// Quick unlock expires this many days after the last full unlock.
    public var quickUnlockDays: Int { didSet { save(.quickUnlockDays, quickUnlockDays) } }
    /// Search protected field values too.
    public var searchProtected: Bool { didSet { save(.searchProtected, searchProtected) } }
    /// Keep windows out of screenshots and screen sharing.
    public var blockScreenCapture: Bool {
        didSet { save(.blockScreenCapture, blockScreenCapture) }
    }
    /// Save shortly after each edit and before lock, tab close and quit.
    public var autoSave: Bool { didSet { save(.autoSave, autoSave) } }
    /// Entry details beside the list or below it, for every database window.
    public var detailPosition: DetailPosition {
        didSet { save(.detailPosition, detailPosition.rawValue) }
    }
    /// Offer logins in AutoFill suggestions before a database is unlocked: site names, user
    /// names and passkey ids go to the system's identity store, never passwords or codes.
    /// Off by default.
    public var identityStoreEnabled: Bool {
        didSet { save(.identityStoreEnabled, identityStoreEnabled) }
    }
    /// Allow browser extensions (KeePassXC-Browser) to ask the open database for logins,
    /// through a local socket and the app's own proxy; nothing leaves the Mac. Off by default.
    public var browserSupportEnabled: Bool {
        didSet { save(.browserSupportEnabled, browserSupportEnabled) }
    }
    /// Backups kept per database (0 turns backups off); clamped to `backupCountRange`.
    public var backupCount: Int {
        didSet {
            let clamped = Self.clampBackupCount(backupCount)
            if clamped != backupCount { backupCount = clamped }
            save(.backupCount, backupCount)
        }
    }

    /// The one per-database quick-unlock registry (D13, D20): which databases (recent-list
    /// ids) have quick unlock turned on and, for each, the time of the last full unlock
    /// (password or key file) whose material is stored; 0 means on, nothing stored yet.
    /// Not secret (ids and dates only); the material is in the `QuickUnlockStore`. Stored
    /// under `Key.quickUnlockDatabases` as a dictionary of id string to Unix seconds.
    public private(set) var quickUnlockRecords: [UUID: TimeInterval] {
        didSet {
            var table: [String: Double] = [:]
            for (id, seconds) in quickUnlockRecords { table[id.uuidString] = seconds }
            save(.quickUnlockDatabases, table)
        }
    }

    /// The databases with quick unlock turned on. Off by default for every database (D13).
    public var quickUnlockDatabases: Set<UUID> { Set(quickUnlockRecords.keys) }

    @ObservationIgnored private let defaults: UserDefaults

    /// Called after a setting is stored (not while loading), with its key.
    @ObservationIgnored public var onChange: ((Key) -> Void)?

    /// The defaults the settings live in (the shared container's when there is one), for
    /// records kept beside them (`IdentityStoreSync`).
    public var storage: UserDefaults { defaults }

    /// Reads the settings from `defaults`; missing keys take the defaults.
    public init(defaults: UserDefaults = .standard, recentEnabled: Bool? = nil,
                unlockDays: Int? = nil, unlockRecords: [String: Double]? = nil) {
        self.defaults = defaults
        func int(_ key: Key, _ fallback: Int) -> Int {
            defaults.object(forKey: key.rawValue) as? Int ?? fallback
        }
        func bool(_ key: Key, _ fallback: Bool) -> Bool {
            defaults.object(forKey: key.rawValue) as? Bool ?? fallback
        }
        #if os(iOS)
            idleLockMinutes = int(.idleLockMinutes, 5)
        #else
            idleLockMinutes = int(.idleLockMinutes, 10)
        #endif
        lockOnSleep = bool(.lockOnSleep, true)
        lockOnScreenLock = bool(.lockOnScreenLock, true)
        lockOnUserSwitch = bool(.lockOnUserSwitch, true)
        clipboardSeconds = int(.clipboardSeconds, 30)
        recentListEnabled = recentEnabled ?? bool(.recentListEnabled, true)
        quickUnlockDays = unlockDays ?? int(.quickUnlockDays, 7)
        searchProtected = bool(.searchProtected, false)
        blockScreenCapture = bool(.blockScreenCapture, false)
        autoSave = bool(.autoSave, true)
        backupCount = Self.clampBackupCount(int(.backupCount, 10))
        detailPosition =
            defaults.string(forKey: Key.detailPosition.rawValue)
            .flatMap(DetailPosition.init(rawValue:)) ?? .right
        identityStoreEnabled = bool(.identityStoreEnabled, false)
        browserSupportEnabled = bool(.browserSupportEnabled, false)
        let table: [String: Any] = unlockRecords ?? defaults.dictionary(forKey: Key.quickUnlockDatabases.rawValue) ?? [:]
        var records: [UUID: TimeInterval] = [:]
        for (key, value) in table {
            guard let id = UUID(uuidString: key), let seconds = value as? Double else { continue }
            records[id] = seconds
        }
        quickUnlockRecords = records
    }

    /// Whether quick unlock is turned on for the database `id`.
    public func quickUnlockEnabled(for id: UUID) -> Bool {
        quickUnlockRecords[id] != nil
    }

    /// Turns quick unlock on or off for the database `id`. Turning it on keeps the date of
    /// material already stored; turning it off forgets it. Turning it off does not remove
    /// the stored blob; the caller also calls `QuickUnlockStore.remove(for:)` (D20).
    public func setQuickUnlockEnabled(_ enabled: Bool, for id: UUID) {
        if enabled {
            if quickUnlockRecords[id] == nil { quickUnlockRecords[id] = 0 }
        } else {
            quickUnlockRecords[id] = nil
        }
    }

    /// When the full unlock whose material is stored for `id` happened; nil when quick
    /// unlock is off or nothing is stored.
    public func quickUnlockFullUnlockDate(for id: UUID) -> Date? {
        guard let seconds = quickUnlockRecords[id], seconds > 0 else { return nil }
        return Date(timeIntervalSince1970: seconds)
    }

    /// Material from the full unlock at `fullUnlock` is stored for `id` (quick unlock on).
    public func markQuickUnlockStored(for id: UUID, fullUnlock: Date) {
        quickUnlockRecords[id] = max(1, fullUnlock.timeIntervalSince1970.rounded(.down))
    }

    /// The material for `id` is gone (expired, refused); quick unlock stays on and is stored
    /// again after the next full unlock.
    public func markQuickUnlockRemoved(for id: UUID) {
        if quickUnlockRecords[id] != nil { quickUnlockRecords[id] = 0 }
    }

    /// True when the user allowed this unusual KDF cost (`cost`, an opaque description of
    /// the header's KDF parameters) for database `id`. Not secret.
    public func isKdfCostApproved(_ cost: String, for id: UUID) -> Bool {
        (defaults.dictionary(forKey: Key.approvedKdfCosts.rawValue)?[id.uuidString] as? String)
            == cost
    }

    /// Remembers that the user allowed `cost` for database `id` (one cost per database: a
    /// different one asks again).
    public func approveKdfCost(_ cost: String, for id: UUID) {
        var approved = defaults.dictionary(forKey: Key.approvedKdfCosts.rawValue) ?? [:]
        approved[id.uuidString] = cost
        defaults.set(approved, forKey: Key.approvedKdfCosts.rawValue)
    }

    /// The YubiKey slot (1 or 2) database `id` was last opened with, or nil when it does not
    /// use a hardware key. Not secret: an id and a slot number, never a response (M7).
    public func hardwareKeySlot(for id: UUID) -> Int? {
        let slot = (defaults.dictionary(forKey: Key.hardwareKeyDatabases.rawValue)?[id.uuidString]
            as? Int)
        return slot.flatMap { (1...2).contains($0) ? $0 : nil }
    }

    /// Remembers that database `id` uses a hardware key in `slot`, or forgets it (nil).
    public func setHardwareKeySlot(_ slot: Int?, for id: UUID) {
        var table = defaults.dictionary(forKey: Key.hardwareKeyDatabases.rawValue) ?? [:]
        if let slot, (1...2).contains(slot) { table[id.uuidString] = slot } else { table[id.uuidString] = nil }
        defaults.set(table, forKey: Key.hardwareKeyDatabases.rawValue)
    }

    /// The quick-unlock lifetime as a time interval (`quickUnlockDays` days).
    public var quickUnlockMaxAge: TimeInterval {
        TimeInterval(max(0, quickUnlockDays)) * 24 * 60 * 60
    }

    /// The idle time before a lock as a Duration, or nil when that lock is off.
    public var idleLockAfter: Duration? {
        idleLockMinutes > 0 ? .seconds(idleLockMinutes * 60) : nil
    }

    /// The clipboard delay as a Duration, or nil when clearing is off.
    public var clipboardClearAfter: Duration? {
        clipboardSeconds > 0 ? .seconds(clipboardSeconds) : nil
    }

    private static func clampBackupCount(_ count: Int) -> Int {
        min(max(count, backupCountRange.lowerBound), backupCountRange.upperBound)
    }

    private func save(_ key: Key, _ value: some Any) {
        defaults.set(value, forKey: key.rawValue)
        onChange?(key)
    }
}
