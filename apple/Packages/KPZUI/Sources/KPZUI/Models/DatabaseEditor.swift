// Editing and saving an unlocked database (M5; D11, SECURITY_DESIGN.md "Saving"): every
// edit goes through `apply`, auto-save follows a short pause, a file changed by another app
// or device is merged in before anything is written, and changes that cannot be written at
// a lock are kept, encrypted, in the container instead of being dropped.

import Foundation
import KPZCore
import KPZPlatform
import Observation

/// Why the last save did not happen. No paths or values (AGENTS.md rule 4).
public enum SaveFailure: Sendable, Hashable {
    /// The file refuses writing: locked in Finder, or no write permission.
    case readOnly
    /// The file accepts writes but this app was given read access only (a bookmark from
    /// the read-only M4 build): choosing the file again gives write access.
    case noWriteAccess
    /// The file is gone (moved away or deleted).
    case fileMissing
    /// The file was changed elsewhere with other credentials: it cannot be merged.
    case otherCredentials
    /// The file on disk is not a database this key opens (damaged, or another file).
    case cannotMerge
    /// Changes kept at a lock are encrypted with another master key than the file, which was
    /// changed before or after them.
    case keptWithOtherKey
    /// Writing, reading back or verifying failed; the original is untouched.
    case writeFailed
    /// There is no room for the new file or its backup; the original is untouched.
    case diskFull
    /// A KDBX 3.1 file needs permission to be written as 4.1.
    case needsUpgrade
    /// The hardware key could not answer the save (M7): see `HardwareKeyProblem`.
    case hardwareKey(HardwareKeyProblem)
    /// The cloud service did not take the file (D39).
    case cloud(CloudProblem)
}

/// Whether the master key of an open database has a key file.
enum KeyFileInUse: Equatable {
    case none, file(URL)
    /// Opened with Touch ID or Face ID, and no key file is remembered.
    case unknown
}

/// Edits refused while the database is being saved for a lock, tab close or quit.
public enum EditorError: Error, Sendable {
    case closing
}

/// Lets the browser bridge's connection threads ask whether the editor still takes edits,
/// and lets the editor wait for requests already inside the vault. Closed once a lock, tab
/// close or quit starts saving; reopened if that lock is refused (M8 review: a browser edit
/// must never land after the last save decision).
final class BrowserGate: @unchecked Sendable {
    private let lock = NSLock()
    private var isOpen = true
    private var inFlight = 0

    /// True (and counted until `leave`) while open.
    func enter() -> Bool {
        lock.lock()
        defer { lock.unlock() }
        guard isOpen else { return false }
        inFlight += 1
        return true
    }

    func leave() {
        lock.lock()
        inFlight -= 1
        lock.unlock()
    }

    var open: Bool {
        lock.lock()
        defer { lock.unlock() }
        return isOpen
    }

    var isIdle: Bool {
        lock.lock()
        defer { lock.unlock() }
        return inFlight == 0
    }

    func close() {
        lock.lock()
        isOpen = false
        lock.unlock()
    }

    func reopen() {
        lock.lock()
        isOpen = true
        lock.unlock()
    }
}

/// The editing side of an unlocked session. Created at unlock, discarded at lock.
///
/// Every file operation (save, merge of the file as changed elsewhere, merge of kept
/// changes, the save before a lock) runs through one queue, one at a time, so their
/// bookkeeping (`identity`, `savedRevision`) never interleaves. Edits come from the main
/// actor and are counted (`localEdits`), so a merge running meanwhile never marks them saved.
@MainActor
@Observable
public final class DatabaseEditor {
    /// The vault changed since the file was last written.
    public private(set) var hasUnsavedChanges = false
    public private(set) var isSaving = false
    public private(set) var lastFailure: SaveFailure?
    /// The failed save that `.keptWithOtherKey` covers.
    private var failureBefore: SaveFailure?
    public private(set) var lastSaved: Date?
    /// What the last merge from the file brought in (a banner); nil when nothing.
    public private(set) var lastMerge: MergeReport?
    /// `lastMerge` took in changes kept here at an earlier lock, not another app's.
    public private(set) var lastMergeWasKept = false
    /// The first save may write a KDBX 3.1 file as 4.1 (asked once, UX.md).
    public var allowUpgrade = false
    /// A lock, tab close or quit is saving: edits are refused until it ends.
    public private(set) var isClosing = false
    /// True while the hardware key is being asked (a save or a key change): the window shows
    /// "Touch your key" with a Cancel.
    public private(set) var isAskingKey = false
    /// The hardware key this database was opened with (M7); every save asks it again.
    @ObservationIgnored private(set) var hardwareKeyDevice: HardwareKeyDevice?
    /// Told when a key change (`changeKey`) put another device in charge (or none).
    @ObservationIgnored var onKeyChanged: (@MainActor (HardwareKeyDevice?) -> Void)?

