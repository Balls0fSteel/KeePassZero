// Editing and saving an unlocked database (M5; D11, SECURITY_DESIGN.md "Saving"): every
// edit goes through `apply`, auto-save follows a short pause, a file changed by another app
// or device is merged in before anything is written, and changes that cannot be written at
// a lock are kept, encrypted, in the container instead of being dropped.

import Foundation
import KPZCore
import KPZPlatform
import Observation

/// Why the last save did not happen. No paths or values (AGENTS.md rule 4).
public enum SaveFailure: Sendable, Equatable {
    /// The sandbox refuses writing: the file was opened read-only (M4 bookmark).
    case readOnly
    /// The file is gone (moved away or deleted).
    case fileMissing
    /// The file was changed elsewhere with other credentials: it cannot be merged.
    case otherCredentials
    /// The file on disk is not a database this key opens (damaged, or another file).
    case cannotMerge
    /// Writing, reading back or verifying failed; the original is untouched.
    case writeFailed
    /// A KDBX 3.1 file needs permission to be written as 4.1.
    case needsUpgrade
}

/// The editing side of an unlocked session. Created at unlock, discarded at lock.
@MainActor
@Observable
public final class DatabaseEditor {
    /// The vault changed since the file was last written.
    public private(set) var hasUnsavedChanges = false
    public private(set) var isSaving = false
    public private(set) var lastFailure: SaveFailure?
    public private(set) var lastSaved: Date?
    /// What the last merge from the file brought in (a banner); nil when nothing.
    public private(set) var lastMerge: MergeReport?
    /// The first save may write a KDBX 3.1 file as 4.1 (asked once, UX.md).
    public var allowUpgrade = false

    @ObservationIgnored let vault: Vault
    @ObservationIgnored private let services: SessionServices
    @ObservationIgnored private let location: @MainActor () throws -> URL
    @ObservationIgnored private let backupKey: String
    @ObservationIgnored private(set) var identity: FileIdentity
    @ObservationIgnored private var savedRevision: UInt64
    @ObservationIgnored private var autoSaveTask: Task<Void, Never>?
    @ObservationIgnored private var saveTask: Task<Bool, Never>?
    @ObservationIgnored private var watcher: FileChangeWatcher?
    @ObservationIgnored private var watchTask: Task<Void, Never>?
    @ObservationIgnored private var discarded = false
    /// Called after the vault changed by a merge, undo or edit: the library reloads.
    @ObservationIgnored var onChange: (@MainActor () -> Void)?
    /// How long auto-save waits after the last edit.
    @ObservationIgnored var autoSaveDelay: Duration = .seconds(2)

    init(
        vault: Vault, identity: FileIdentity, services: SessionServices, backupKey: String,
        location: @escaping @MainActor () throws -> URL
    ) {
        self.vault = vault
        self.identity = identity
        self.services = services
        self.backupKey = backupKey
        self.location = location
        self.savedRevision = (try? vault.revision()) ?? 0
        self.allowUpgrade = !((try? vault.info().needsUpgrade) ?? false)
    }

    // MARK: Edits

    /// Performs one edit; the library reloads and auto-save is scheduled.
    @discardableResult
    public func apply(_ command: Command) throws -> ApplyResult {
        let result = try vault.apply(command, now: services.now())
        changed()
        return result
    }

    // MARK: Undo

    /// What Edit > Undo and Redo can do now.
    public private(set) var undoState = UndoState(canUndo: false, canRedo: false, undoKind: nil, redoKind: nil)
    public var canUndo: Bool { undoState.canUndo }
    public var canRedo: Bool { undoState.canRedo }

    public func undo() throws {
        _ = try vault.undo()
        changed()
    }

    public func redo() throws {
        _ = try vault.redo()
        changed()
    }

    /// After any change to the vault (edit, undo, merge).
    func changed() {
        undoState = (try? vault.undoState()) ?? undoState
        hasUnsavedChanges = currentRevision != savedRevision
        onChange?()
        scheduleAutoSave()
    }

    private var currentRevision: UInt64 { (try? vault.revision()) ?? savedRevision }

    private func scheduleAutoSave() {
        autoSaveTask?.cancel()
        guard hasUnsavedChanges, services.settings.autoSave, !discarded else { return }
        let delay = autoSaveDelay
        autoSaveTask = Task { [weak self] in
            try? await Task.sleep(for: delay)
            guard !Task.isCancelled else { return }
            await self?.save()
        }
    }

    // MARK: Saving

    /// Saves now (Command-S, auto-save, before lock). Waits for a save already running and
    /// saves again if edits came in meanwhile. True when the file holds every change.
    @discardableResult
    public func save() async -> Bool {
        autoSaveTask?.cancel()
        if let running = saveTask { _ = await running.value }
        guard !discarded else { return false }
        guard hasUnsavedChanges else { return true }
        let task = Task { await self.runSave() }
        saveTask = task
        let ok = await task.value
        if saveTask == task { saveTask = nil }
        return ok
    }

