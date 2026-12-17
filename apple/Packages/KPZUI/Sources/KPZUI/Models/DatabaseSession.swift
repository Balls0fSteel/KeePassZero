// One open database: one tab (D8). Locked, unlocking (KDF running) or unlocked.

import Foundation
import KPZCore
import KPZPlatform
import Observation

/// The state of one database tab.
public enum SessionState: Sendable, Equatable {
    /// Shows the unlock form.
    case locked
    /// The key derivation is running; can be cancelled.
    case unlocking
    /// Shows the library.
    case unlocked
}

/// One database in one tab. Locking never closes the tab (UX.md).
@MainActor
@Observable
public final class DatabaseSession: Identifiable {
    /// Same as the recent-list id for this file.
    public let id: UUID
    /// Tab title: the database name or the file name.
    public var displayName: String
    public private(set) var state: SessionState = .locked
    /// The unlock form's state.
    public let unlockForm: UnlockModel
    /// The library while unlocked; nil while locked.
    public private(set) var library: LibraryModel?
    /// The database file, when known (nil for a restored session until its bookmark
    /// resolves).
    public private(set) var fileURL: URL?
    /// Security-scoped bookmark of the database file.
    public private(set) var bookmark: Data?
    /// Bookmark of the remembered key file, if any (never the file's contents).
    public private(set) var keyFileBookmark: Data?
    /// Quick unlock is turned on for this database.
    public private(set) var isQuickUnlockEnabled = false

    @ObservationIgnored private let services: SessionServices
    @ObservationIgnored private var vault: Vault?
    @ObservationIgnored private var cancelToken: CancelToken?
    /// Counts unlock attempts; a result for an older attempt (cancelled, locked) is dropped.
    @ObservationIgnored private var attempt = 0
    /// Told when the remembered key file changes (the app updates the recent list).
    @ObservationIgnored var onKeyFileBookmarkChange: (@MainActor (DatabaseSession) -> Void)?

    /// A session with preview services and no file (previews, snapshots).
    public convenience init(id: UUID = UUID(), displayName: String) {
        self.init(
            id: id, displayName: displayName, fileURL: nil, bookmark: nil,
            keyFileBookmark: nil, services: .preview())
    }

    init(
        id: UUID, displayName: String, fileURL: URL?, bookmark: Data?, keyFileBookmark: Data?,
        services: SessionServices
    ) {
        self.id = id
        self.displayName = displayName
        self.fileURL = fileURL
        self.bookmark = bookmark
        self.keyFileBookmark = keyFileBookmark
        self.services = services
        self.unlockForm = UnlockModel()
        unlockForm.cancelHandler = { [weak self] in self?.cancelUnlock() }
        prepareForm()
    }

    /// True when this session shows the file at `url`.
    func refers(to url: URL) -> Bool {
        guard let fileURL else { return false }
        return sameFile(fileURL, url)
    }

    // MARK: Unlock

    /// Unlocks with what the form holds (password, key file). The password is cleared from
    /// the form when the attempt starts.
    public func unlock() async {
        let password = unlockForm.password
        unlockForm.password = ""
        await unlock(password: password, keyFile: unlockForm.keyFileURL)
    }

    /// Opens the database with a password and optional key file. Runs the KDF off the main
    /// actor; state goes locked -> unlocking -> unlocked, or back to locked with an error in
    /// `unlockForm.errorMessage`. An empty password with a key file means "key file only".
    public func unlock(password: String, keyFile: URL?) async {
        guard state == .locked else { return }
        unlockForm.password = ""
        let rememberKeyFile = unlockForm.rememberKeyFile
        let token = begin()
        let generation = attempt
        let files = services.files
        do {
            let location = try resolveLocation()
            let bytes = try await files.read(location)
            let keyData: Data? = if let keyFile { try await files.read(keyFile) } else { nil }
            let credentials = Credentials(
                password: password.isEmpty && keyData != nil ? nil : Data(password.utf8),
                keyFile: keyData)
            let vault = try await offMain {
                try Vault.open(bytes: bytes, credentials: credentials, cancel: token)
            }
            try await finish(vault, generation: generation)
            guard generation == attempt else { return }
            updateKeyFileBookmark(keyFile: keyFile, remember: rememberKeyFile)
            storeQuickUnlockMaterial(vault)
        } catch {
            fail(error, generation: generation)
        }
    }