    @ObservationIgnored let vault: Vault
    /// Browser requests pass this before they reach the vault.
    @ObservationIgnored nonisolated let browserGate = BrowserGate()
    @ObservationIgnored private let services: SessionServices
    var sessionServices: SessionServices { services }
    @ObservationIgnored private let location: @MainActor () throws -> URL
    @ObservationIgnored private let backupKey: String
    @ObservationIgnored private(set) var identity: FileIdentity
    @ObservationIgnored private var savedRevision: UInt64?
    /// The revision `saveBeforeLock` made safe: written to the file, or kept encrypted in
    /// the container. A later change (a browser request that was inside the vault) means
    /// another round before the lock.
    @ObservationIgnored private var safeRevision: UInt64?
    /// Edits, undos and redos made here (not merges).
    @ObservationIgnored private var localEdits = 0
    @ObservationIgnored private var autoSaveTask: Task<Void, Never>?
    /// The last operation queued; the next one waits for it.
    @ObservationIgnored private var queueTail: Task<Void, Never>?
    @ObservationIgnored private var watcher: FileChangeWatcher?
    @ObservationIgnored private var watchTask: Task<Void, Never>?
    @ObservationIgnored private var discarded = false
    /// Called after the vault changed by a merge, undo or edit: the library reloads.
    @ObservationIgnored var onChange: (@MainActor () -> Void)?
    /// Called after a save reached the file; true when the credentials changed since the
    /// last save (the session refreshes Touch ID material: each save draws a new KDF seed).
    @ObservationIgnored var onSaved: (@MainActor (_ credentialsChanged: Bool) -> Void)?
    /// Called after the file as changed elsewhere was merged in (it may hold entries, such
    /// as a passkey the AutoFill extension saved, that the session hands to the identity
    /// store).
    @ObservationIgnored var onMerged: (@MainActor () -> Void)?
    @ObservationIgnored private var credentialsChanged = false
    /// The master key was changed and no save has written it yet: the file has the old one.
    public var hasUnsavedKey: Bool { credentialsChanged && hasUnsavedChanges }
    /// The key file of the changed credentials; the session remembers it once they are saved.
    @ObservationIgnored private(set) var newKeyFile: URL?
    /// The key file of the open vault's master key, as far as the app can tell.
    @ObservationIgnored var keyFileInUse = KeyFileInUse.unknown
    /// How long auto-save waits after the last edit.
    @ObservationIgnored var autoSaveDelay: Duration = .seconds(2)
    /// The database's id, for the per-database KDF approval (merges, D12 review item).
    @ObservationIgnored private let databaseID: UUID?

    init(
        vault: Vault, identity: FileIdentity, services: SessionServices, backupKey: String,
        databaseID: UUID? = nil, location: @escaping @MainActor () throws -> URL
    ) {
        self.vault = vault
        self.identity = identity
        self.services = services
        self.backupKey = backupKey
        self.databaseID = databaseID
        self.location = location
        self.savedRevision = (try? vault.revision()) ?? 0
        self.allowUpgrade = !((try? vault.info().needsUpgrade) ?? false)
    }

    // MARK: Edits

    /// Performs one edit; the library reloads and auto-save is scheduled. Refused with
    /// `EditorError.closing` while a lock or close is saving.
    @discardableResult
    public func apply(_ command: Command) throws -> ApplyResult {
        guard !isClosing, !discarded else { throw EditorError.closing }
        let result = try vault.apply(command, now: services.now())
        if case .changeCredentials = command { credentialsChanged = true }
        localEdits += 1
        changed()
        return result
    }