    private func runSave() async -> Bool {
        isSaving = true
        defer { isSaving = false }
        let vault = vault
        let options = SaveOptions(allowUpgrade: allowUpgrade, renewKdfSeed: true)
        // A file changed elsewhere is merged and the save starts again; a few rounds at most.
        for _ in 0..<4 {
            guard !discarded else { return false }
            let url: URL
            do { url = try location() } catch {
                return fail(.fileMissing)
            }
            let revision = currentRevision
            let bytes: Data
            do {
                bytes = try await offMain { try vault.save(options: options, cancel: nil) }
            } catch VaultError.UpgradeRequired {
                return fail(.needsUpgrade)
            } catch {
                return fail(.writeFailed)
            }
            let policy = backupPolicy()
            do {
                let newIdentity = try await services.files.save(
                    bytes, to: url, expected: identity,
                    verify: { read in
                        // An edit since `save` changes what the file must equal: refuse,
                        // and the loop writes the newer state.
                        guard (try? vault.revision()) == revision else {
                            throw VaultError.SaveFailed
                        }
                        try await offMain { try vault.verifySaved(bytes: read, cancel: nil) }
                    },
                    backups: policy, watcher: watcher)
                identity = newIdentity
                savedRevision = revision
                hasUnsavedChanges = currentRevision != savedRevision
                lastFailure = nil
                lastSaved = services.now()
                if hasUnsavedChanges { continue }
                return true
            } catch PlatformError.fileChanged(let newer) {
                guard await mergeIn(newer) else { return false }
            } catch PlatformError.verifyFailed where currentRevision != revision {
                continue  // edited during the save: write again
            } catch PlatformError.fileMissing {
                return fail(.fileMissing)
            } catch PlatformError.accessDenied {
                return fail(.readOnly)
            } catch {
                return fail(.writeFailed)
            }
        }
        return fail(.writeFailed)
    }

    private func fail(_ failure: SaveFailure) -> Bool {
        lastFailure = failure
        return false
    }

    private func backupPolicy() -> BackupPolicy? {
        let keep = services.settings.backupCount
        guard keep > 0, let store = services.backupStore() else { return nil }
        return BackupPolicy(store: store, key: backupKey, keep: keep)
    }

    // MARK: External changes

    /// Starts watching the file for writes by other apps and devices.
    func startWatching() {
        guard watcher == nil, let url = try? location() else { return }
        let watcher = FileChangeWatcher(url: url)
        self.watcher = watcher
        watcher.start()
        let events = watcher.events
        watchTask = Task { [weak self] in
            for await event in events {
                guard let self else { return }
                if case .changed = event { await self.fileChangedElsewhere() }
            }
        }
    }

    /// Another app or device wrote the file: merge it in, and write the result back when
    /// this side has something the file lacks.
    func fileChangedElsewhere() async {
        guard !discarded, saveTask == nil, let url = try? location() else { return }
        guard let newer = try? await services.files.readSnapshot(url),
            newer.identity.differs(from: identity)
        else { return }
        guard await mergeIn(newer) else { return }
        if hasUnsavedChanges { await save() }
    }

    /// Merges `newer` (the file as it is now) into the vault. False when it cannot be.
    private func mergeIn(_ newer: FileSnapshot) async -> Bool {
        let vault = vault
        let data = newer.data
        let now = services.now()
        let before = currentRevision
        do {
            let report = try await offMain {
                try vault.merge(otherBytes: data, otherCredentials: nil, now: now)
            }
            identity = newer.identity
            if report.changed { lastMerge = report }
            // With nothing unsaved before, the vault now equals the newer file; otherwise
            // this side's changes still have to be written.
            if before == savedRevision { savedRevision = currentRevision }
            changed()
            return true
        } catch VaultError.WrongKey {
            return fail(.otherCredentials)
        } catch {
            return fail(.cannotMerge)
        }
    }

    public func dismissMergeNotice() { lastMerge = nil }

    // MARK: Lock

    /// Before a lock: write what is unsaved. When the file cannot take it, the encrypted
    /// bytes (they open with this database's credentials) are kept in the container to be
    /// offered at the next unlock, so a lock never drops an edit.
    func saveBeforeLock() async {
        guard hasUnsavedChanges, !discarded else { return }
        if await save() { return }
        let vault = vault
        let options = SaveOptions(allowUpgrade: true, renewKdfSeed: true)
        guard let bytes = try? await offMain({ try vault.save(options: options, cancel: nil) }),
            let store = services.backupStore()
        else { return }
        try? store.add(bytes, key: Self.unsavedKey(backupKey), keep: 5, now: services.now())
    }

    /// Where changes that could not be written are kept.
    static func unsavedKey(_ backupKey: String) -> String { backupKey + "-unsaved" }

    // MARK: Changes kept at an earlier lock

    /// Changes an earlier lock could not write (newest first); offered after unlock.
    public private(set) var keptChanges: [BackupItem] = []

    /// Looks for changes kept at an earlier lock (after unlock).
    func findKeptChanges() {
        guard let store = services.backupStore() else { return }
        keptChanges = (try? store.list(key: Self.unsavedKey(backupKey))) ?? []
    }

    /// Merges every kept copy into the vault (they open with this database's key), then
    /// saves; the copies are deleted once the file holds them.
    public func mergeKeptChanges() async {
        guard let store = services.backupStore(), !keptChanges.isEmpty else { return }
        let key = Self.unsavedKey(backupKey)
        let vault = vault
        let now = services.now()
        for item in keptChanges.reversed() {
            guard let data = try? store.restore(item, key: key) else { continue }
            do {
                let report = try await offMain {
                    try vault.merge(otherBytes: data, otherCredentials: nil, now: now)
                }
                if report.changed { lastMerge = report }
            } catch {
                _ = fail(.cannotMerge)
                return
            }
        }
        changed()
        if await save() || !hasUnsavedChanges {
            try? store.deleteAll(key: key)
            keptChanges = []
        }
    }

    /// Deletes the kept copies without merging them.
    public func discardKeptChanges() {
        guard let store = services.backupStore() else { return }
        try? store.deleteAll(key: Self.unsavedKey(backupKey))
        keptChanges = []
    }

    /// Stops watching and saving. The session locks the vault.
    func discard() {
        discarded = true
        autoSaveTask?.cancel()
        watchTask?.cancel()
        watcher?.stop()
        watcher = nil
        onChange = nil
    }
}