    /// Cancels a running unlock (the CancelToken). The form comes back without an error.
    public func cancelUnlock() {
        guard state == .unlocking else { return }
        cancelToken?.cancel()
        cancelToken = nil
        attempt += 1
        state = .locked
        unlockForm.isBusy = false
        unlockForm.show(nil)
    }

    /// Drops the vault and every decrypted value; clears the clipboard if it holds our copy;
    /// shows the unlock form again. The tab stays.
    public func lock() {
        if state == .unlocking { cancelUnlock() }
        attempt += 1
        library?.discard()
        library = nil
        vault?.lock()
        vault = nil
        if state == .unlocked { services.clipboard.clearIfOurs() }
        state = .locked
        unlockForm.reset()
        prepareForm()
    }

    // MARK: Quick unlock

    /// Unlocks with Touch ID (D13). Any failure falls back to the form: a cancelled prompt
    /// silently, an expired or refused material with a message.
    public func quickUnlock() async {
        guard state == .locked, unlockForm.canQuickUnlock else { return }
        let token = begin()
        let generation = attempt
        let store = services.quickUnlockStore
        let client = services.quickUnlockClient
        let blob: Data
        do {
            let reason = String(localized: "unlock “\(displayName)”", bundle: .module)
            blob = try await store.load(for: id, reason: reason)
        } catch PlatformError.notFound {
            forgetQuickUnlockMaterial()
            fail(QuickUnlockError.refused, generation: generation)
            return
        } catch PlatformError.unavailable {
            fail(QuickUnlockError.refused, generation: generation)
            return
        } catch {
            fail(error, generation: generation)  // a cancelled prompt shows no message
            return
        }
        guard generation == attempt else { return }
        guard let envelope = QuickUnlockEnvelope(blob),
            !envelope.isExpired(at: services.now(), days: services.settings.quickUnlockDays)
        else {
            forgetQuickUnlockMaterial()
            fail(QuickUnlockError.expired, generation: generation)
            return
        }
        do {
            let bytes = try await services.files.read(try resolveLocation())
            let material = envelope.material
            let vault = try await offMain {
                try client.open(bytes: bytes, material: material, cancel: token)
            }
            if client.materialIsStale(after: vault) {
                // Another save renewed the KDF seed: keep the new transformed key, but the
                // expiry still counts from the last full unlock (D20).
                storeQuickUnlockMaterial(vault, storedAt: envelope.storedAt)
            }
            try await finish(vault, generation: generation)
        } catch VaultError.WrongKey {
            // The credentials changed since the material was stored.
            forgetQuickUnlockMaterial()
            fail(QuickUnlockError.refused, generation: generation)
        } catch {
            fail(error, generation: generation)
        }
    }

    /// Turns quick unlock on or off for this database. Turned on while unlocked, the
    /// material is stored now; while locked, after the next full unlock. Returns whether it
    /// is on afterwards (off when this device or build cannot do it).
    @discardableResult
    public func setQuickUnlockEnabled(_ enabled: Bool) -> Bool {
        let registry = services.quickUnlockRegistry
        if enabled, quickUnlockPossible {
            registry.enable(id)
            if let vault { storeQuickUnlockMaterial(vault) }
        } else {
            try? services.quickUnlockStore.remove(for: id)
            registry.disable(id)
        }
        isQuickUnlockEnabled = registry.isEnabled(id)
        refreshQuickUnlockButton()
        return isQuickUnlockEnabled
    }

    /// The device, the build and the core can do quick unlock.
    public var quickUnlockPossible: Bool {
        services.quickUnlockStore.isAvailable && services.quickUnlockClient.isSupported
    }

    // MARK: Internals

    private enum QuickUnlockError: Error {
        case expired, refused
    }

    /// Starts an attempt: unlocking state, a fresh cancel token.
    private func begin() -> CancelToken {
        attempt += 1
        let token = CancelToken()
        cancelToken = token
        state = .unlocking
        unlockForm.isBusy = true
        unlockForm.show(nil)
        return token
    }