    /// Adds what `file` holds and this database does not, in a new group `name` at the top
    /// level: one edit. False when nothing was new. Off the main thread, as a file can hold
    /// many entries; a lock or quit waits for it as it does for a browser request.
    func importEntries(_ file: ImportFile, named name: String) async throws -> Bool {
        guard !isClosing, !discarded, browserGate.enter() else { throw EditorError.closing }
        defer { browserGate.leave() }
        let vault = vault
        let now = services.now().unixSeconds
        let result = try await offMain {
            try vault.importEntries(
                file: file, parentId: nil, groupName: name, skipExisting: true, nowUnix: now)
        }
        guard result.createdId != nil else { return false }
        localEdits += 1
        changed()
        return true
    }

    /// New credentials for the next save.
    func changeKey(_ credentials: Credentials, keyFile: URL?) throws {
        try apply(.changeCredentials(credentials: credentials))
        newKeyFile = keyFile
        keyFileInUse = keyFile.map(KeyFileInUse.file) ?? .none
    }

    // MARK: Hardware key

    /// The vault is protected by a hardware key.
    public var usesHardwareKey: Bool { (try? vault.usesHardwareKey()) ?? false }

    /// Makes `device` the key saves ask (and the one `isAskingKey` follows).
    func setKeyDevice(_ device: HardwareKeyDevice?) {
        if hardwareKeyDevice !== device { hardwareKeyDevice?.onAsking(nil) }
        hardwareKeyDevice = device
        isAskingKey = false
        device?.onAsking { [weak self] asking in self?.isAskingKey = asking }
    }

    /// Ends the wait for a touch (a save asking the key fails with "cancelled"; nothing
    /// is lost).
    public func cancelKeyWait() { hardwareKeyDevice?.cancel() }

    /// Sets the new master key including its hardware key as one edit (D15): `device` is
    /// the key from now on (pass the current `hardwareKeyDevice` to keep it), nil means
    /// none. The device is asked once, here, off the main thread. Throws the core's error;
    /// nothing changes then.
    public func changeKey(
        credentials: Credentials, device: HardwareKeyDevice?, keyFile: URL? = nil
    ) async throws {
        guard !isClosing, !discarded else { throw EditorError.closing }
        let vault = vault
        let now = services.now()
        try await offMain {
            try vault.changeCredentialsWithHardwareKey(
                credentials: credentials, device: device, nowUnix: now.unixSeconds)
        }
        credentialsChanged = true
        newKeyFile = keyFile
        keyFileInUse = keyFile.map(KeyFileInUse.file) ?? .none
        localEdits += 1
        changed()
        if device !== hardwareKeyDevice { onKeyChanged?(device) }
    }

    // MARK: Undo

    /// What Edit > Undo and Redo can do now.
    public private(set) var undoState = UndoState(canUndo: false, canRedo: false, undoKind: nil, redoKind: nil)
    public var canUndo: Bool { undoState.canUndo && !isClosing }
    public var canRedo: Bool { undoState.canRedo && !isClosing }

    public func undo() throws {
        guard !isClosing, !discarded else { throw EditorError.closing }
        _ = try vault.undo()
        localEdits += 1
        changed()
    }

    /// The last `count` commands were one edit of the user: one Undo takes them all back.
    /// Left apart when a browser changed the vault since revision `start`, before them.
    func joinUndo(_ count: UInt32, from start: UInt64) {
        guard currentRevision == start + UInt64(count) else { return }
        try? vault.joinUndo(count: count)
        undoState = (try? vault.undoState()) ?? undoState
    }

    public func redo() throws {
        guard !isClosing, !discarded else { throw EditorError.closing }
        _ = try vault.redo()
        localEdits += 1
        changed()
    }

    /// After any change to the vault (edit, undo, merge).
    func changed() {
        undoState = (try? vault.undoState()) ?? undoState
        hasUnsavedChanges = currentRevision != savedRevision
        onChange?()
        scheduleAutoSave()
    }

    private var currentRevision: UInt64 { (try? vault.revision()) ?? savedRevision ?? 0 }

