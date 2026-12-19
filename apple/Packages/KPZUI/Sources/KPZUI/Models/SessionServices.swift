// What every session needs from the app: settings, clipboard, files, quick unlock, a clock.
// One instance per AppModel, shared by its sessions.

import Foundation
import KPZCore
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
    /// Hands identities to the system's AutoFill store while the setting is on (M6).
    let identitySync: IdentityStoreSync
    /// The attached hardware keys and their transport (M7); nothing is created until a form
    /// asks for a key.
    var hardwareKeys = HardwareKeyService()
    /// The current time (tests fix it).
    let now: @Sendable () -> Date
    /// Reads the library of a freshly opened vault off the main actor (tests slow it down
    /// to catch a lock or a cancel while it runs).
    /// Where backups and changes kept at a lock go (tests use a temporary folder).
    var backupStore: @Sendable () -> BackupStore? = { try? BackupStore.standard() }
    var loadSnapshot: @Sendable (Vault, CancelToken?) throws -> LibrarySnapshot = {
        try LibrarySnapshot.load(from: $0, cancel: $1)
    }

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
        self.identitySync = IdentityStoreSync(settings: settings)
        self.now = now
    }

    /// In-memory services over a throwaway defaults suite (previews).
    static func preview() -> SessionServices {
        let defaults = UserDefaults(suiteName: "KPZUI.preview") ?? .standard
        let settings = AppSettings(defaults: defaults)
        return SessionServices(
            settings: settings, clipboard: InMemoryClipboard(),
            quickUnlockStore: InMemoryQuickUnlockStore(isAvailable: false),
            quickUnlockClient: CoreQuickUnlockClient(),
            quickUnlockRegistry: QuickUnlockRegistry(settings: settings),
            files: PlatformFileAccess(bookmarks: BookmarkStore(), reader: FileReader()),
            now: { .now })
    }
}

// MARK: - Quick unlock bookkeeping

/// Which databases have quick unlock turned on, and when the full unlock behind each one's
/// stored material happened. A view over `AppSettings`, which holds the one registry
/// (`quickUnlockRecords`), so the settings API and the sessions always agree. Not secret
/// (ids and dates only); the material itself is in the `QuickUnlockStore`.
@MainActor
final class QuickUnlockRegistry {
    private let settings: AppSettings

    init(settings: AppSettings) {
        self.settings = settings
    }

    func isEnabled(_ id: UUID) -> Bool { settings.quickUnlockEnabled(for: id) }

    /// When the full unlock behind the material for `id` happened; nil when off or not
    /// stored yet.
    func storedAt(_ id: UUID) -> Date? { settings.quickUnlockFullUnlockDate(for: id) }

    func enable(_ id: UUID) { settings.setQuickUnlockEnabled(true, for: id) }

    /// Material from the full unlock at `date` is stored.
    func markStored(_ id: UUID, at date: Date) {
        settings.markQuickUnlockStored(for: id, fullUnlock: date)
    }

    /// The material is gone (expired, failed); quick unlock stays on and is stored again
    /// after the next full unlock.
    func markRemoved(_ id: UUID) { settings.markQuickUnlockRemoved(for: id) }

    func disable(_ id: UUID) { settings.setQuickUnlockEnabled(false, for: id) }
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