    /// The database file's URL, from the bookmark when there is one.
    private func resolveLocation() throws -> URL {
        if let bookmark {
            let resolved = try services.files.resolve(bookmark)
            fileURL = resolved.url
            if resolved.isStale, let fresh = services.files.makeBookmark(for: resolved.url) {
                self.bookmark = fresh
            }
            return resolved.url
        }
        guard let fileURL else { throw PlatformError.notFound }
        return fileURL
    }

    /// Builds the library (snapshots off the main actor) and shows it, unless the attempt
    /// was cancelled or the session locked meanwhile.
    private func finish(_ vault: Vault, generation: Int) async throws {
        guard generation == attempt else {
            vault.lock()
            return
        }
        let snapshot: LibrarySnapshot
        do {
            snapshot = try await offMain { try LibrarySnapshot.load(from: vault) }
        } catch {
            vault.lock()
            throw error
        }
        guard generation == attempt else {
            vault.lock()
            return
        }
        self.vault = vault
        cancelToken = nil
        library = LibraryModel(vault: vault, snapshot: snapshot, services: services)
        state = .unlocked
        unlockForm.reset()
    }

    private func fail(_ error: any Error, generation: Int) {
        guard generation == attempt else { return }
        cancelToken = nil
        state = .locked
        unlockForm.isBusy = false
        let failure: UnlockFailure? =
            switch error {
            case QuickUnlockError.expired: .quickUnlockExpired
            case QuickUnlockError.refused: .quickUnlockFailed
            default: UnlockFailure.from(error)
            }
        unlockForm.show(failure)
        refreshQuickUnlockButton()
    }

    /// Fills the form from what is remembered: the key file, the Touch ID button.
    private func prepareForm() {
        if let keyFileBookmark, unlockForm.keyFileURL == nil,
            let resolved = try? services.files.resolve(keyFileBookmark)
        {
            unlockForm.keyFileURL = resolved.url
            unlockForm.rememberKeyFile = true
        }
        isQuickUnlockEnabled = services.quickUnlockRegistry.isEnabled(id)
        refreshQuickUnlockButton()
    }

    /// Updates `unlockForm.canQuickUnlock` (expiry moves with the clock): call when the tab
    /// gets focus, before offering Touch ID.
    public func refreshQuickUnlockButton() {
        let registry = services.quickUnlockRegistry
        guard quickUnlockPossible, let storedAt = registry.storedAt(id) else {
            unlockForm.canQuickUnlock = false
            return
        }
        unlockForm.canQuickUnlock = !quickUnlockIsExpired(
            storedAt: storedAt, now: services.now(), days: services.settings.quickUnlockDays)
    }

    /// After a full unlock: refresh the material when quick unlock is on (D20).
    private func storeQuickUnlockMaterial(_ vault: Vault, storedAt: Date? = nil) {
        let registry = services.quickUnlockRegistry
        guard registry.isEnabled(id), quickUnlockPossible else { return }
        let now = storedAt ?? services.now()
        do {
            let material = try services.quickUnlockClient.material(of: vault)
            let blob = QuickUnlockEnvelope(storedAt: now, material: material).blob
            try services.quickUnlockStore.store(blob: blob, for: id)
            registry.markStored(id, at: now)
        } catch {
            registry.markRemoved(id)
        }
    }

    private func forgetQuickUnlockMaterial() {
        try? services.quickUnlockStore.remove(for: id)
        services.quickUnlockRegistry.markRemoved(id)
        unlockForm.canQuickUnlock = false
    }

    /// Remembers (or forgets) the key file used for a successful unlock.
    private func updateKeyFileBookmark(keyFile: URL?, remember: Bool) {
        let new: Data? =
            if remember, let keyFile { services.files.makeBookmark(for: keyFile) } else { nil }
        guard new != keyFileBookmark else { return }
        if remember, keyFile != nil, new == nil { return }  // keep the old one on failure
        keyFileBookmark = new
        onKeyFileBookmarkChange?(self)
    }
}