    /// Whether the vault differs from the file, read from the vault now. The cached
    /// `hasUnsavedChanges` can lag behind a change made off the main actor (a browser
    /// save), so every decision (save, lock, merge, quit) uses this and refreshes the flag.
    var isDirty: Bool {
        let dirty = currentRevision != savedRevision
        if hasUnsavedChanges != dirty { hasUnsavedChanges = dirty }
        return dirty
    }

    /// A change after the last `saveBeforeLock` made things safe.
    var hasChangesSinceSafe: Bool { currentRevision != safeRevision }

    /// Waits (up to about five seconds) until no browser request is inside the vault. The
    /// gate is closed first, so none starts; waiting prompts are refused by the bridge.
    func waitForBrowserIdle() async -> Bool {
        for _ in 0..<500 {
            if browserGate.isIdle { return true }
            try? await Task.sleep(for: .milliseconds(10))
        }
        return browserGate.isIdle
    }

    /// `saveBeforeLock`, then waits for browser requests already inside the vault and saves
    /// what they changed (a few rounds). True when nothing is left unsaved and edits stay
    /// refused; false resumes edits. Quit uses this; a lock adds its own session checks.
    func saveBeforeLockSettled() async -> Bool {
        for _ in 0..<3 {
            guard await saveBeforeLock() else { return false }
            guard await waitForBrowserIdle() else { break }
            if !hasChangesSinceSafe { return true }
        }
        resumeAfterRefusedLock()
        return false
    }

    /// A lock that could not finish: edits resume.
    func resumeAfterRefusedLock() {
        isClosing = false
        cutMerge = false
        browserGate.reopen()
    }

    private func scheduleAutoSave() {
        autoSaveTask?.cancel()
        guard hasUnsavedChanges, services.settings.autoSave, !discarded, !isClosing, !recoveryOnly else { return }
        let delay = autoSaveDelay
        autoSaveTask = Task { [weak self] in
            try? await Task.sleep(for: delay)
            guard !Task.isCancelled else { return }
            await self?.save()
        }
    }

    // MARK: The queue

    /// Runs `body` after every operation queued before it; operations never overlap.
    private func serialized<T: Sendable>(_ body: @escaping @MainActor () async -> T) async -> T {
        let previous = queueTail
        let task = Task { @MainActor in
            await previous?.value
            return await body()
        }
        queueTail = Task { _ = await task.value }
        return await task.value
    }

    // MARK: Saving

    #if os(macOS)
        /// Check before asking for verification and once more in the save queue.
        /// Show the same access advice as a manual save on a read-only file.
        func canSaveBrowserPasskey() -> Bool {
            guard !discarded, !isClosing, !recoveryOnly else { return false }
            guard let url = try? location() else { return fail(.fileMissing) }
            switch services.files.writeAccess(url) {
            case .writable: return true
            case .lockedFile: return fail(.readOnly)
            case .readOnlyGrant: return fail(.noWriteAccess)
            }
        }

        /// A site can accept the public credential as soon as we reply. Keep
        /// creation and the write in one queue slot even with auto-save off.
        func saveBrowserPasskey(
            _ registration: any BrowserPasskeySaveProtocol,
            while pending: @escaping @MainActor () -> Bool
        ) async -> Bool {
            await serialized { [weak self] in
                guard let self, pending(), registration.remainingMs() > 0,
                    self.canSaveBrowserPasskey() else { return false }
                let wasDirty = self.isDirty
                do {
                    try registration.applyTo(vault: self.vault)
                } catch { return false }
                self.localEdits += 1
                self.changed()
                self.autoSaveTask?.cancel()
                guard await self.runSave() else {
                    // Roll back only our own unwritten edit. Other changes
                    // still belong to the editor's retry and recovery paths.
                    if let revision = registration.discardUnwritten(vault: self.vault) {
                        if !wasDirty { self.savedRevision = revision }
                        self.changed()
                    }
                    return false
                }
                return !self.discarded && !self.isClosing && !self.isDirty && pending()
                    && registration.remainingMs() > 0
            }
        }
    #endif

