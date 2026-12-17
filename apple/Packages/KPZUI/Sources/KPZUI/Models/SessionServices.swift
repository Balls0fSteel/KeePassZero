// What every session needs from the app: settings, clipboard, files, quick unlock, a clock.
// One instance per AppModel, shared by its sessions.

import Foundation
import KPZPlatform

/// The services a session and its library use.
@MainActor
final class SessionServices {
    let settings: AppSettings
    let clipboard: any ClipboardService
    let quickUnlockStore: any QuickUnlockStore
    let quickUnlockClient: any QuickUnlockClient
    let quickUnlockRegistry: QuickUnlockRegistry
    let files: any DatabaseFileAccess
    /// The current time (tests fix it).
    let now: @Sendable () -> Date

    init(
        settings: AppSettings, clipboard: any ClipboardService,
        quickUnlockStore: any QuickUnlockStore, quickUnlockClient: any QuickUnlockClient,
        quickUnlockRegistry: QuickUnlockRegistry, files: any DatabaseFileAccess,
        now: @escaping @Sendable () -> Date
    ) {
        self.settings = settings
        self.clipboard = clipboard
        self.quickUnlockStore = quickUnlockStore
        self.quickUnlockClient = quickUnlockClient
        self.quickUnlockRegistry = quickUnlockRegistry
        self.files = files
        self.now = now
    }

    /// In-memory services over a throwaway defaults suite (previews).
    static func preview() -> SessionServices {
        let defaults = UserDefaults(suiteName: "KPZUI.preview") ?? .standard
        return SessionServices(
            settings: AppSettings(defaults: defaults), clipboard: InMemoryClipboard(),
            quickUnlockStore: InMemoryQuickUnlockStore(isAvailable: false),
            quickUnlockClient: CoreQuickUnlockClient(),
            quickUnlockRegistry: QuickUnlockRegistry(defaults: defaults),
            files: PlatformFileAccess(bookmarks: BookmarkStore(), reader: FileReader()),
            now: { .now })
    }
}

// MARK: - Quick unlock bookkeeping

/// Which databases have quick unlock turned on, and when each was last unlocked in full.
/// Not secret (ids and dates only); the material itself is in the `QuickUnlockStore`.
@MainActor
final class QuickUnlockRegistry {
    private let defaults: UserDefaults
    private let key: String

    init(defaults: UserDefaults, key: String = "quickUnlockDatabases") {
        self.defaults = defaults
        self.key = key
    }

    /// id string -> Unix seconds of the last full unlock (0: on, not stored yet).
    private var table: [String: Double] {
        get { defaults.dictionary(forKey: key) as? [String: Double] ?? [:] }
        set { defaults.set(newValue, forKey: key) }
    }

    func isEnabled(_ id: UUID) -> Bool { table[id.uuidString] != nil }

    /// When the material for `id` was last stored; nil when off or not stored yet.
    func storedAt(_ id: UUID) -> Date? {
        guard let seconds = table[id.uuidString], seconds > 0 else { return nil }
        return Date(timeIntervalSince1970: seconds)
    }

    func enable(_ id: UUID) {
        if table[id.uuidString] == nil { table[id.uuidString] = 0 }
    }

    func markStored(_ id: UUID, at date: Date) {
        table[id.uuidString] = date.timeIntervalSince1970
    }

    /// The material is gone (expired, failed); quick unlock stays on and is stored again
    /// after the next full unlock.
    func markRemoved(_ id: UUID) {
        if table[id.uuidString] != nil { table[id.uuidString] = 0 }
    }

    func disable(_ id: UUID) {
        table[id.uuidString] = nil
    }
}

/// What goes into the `QuickUnlockStore`: a version byte, the time of the full unlock (so the
/// expiry is checked against a value only Touch ID can read) and the core's material.
struct QuickUnlockEnvelope: Equatable {
    static let version: UInt8 = 1

    var storedAt: Date
    var material: Data

    init(storedAt: Date, material: Data) {
        self.storedAt = storedAt
        self.material = material
    }

    init?(_ blob: Data) {
        guard blob.count > 9, blob.first == Self.version else { return nil }
        var seconds: Int64 = 0
        for byte in blob.dropFirst().prefix(8) { seconds = seconds << 8 | Int64(byte) }
        storedAt = Date(timeIntervalSince1970: TimeInterval(seconds))
        material = Data(blob.dropFirst(9))
    }

    var blob: Data {
        var out = Data([Self.version])
        let seconds = Int64(storedAt.timeIntervalSince1970.rounded(.down))
        for shift in stride(from: 56, through: 0, by: -8) {
            out.append(UInt8(truncatingIfNeeded: seconds >> Int64(shift)))
        }
        out.append(material)
        return out
    }

    /// True when `days` have passed since the full unlock (or the clock went backwards).
    func isExpired(at now: Date, days: Int) -> Bool {
        quickUnlockIsExpired(storedAt: storedAt, now: now, days: days)
    }
}

/// Quick unlock lasts `days` after the last full unlock; 0 or less means it never lasts.
func quickUnlockIsExpired(storedAt: Date, now: Date, days: Int) -> Bool {
    guard days > 0 else { return true }
    let age = now.timeIntervalSince(storedAt)
    return age < -300 || age >= TimeInterval(days) * 86_400
}