    /// Saves now (Command-S, auto-save). True when the file holds every change.
    @discardableResult
    public func save() async -> Bool {
        autoSaveTask?.cancel()
        return await serialized { [weak self] in
            guard let self, !self.discarded else { return false }
            guard self.isDirty else { return true }
            return await self.runSave()
        }
    }

    /// One save, run from the queue: merges a file changed elsewhere and writes again
    /// until the file holds this vault, or fails.
    private func runSave() async -> Bool {
        guard savesOverNetwork else { return await writeFile() }
        guard !outOfTime else { return fail(.cloud(.offline)) }
        let task = Task { await writeFile() }
        networkSave = task
        defer { networkSave = nil }
        return await task.value
    }

    /// The database is at a cloud service (D39).
    public var savesOverNetwork: Bool { (try? location()).map(CloudAddress.isCloud) ?? false }

    @ObservationIgnored private var networkSave: Task<Bool, Never>?
    @ObservationIgnored private var outOfTime = false
    /// How long a lock waits for the network. The system gives an app in the background about
    /// half a minute, and the encrypted copy that is kept instead needs some of it.
    @ObservationIgnored var networkTimeAtLock: Duration = .seconds(12)

    /// Runs `body`; a save over the network that has not ended after `networkTimeAtLock` is
    /// cut off then, and no other one starts.
    private func limitingNetwork<T: Sendable>(_ body: () async -> T) async -> T {
        guard savesOverNetwork else { return await body() }
        let limit = networkTimeAtLock
        let timer = Task { [weak self] in
            do { try await Task.sleep(for: limit) } catch { return }
            self?.outOfTime = true
            self?.networkSave?.cancel()
        }
        defer {
            timer.cancel()
            outOfTime = false
        }
        return await body()
    }

    private func writeFile() async -> Bool {
        guard !recoveryOnly else { return fail(.writeFailed) }
        isSaving = true
        defer { isSaving = false }
        let vault = vault
        let options = SaveOptions(allowUpgrade: allowUpgrade, renewKdfSeed: true)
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
                if let problem = HardwareKeyProblem.from(
                    error, accessDenied: hardwareKeyDevice?.accessDenied ?? false)
                {
                    return fail(.hardwareKey(problem))
                }
                // Only the hardware key can cancel a save (it passes no cancel token).
                if case VaultError.Cancelled = error { return fail(.hardwareKey(.cancelled)) }
                return fail(.writeFailed)
            }
            let policy: BackupPolicy?
            do { policy = try backupPolicy() } catch {
                return fail(.writeFailed)  // backups are on but cannot be kept: no replace
            }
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
                try? vault.fileWritten()
                savedRevision = revision
                hasUnsavedChanges = currentRevision != savedRevision
                lastFailure = nil
                lastSaved = services.now()
                let changedKey = credentialsChanged
                credentialsChanged = false
                onSaved?(changedKey)
                if hasUnsavedChanges { continue }
                return true
            } catch PlatformError.fileChanged(let newer) {
                guard await mergeIn(newer) else { return false }
            } catch PlatformError.verifyFailed where currentRevision != revision {
                continue  // edited during the save: write again
            } catch PlatformError.fileMissing {
                return fail(.fileMissing)
            } catch PlatformError.diskFull {
                return fail(.diskFull)
            } catch PlatformError.accessDenied {
                return fail(services.files.writeAccess(url) == .readOnlyGrant ? .noWriteAccess : .readOnly)
            } catch let problem as CloudProblem {
                return fail(.cloud(problem))
            } catch is CancellationError {
                return fail(.cloud(.offline))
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

    // MARK: Write access

    /// Takes a file the user chose again to give the app write access (the session makes
    /// a read-write bookmark and tells the recent list and AutoFill). False when it is
    /// another file. Set by the session.
    @ObservationIgnored var grantWriteAccess: (@MainActor (URL) -> Bool)?

    /// The folder of the database file, for the panel that chooses it again.
    var fileFolder: URL? { (try? location())?.deletingLastPathComponent() }

    /// Says at once, before any edit, when the app may only read the file although the
    /// file itself accepts writes (a bookmark from the read-only M4 build), so the user
    /// can choose it again before an edit is refused.
    func checkWriteAccess() {
        guard lastFailure == nil, let url = try? location() else { return }
        if services.files.writeAccess(url) == .readOnlyGrant { lastFailure = .noWriteAccess }
    }

    /// The user chose the file again (`grantWriteAccess` said yes): clears the refusal
    /// and saves what waits.
    func writeAccessGranted() {
        guard lastFailure == .noWriteAccess || lastFailure == .readOnly else { return }
        lastFailure = nil
        if isDirty { Task { _ = await save() } }
    }

    /// nil when backups are off; throws when they are on but the store is unavailable.
    private func backupPolicy() throws -> BackupPolicy? {
        let keep = services.settings.backupCount
        guard keep > 0 else { return nil }
        guard let store = services.backupStore() else { throw PlatformError.writeFailed(.backup) }
        return BackupPolicy(store: store, key: backupKey, keep: keep)
    }

    // MARK: External changes

    /// Starts watching the file for writes by other apps and devices.
    func startWatching() {
        guard watcher == nil, let url = try? location(), url.isFileURL else { return }
        let watcher = FileChangeWatcher(url: url)
        self.watcher = watcher
        watcher.start()
        let events = watcher.events
        watchTask = Task { [weak self] in
            for await event in events {
                guard let self else { return }
                switch event {
                case .changed, .moved: await self.fileChangedElsewhere()
                case .deleted: self.fileDeletedElsewhere()
                }
            }
        }
    }

    /// Asks for the newest version now, merges it in and saves what waits: a cloud service
    /// does not tell us about changes (D39).
    public func refresh() async {
        await fileChangedElsewhere()
        if isDirty { _ = await save() } else if case .cloud = lastFailure { lastFailure = nil }
    }

    /// Another app or device wrote the file: queued behind any save, the file is read
    /// again, merged in, and written back when this side has something the file lacks.
    func fileChangedElsewhere() async {
        await serialized { [weak self] in
            guard let self, !self.discarded, let url = try? self.location(),
                let newer = try? await self.services.files.readSnapshot(url),
                newer.identity.differs(from: self.identity)
            else { return }
            guard await self.mergeIn(newer) else { return }
            if self.hasUnsavedChanges { _ = await self.runSave() }
        }
    }

    private func fileDeletedElsewhere() {
        // The vault stays open; the next save says the file is missing.
        if hasUnsavedChanges { lastFailure = .fileMissing }
    }

    /// Another copy asking for an unusual key derivation is not opened unasked.
    private func mayDerive(_ bytes: Data) -> Bool {
        guard let id = databaseID, let cost = try? kdfCost(bytes: bytes), cost.unusual else { return true }
        let key = "\(cost.family):\(cost.rounds):\(cost.memoryBytes):\(cost.lanes)"
        return services.settings.isKdfCostApproved(key, for: id)
    }

    /// Merges `newer` (the file as it is now) into the vault, from the queue. False when
    /// it cannot be: then nothing of it was merged and `identity` is unchanged, so no save
    /// writes over it.
    private func mergeIn(_ newer: FileSnapshot) async -> Bool {
        guard mayDerive(newer.data) else { return fail(.cannotMerge) }
        let vault = vault
        let data = newer.data
        let now = services.now()
        let wasSaved = !isDirty
        let editsBefore = localEdits
        // The revision the merge starts from. An edit that does not come through `apply`
        // (a browser save) moves it; the merge itself adds exactly one when it changed
        // anything (`report.revision` is read inside the vault's lock).
        let revisionBefore = currentRevision
        do {
            let report = try await offMain {
                try vault.reconcileFile(bytes: data, nowUnix: now.unixSeconds)
            }
            identity = newer.identity
            if report.changed { noteMerge(report) }
            onMerged?()
            // A previously saved local edit can be missing from an incoming copy,
            // even when the merge adds nothing to the in-memory vault.
            // Anything that moved the revision besides the merge itself (a browser edit
            // before, during or after it) is not in the file and stays unsaved.
            let mergeStep: UInt64 = report.changed ? 1 : 0
            let outsideEdit =
                report.revision &- mergeStep != revisionBefore || currentRevision != report.revision
            if wasSaved, localEdits == editsBefore, !outsideEdit {
                savedRevision = report.needsWriteBack ? nil : currentRevision
            }
            changed()
            return true
        } catch VaultError.WrongKey {
            return fail(.otherCredentials)
        } catch {
            return fail(.cannotMerge)
        }
    }

    /// Merges another copy of this database (the same first group and master key) into the
    /// vault. False when it held nothing new; throws when it cannot be merged, and then
    /// nothing changed. The changes are this side's: a save writes them like an edit. A merge
    /// ends what Undo can take back.
    func mergeFile(_ url: URL) async throws -> Bool {
        guard !discarded, !isClosing, !recoveryOnly else { throw EditorError.closing }
        mergeWasCut = false
        cutMerge = false
        mergingFile = true
        do {
            let changed = try await mergeOtherFile(url)
            mergingFile = false
            return changed
        } catch {
            mergingFile = false
            cutMerge = isClosing
            throw error
        }
    }

    private func mergeOtherFile(_ url: URL) async throws -> Bool {
        // Not in the queue: a lock never waits for a file that is slow to come.
        let data = try await services.files.read(url)
        let result = await serialized { [weak self] () -> Result<Bool, any Error> in
            guard let self, !self.discarded, !self.isClosing, !self.recoveryOnly else {
                return .failure(EditorError.closing)
            }
            do {
                guard self.mayDerive(data) else { return .failure(VaultError.Unsupported) }
                let vault = self.vault
                let now = self.services.now()
                let report = try await offMain {
                    try vault.reconcileFile(bytes: data, nowUnix: now.unixSeconds)
                }
                if report.changed {
                    self.noteMerge(report)
                    self.localEdits += 1
                }
                self.mergingFile = false
                self.changed()
                if report.changed { self.onMerged?() }
                return .success(report.changed)
            } catch {
                return .failure(error)
            }
        }
        return try result.get()
    }

    private func noteMerge(_ report: MergeReport, kept: Bool = false) {
        lastMerge = report
        lastMergeWasKept = kept
    }

    public func dismissMergeNotice() { lastMerge = nil }

    /// A lock now would drop a merge of another file, or did: said after the next unlock.
    var losesMerge: Bool { mergingFile || cutMerge || mergeWasCut }
    @ObservationIgnored private var mergingFile = false
    /// The merge ended because a lock had begun.
    @ObservationIgnored private var cutMerge = false
    /// The database locked before another file was merged into it; nothing of it was.
    public internal(set) var mergeWasCut = false

    // MARK: Lock

    /// Stops taking edits now (quit: every database before the first save starts).
    func beginClosing() {
        autoSaveTask?.cancel()
        browserGate.close()
        isClosing = true
    }

    /// Before a lock, tab close or quit. Edits stop; what is unsaved is written, or, when
    /// the file cannot take it, its encrypted bytes (they open only with this database's
    /// credentials) are kept in the container and read back to prove it. True when no
    /// change can be lost by locking; false keeps the database open (edits resume).
    func saveBeforeLock() async -> Bool {
        guard !discarded else { return true }
        autoSaveTask?.cancel()
        browserGate.close()
        isClosing = true
        let safe = await limitingNetwork { await serialized { [weak self] () -> Bool in
            guard let self else { return true }
            guard self.isDirty else {
                self.safeRevision = self.savedRevision
                return true
            }
            if !self.recoveryOnly, await self.runSave() {
                self.safeRevision = self.savedRevision
                return true
            }
            let revision = self.currentRevision
            guard await self.keepUnsaved() else { return false }
            self.safeRevision = revision
            return true
        } }
        if !safe { resumeAfterRefusedLock() }
        return safe
    }

    /// A phone moving to the background may have an unfinished form.
    /// Drain earlier writes, then keep the draft as a separate encrypted
    /// recovery file. Never publish an unfinished form to the provider.
    func keepDraft(_ draft: EntryEditorModel) async -> Bool {
        beginClosing()
        let kept = await limitingNetwork { await serialized { [weak self] in
            guard let self, !self.discarded else { return false }
            self.isClosing = false
            let applied = draft.save()
            self.beginClosing()
            guard applied else { return false }
            self.recoveryOnly = true
            return await self.keepUnsaved()
        } }
        if !kept { resumeAfterRefusedLock() }
        return kept
    }

    /// A Mac locking by itself may have entry windows with unsaved edits. Everything else is
    /// in the file by now. The edits go into an encrypted recovery copy, offered after the next
    /// unlock, and never into the file: nobody pressed Save. The lock goes on in any case, also
    /// when a form is not valid or the copy cannot be written.
    func keepDrafts(_ drafts: [EntryEditorModel]) async {
        await serialized { [weak self] in
            guard let self, !self.discarded else { return }
            self.isClosing = false
            let applied = drafts.filter { $0.save() }
            self.beginClosing()
            guard !applied.isEmpty else { return }
            self.recoveryOnly = true
            _ = await self.keepUnsaved()
        }
    }

    // If even local storage failed, retry the checkpoint without ever
    // substituting a provider write for it.
    public private(set) var recoveryOnly = false

    /// Keeps the current state as an encrypted copy beside the backups, verified.
    ///
    /// A hardware-key database keeps the file's seed here, so the copy is written with the
    /// key that opened the file and the device is not asked: a lock must work with the key
    /// unplugged or untouched (review R1). Only a database never saved, or one whose key
    /// or KDF changed since its last save, still needs the device, and then the lock is
    /// refused with the reason, as before.
    private func keepUnsaved() async -> Bool {
        let vault = vault
        let options = SaveOptions(allowUpgrade: true, renewKdfSeed: !usesHardwareKey)
        guard let store = services.backupStore(),
            let bytes = try? await offMain({ try vault.save(options: options, cancel: nil) })
        else { return false }
        #if os(iOS)
        do {
            try await offMain { try vault.verifySaved(bytes: bytes, cancel: nil) }
        } catch { return false }
        #endif
        let key = Self.unsavedKey(backupKey)
        // A recovery copy may be the only record of an edit. Never rotate
        // these with ordinary backups. The store verifies the exact new file.
        do {
            try store.add(bytes, key: key, keep: .max, now: services.now())
        } catch { return false }
        return true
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
        await serialized { [weak self] in
            guard let self, let store = self.services.backupStore(), !self.keptChanges.isEmpty
            else { return }
            let key = Self.unsavedKey(self.backupKey)
            let vault = self.vault
            let now = self.services.now()
            let pending = self.keptChanges
            var otherKey: [BackupItem] = []
            for item in pending.reversed() {
                do {
                    let data = try store.restore(item, key: key)
                    let report = try await offMain {
                        try vault.reconcileFile(bytes: data, nowUnix: now.unixSeconds)
                    }
                    if report.changed { self.noteMerge(report, kept: true) }
                } catch VaultError.WrongKey {
                    otherKey.append(item)  // stays; the others may still open
                } catch {
                    self.changed()
                    _ = self.fail(.cannotMerge)
                    return
                }
            }
            let merged = pending.filter { !otherKey.contains($0) }
            if !merged.isEmpty {
                self.localEdits += 1  // merged-in edits are this side's: they must be written
                self.changed()
                guard await self.runSave() else { return }
                for item in merged { try? store.remove(item, key: key) }
                self.findKeptChanges()
            }
            if !otherKey.isEmpty {
                if self.lastFailure != .keptWithOtherKey { self.failureBefore = self.lastFailure }
                _ = self.fail(.keptWithOtherKey)
            }
        }
    }

    /// Deletes the kept copies without merging them.
    public func discardKeptChanges() {
        guard let store = services.backupStore() else { return }
        let key = Self.unsavedKey(backupKey)
        for item in keptChanges { try? store.remove(item, key: key) }
        findKeptChanges()
        if lastFailure == .keptWithOtherKey { lastFailure = hasUnsavedChanges ? failureBefore : nil }
    }

    /// Stops watching and saving. The session locks the vault.
    func discard() {
        discarded = true
        browserGate.close()
        autoSaveTask?.cancel()
        watchTask?.cancel()
        watcher?.stop()
        watcher = nil
        onChange = nil
        onSaved = nil
        onMerged = nil
    }
}
