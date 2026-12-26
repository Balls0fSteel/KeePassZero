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
    /// Editing and saving while unlocked; nil while locked.
    public private(set) var editor: DatabaseEditor?
    /// The database file, when known (nil for a restored session until its bookmark
    /// resolves).
    public private(set) var fileURL: URL?
    /// Security-scoped bookmark of the database file.
    public private(set) var bookmark: Data?
    /// Bookmark of the remembered key file, if any (never the file's contents).
    public private(set) var keyFileBookmark: Data?

    @ObservationIgnored private let services: SessionServices
    @ObservationIgnored private var vault: Vault?
    @ObservationIgnored private var cancelToken: CancelToken?
    /// The generation of the current unlock attempt (password or quick). Lock, cancel,
    /// turning quick unlock off (for a quick attempt), closing the tab and a newer attempt
    /// all move it on; a result for an older generation is locked and dropped, and only the
    /// current attempt writes or deletes quick-unlock material.
    @ObservationIgnored private var attempt = 0
    /// What kind of attempt is running (nil when none).
    @ObservationIgnored private var attemptKind: AttemptKind?
    /// A vault an attempt opened whose library is still being built; locked at once when
    /// the attempt ends.
    @ObservationIgnored private var pendingVault: Vault?
    /// The identity of the file the pending vault was read from (D11 change detection).
    @ObservationIgnored private var pendingIdentity: FileIdentity?
    /// When the last full unlock (password or key file) behind the open vault happened: set
    /// by a full unlock, taken from the stored envelope by a quick unlock. Quick-unlock
    /// material is always stored with this date, so its expiry is never renewed (D20).
    @ObservationIgnored private var fullUnlockAt: Date?
    /// The hardware key of the running unlock attempt (M7); cancelled with it.
    @ObservationIgnored private var attemptDevice: HardwareKeyDevice?
    /// The hardware key of the open vault: every save asks it again.
    @ObservationIgnored private var activeDevice: HardwareKeyDevice?
    /// Keeps the key service running while the vault holds a key.
    @ObservationIgnored private var keyHold: HardwareKeyHold?
    /// The last lock came before another file was merged; the next editor says so.
    @ObservationIgnored private var mergeWasCut = false
    /// The tab was closed: the session never unlocks again.
    @ObservationIgnored private(set) var isClosed = false
    /// Opaque navigation IDs survive a lock, even with recent files disabled.
    @ObservationIgnored var position: LibraryModel.Position?
    @ObservationIgnored var savePosition: ((LibraryModel.Position) -> Void)?
    /// Told when the remembered key file or the database's bookmark changes (the app
    /// updates the recent list and the bookmarks AutoFill uses).
    @ObservationIgnored var onKeyFileBookmarkChange: (@MainActor (DatabaseSession) -> Void)?

    private enum AttemptKind {
        case password, quick
    }

    /// The app's settings (the window layout, for the views).
    var settings: AppSettings { services.settings }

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
        self.unlockForm = UnlockModel(hardwareKeys: services.hardwareKeys)
        unlockForm.cancelHandler = { [weak self] in self?.cancelUnlock() }
        prepareForm()
    }

    /// The open vault while unlocked, for the browser bridge (M8); nil otherwise.
    var browserVault: Vault? { state == .unlocked ? vault : nil }

    /// Quick unlock is turned on for this database (read from the one registry in
    /// `AppSettings`, so a change made there shows here).
    public var isQuickUnlockEnabled: Bool { services.quickUnlockRegistry.isEnabled(id) }

    /// True when this session shows the file at `url`.
    func refers(to url: URL) -> Bool {
        guard let fileURL else { return false }
        return sameFile(fileURL, url)
    }

    /// Changes whenever an unlock attempt starts or ends, or the session locks: a queued
    /// request made at one generation is stale at another.
    var unlockGeneration: Int { attempt }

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
    /// Cancelling the calling task cancels the attempt.
    public func unlock(password: String, keyFile: URL?) async {
        unlockForm.password = ""
        guard state == .locked, !isClosed, !Task.isCancelled else { return }
        let rememberKeyFile = unlockForm.rememberKeyFile
        let device = unlockForm.hardwareKey.makeDevice()
        let token = begin(.password)
        let generation = attempt
        useForAttempt(device)
        let files = services.files
        await withTaskCancellationHandler {
            do {
                let location = try resolveLocation()
                let snapshot = try await files.readSnapshot(location)
                let bytes = snapshot.data
                try checkCurrent(generation)
                if let cost = unapprovedUnusualCost(of: bytes) {
                    unlockForm.password = password  // kept for "Unlock Anyway"
                    ask(cost, quick: false)
                    return
                }
                let keyData: Data? = if let keyFile { try await files.read(keyFile) } else { nil }
                try checkCurrent(generation)
                let credentials = Credentials(
                    password: password.isEmpty && (keyData != nil || device != nil)
                        ? nil : Data(password.utf8),
                    keyFile: keyData)
                let vault = try await offMain {
                    if let device {
                        // The key may be asked for a touch: off the main thread.
                        try Vault.openWithHardwareKey(
                            bytes: bytes, credentials: credentials, device: device, cancel: token)
                    } else {
                        try Vault.open(bytes: bytes, credentials: credentials, cancel: token)
                    }
                }
                try adopt(vault, identity: snapshot.identity, generation: generation)
                try await finish(generation: generation, token: token, quick: false)
                fullUnlockAt = services.now()
                editor?.keyFileInUse = keyFile.map(KeyFileInUse.file) ?? .none
                updateKeyFileBookmark(keyFile: keyFile, remember: rememberKeyFile)
                storeQuickUnlockMaterial(vault)
            } catch {
                fail(error, generation: generation)
            }
        } onCancel: {
            token.cancel()
        }
    }

    /// The user signed in again (D39): the form no longer says that it is needed.
    public func clearCloudFailure() {
        if case .cloud = unlockForm.failure { unlockForm.show(nil) }
    }

    /// Cancels a running unlock (the CancelToken). The form comes back without an error.
    public func cancelUnlock() {
        guard state == .unlocking else { return }
        endAttempt()
        state = .locked
        unlockForm.isBusy = false
        unlockForm.show(nil)
    }

    /// Drops the vault and every decrypted value; clears the clipboard if it holds our copy;
    /// shows the unlock form again. The tab stays.
    public func lock() {
        if state == .unlocking { cancelUnlock() }
        endAttempt()
        if let editor { mergeWasCut = editor.losesMerge }
        editor?.discard()
        editor = nil
        if let library {
            position = library.position
            savePosition?(library.position)
        }
        library?.discard()
        library = nil
        vault?.lock()
        vault = nil
        releaseHardwareKey()
        fullUnlockAt = nil
        if state == .unlocked { services.clipboard.clearIfOurs() }
        state = .locked
        unlockForm.reset()
        prepareForm()
    }

    /// Protect an unfinished phone form without silently committing it.
    public func lockKeepingDraft(_ draft: EntryEditorModel) async -> Bool {
        guard let editor, state == .unlocked, draft.isDirty else { return await lockSavingFirst() }
        guard await editor.keepDraft(draft) else { return false }
        if self.editor === editor { lock() }
        return true
    }

    /// An explicit lock can ask about drafts. Automatic locks must never wait for a dialog.
    func requestLock() {
        #if os(macOS)
            guard library?.entryWindows.resolveChanges() != false else { return }
        #endif
        lockSoon()
    }

    /// The entry windows with edits that nobody saved (Mac). An explicit lock has asked by now.
    private var unsavedDrafts: [EntryEditorModel] {
        #if os(macOS)
            library?.entryWindows.unsaved ?? []
        #else
            []
        #endif
    }

    /// Locks now when nothing is unsaved, else after saving (`lockSavingFirst`).
    public func lockSoon() {
        guard let editor, state == .unlocked,
            // An import or a browser request may be inside the vault.
            editor.isDirty || editor.isSaving || !editor.browserGate.isIdle || !unsavedDrafts.isEmpty
        else {
            lock()
            return
        }
        Task { await lockSavingFirst() }
    }

    /// Saves unsaved changes (or keeps them in the container when the file cannot take
    /// them), then locks. Automatic locks and Command-L go through here. When neither
    /// works, the database stays open and the editor shows why: a lock never drops an
    /// edit (AGENTS.md rule 1). False then.
    @discardableResult
    public func lockSavingFirst() async -> Bool {
        if let editor, state == .unlocked {
            var rounds = 0
            while true {
                guard await editor.saveBeforeLock() else { return false }
                // Another lock path may have run while saving.
                guard self.editor === editor else { return true }
                // Browser requests are refused since the save began; one already inside the
                // vault is waited for, and what it changed is saved before the lock.
                let idle = await editor.waitForBrowserIdle()
                guard self.editor === editor else { return true }
                if idle, !editor.hasChangesSinceSafe { break }
                rounds += 1
                if !idle || rounds >= 3 {
                    editor.resumeAfterRefusedLock()
                    return false
                }
            }
            let drafts = unsavedDrafts
            if !drafts.isEmpty {
                await editor.keepDrafts(drafts)
                guard self.editor === editor else { return true }
            }
        }
        lock()
        return true
    }

    /// The tab is closing: save first like a lock; false keeps the tab (nothing locked).
    func closeSavingFirst() async -> Bool {
        guard await lockSavingFirst() else { return false }
        close()
        return true
    }

    /// Rebuilds the library from the vault after a change (edit, undo, merge). The
    /// selection, search and sidebar choice stay.
    func reloadLibrary() {
        guard let vault, let library else { return }
        let load = services.loadSnapshot
        reloadTask?.cancel()
        reloadTask = Task { [weak self, weak library] in
            guard let snapshot = try? await offMain({ try load(vault, nil) }),
                !Task.isCancelled, let library, self?.library === library
            else { return }
            library.reload(snapshot)
        }
    }

    @ObservationIgnored private var reloadTask: Task<Void, Never>?

    /// The tab closes: lock, and refuse every later unlock (a queued Touch ID offer, a late
    /// result).
    func close() {
        lock()
        isClosed = true
        unlockForm.canQuickUnlock = false
        unlockForm.hardwareKey.reset()
    }

    // MARK: Quick unlock

    /// Unlocks with Touch ID (D13). Any failure falls back to the form: a cancelled prompt
    /// silently, an expired or refused material with a message. Cancelling the calling task
    /// cancels the attempt.
    public func quickUnlock() async {
        guard state == .locked, !isClosed, !Task.isCancelled, unlockForm.canQuickUnlock,
            services.quickUnlockRegistry.isEnabled(id)
        else { return }
        let token = begin(.quick)
        let generation = attempt
        await withTaskCancellationHandler {
            await runQuickUnlock(token: token, generation: generation)
        } onCancel: {
            token.cancel()
        }
    }

    private func runQuickUnlock(token: CancelToken, generation: Int) async {
        let store = services.quickUnlockStore
        let client = services.quickUnlockClient
        let blob: Data
        do {
            let reason = String(localized: "unlock “\(displayName)”", bundle: .module)
            blob = try await store.load(for: id, reason: reason)
            try checkCurrent(generation)
        } catch PlatformError.notFound {
            if isCurrent(generation) { forgetQuickUnlockMaterial() }
            fail(QuickUnlockError.refused, generation: generation)
            return
        } catch PlatformError.unavailable {
            fail(QuickUnlockError.refused, generation: generation)
            return
        } catch {
            fail(error, generation: generation)  // a cancelled prompt shows no message
            return
        }
        guard let envelope = QuickUnlockEnvelope(blob),
            !envelope.isExpired(at: services.now(), days: services.settings.quickUnlockDays)
        else {
            forgetQuickUnlockMaterial()
            fail(QuickUnlockError.expired, generation: generation)
            return
        }
        do {
            let snapshot = try await services.files.readSnapshot(try resolveLocation())
            let bytes = snapshot.data
            try checkCurrent(generation)
            if let cost = unapprovedUnusualCost(of: bytes) {
                ask(cost, quick: true)
                return
            }
            let material = envelope.material
            let vault = try await offMain {
                try client.open(bytes: bytes, material: material, cancel: token)
            }
            try adopt(vault, identity: snapshot.identity, generation: generation)
            try await finish(generation: generation, token: token, quick: true)
            // The expiry still counts from the last full unlock (D20).
            fullUnlockAt = envelope.storedAt
            if let keyFileBookmark, let known = try? services.files.resolve(keyFileBookmark) {
                editor?.keyFileInUse = .file(known.url)
            }
            if client.materialIsStale(after: vault) {
                // Another save renewed the KDF seed: keep the new transformed key.
                storeQuickUnlockMaterial(vault)
            }
        } catch VaultError.WrongKey {
            // The credentials changed since the material was stored.
            if isCurrent(generation) { forgetQuickUnlockMaterial() }
            fail(QuickUnlockError.refused, generation: generation)
        } catch {
            fail(error, generation: generation)
        }
    }

    /// Turns quick unlock on or off for this database. Turned on while unlocked, the
    /// material is stored now (dated by the last full unlock); while locked, after the next
    /// full unlock. Turned off, a Touch ID attempt in flight is cancelled. Returns whether it
    /// is on afterwards (off when this device or build cannot do it).
    @discardableResult
    public func setQuickUnlockEnabled(_ enabled: Bool) -> Bool {
        let registry = services.quickUnlockRegistry
        if enabled, quickUnlockPossible {
            registry.enable(id)
            if let vault { storeQuickUnlockMaterial(vault) }
        } else {
            if state == .unlocking, attemptKind == .quick { cancelUnlock() }
            try? services.quickUnlockStore.remove(for: id)
            registry.disable(id)
        }
        refreshQuickUnlockButton()
        return isQuickUnlockEnabled
    }

    /// The device, the build and the core can do quick unlock.
    public var quickUnlockPossible: Bool {
        services.quickUnlockStore.isAvailable && services.quickUnlockClient.isSupported
            && !usesHardwareKey
    }

    /// This database is opened with a hardware key (remembered, or open now). Touch ID
    /// quick unlock stays off for it: its saves renew the KDF seed and the key's response
    /// belongs to one seed (D20, `docs/work/m7-hwkey.md`).
    public var usesHardwareKey: Bool {
        activeDevice != nil || services.settings.hardwareKeySlot(for: id) != nil
    }

    // MARK: Hardware key

    /// Makes `device` (nil: none) the key of the running attempt; the form shows the touch
    /// prompt while the key is asked.
    private func useForAttempt(_ device: HardwareKeyDevice?) {
        attemptDevice = device
        device?.onAsking { [weak self] asking in
            guard let self, self.state == .unlocking else { return }
            self.unlockForm.isWaitingForKey = asking
        }
    }

    /// The attempt succeeded: the vault keeps its device (every save asks it), the key
    /// service stays running for it, and the database is remembered as using a key and
    /// which slot (never a response).
    private func adoptAttemptDevice(for vault: Vault) {
        let uses = (try? vault.usesHardwareKey()) ?? false
        if uses, let device = attemptDevice {
            device.onAsking(nil)
            activeDevice = device
            attemptDevice = nil
            if keyHold == nil { keyHold = services.hardwareKeys.hold() }
            services.settings.setHardwareKeySlot(device.slot, for: id)
        } else {
            services.settings.setHardwareKeySlot(nil, for: id)
            attemptDevice?.onAsking(nil)
            attemptDevice = nil
        }
        unlockForm.isWaitingForKey = false
    }

    /// The editor changed the database's hardware key (added, replaced or removed it).
    private func adoptKeyChange(_ device: HardwareKeyDevice?) {
        let old = activeDevice
        activeDevice = device
        if device != nil {
            if keyHold == nil { keyHold = services.hardwareKeys.hold() }
            // Touch ID material cannot be made for a hardware-key database.
            setQuickUnlockEnabled(false)
        } else {
            keyHold?.release()
            keyHold = nil
        }
        editor?.setKeyDevice(device)
        if old !== device { old?.close() }
    }

    private func releaseHardwareKey() {
        editor?.setKeyDevice(nil)
        // A wait for a touch ends now (R9); a new unlock queues behind it at the device gate.
        activeDevice?.cancel()
        activeDevice?.onAsking(nil)
        activeDevice?.close()
        activeDevice = nil
        keyHold?.release()
        keyHold = nil
    }

    // MARK: Internals

    private enum QuickUnlockError: Error {
        case expired, refused
    }

    /// Starts an attempt: a new generation, unlocking state, a fresh cancel token.
    private func begin(_ kind: AttemptKind) -> CancelToken {
        endAttempt()
        let token = CancelToken()
        cancelToken = token
        attemptKind = kind
        state = .unlocking
        unlockForm.isBusy = true
        unlockForm.show(nil)
        return token
    }

    /// Ends the current attempt, if any: moves the generation on, cancels the core call and
    /// locks a vault whose library was still being built.
    /// The file's KDF cost when it is unusual and the user has not approved exactly this
    /// cost for this database (approvals are kept per database: header parameters only).
    private func unapprovedUnusualCost(of bytes: Data) -> UnusualKdfCost? {
        guard let cost = try? kdfCost(bytes: bytes), cost.unusual else { return nil }
        let key = "\(cost.family):\(cost.rounds):\(cost.memoryBytes):\(cost.lanes)"
        if services.settings.isKdfCostApproved(key, for: id) { return nil }
        return UnusualKdfCost(
            memoryBytes: cost.memoryBytes, rounds: cost.rounds,
            isArgon2: cost.family != .aesKdf, key: key)
    }

    /// Stops the attempt before the KDF and lets the form ask.
    private func ask(_ cost: UnusualKdfCost, quick: Bool) {
        cancelUnlock()
        unlockForm.unusualCostIsQuick = quick
        unlockForm.unusualCost = cost
    }

    /// "Unlock Anyway": remembers the cost for this database and runs the attempt again.
    public func approveUnusualCost() async {
        guard let cost = unlockForm.unusualCost else { return }
        services.settings.approveKdfCost(cost.key, for: id)
        unlockForm.unusualCost = nil
        if unlockForm.unusualCostIsQuick { await quickUnlock() } else { await unlock() }
    }

    /// "Cancel": nothing runs; the password is cleared from the form.
    public func declineUnusualCost() {
        unlockForm.unusualCost = nil
        unlockForm.password = ""
    }

    private func endAttempt() {
        attempt += 1
        if let device = attemptDevice {
            device.cancel()
            device.onAsking(nil)
        }
        attemptDevice = nil
        unlockForm.isWaitingForKey = false
        cancelToken?.cancel()
        cancelToken = nil
        attemptKind = nil
        pendingVault?.lock()
        pendingVault = nil
        pendingIdentity = nil
    }

    /// True while `generation` is the running attempt and its task is not cancelled.
    private func isCurrent(_ generation: Int) -> Bool {
        generation == attempt && state == .unlocking && !Task.isCancelled
    }

    /// Throws when the attempt `generation` has ended (see `isCurrent`).
    private func checkCurrent(_ generation: Int) throws {
        guard isCurrent(generation) else { throw CancellationError() }
    }

    /// Takes the vault an attempt opened: kept as pending while the attempt is current,
    /// locked at once otherwise.
    private func adopt(_ vault: Vault, identity: FileIdentity, generation: Int) throws {
        guard isCurrent(generation) else {
            vault.lock()
            throw CancellationError()
        }
        pendingVault = vault
        // Published with its vault: a late read of a cancelled attempt cannot replace it.
        pendingIdentity = identity
    }

    /// The user chose this database's file again (File > Open, or the banner's Allow
    /// Saving): keeps a read-write bookmark for it, tells the recent list and AutoFill, and
    /// saves what waits. False when `url` is another file or no bookmark could be made.
    @discardableResult
    func grantWriteAccess(to url: URL) -> Bool {
        guard refers(to: url),
            let fresh = services.files.makeBookmark(for: url, readWrite: true)
        else { return false }
        bookmark = fresh
        fileURL = url
        onKeyFileBookmarkChange?(self)
        editor?.writeAccessGranted()
        return true
    }

    /// The database file's URL, from the bookmark when there is one.
    private func resolveLocation() throws -> URL {
        if let bookmark {
            let resolved = try services.files.resolve(bookmark)
            fileURL = resolved.url
            if resolved.isStale, let fresh = services.files.makeBookmark(for: resolved.url, readWrite: true) {
                self.bookmark = fresh
            }
            return resolved.url
        }
        guard let fileURL else { throw PlatformError.notFound }
        return fileURL
    }

    /// Builds the library for the pending vault (snapshots off the main actor) and shows
    /// it. Throws when the attempt ended meanwhile (its vault is then locked by
    /// `endAttempt`), or, for a quick unlock, when quick unlock was turned off.
    private func finish(generation: Int, token: CancelToken, quick: Bool) async throws {
        guard let vault = pendingVault else { throw CancellationError() }
        try checkCurrent(generation)
        let load = services.loadSnapshot
        let snapshot = try await offMain { try load(vault, token) }
        try checkCurrent(generation)
        guard pendingVault === vault else { throw CancellationError() }
        if quick, !services.quickUnlockRegistry.isEnabled(id) { throw CancellationError() }
        pendingVault = nil
        self.vault = vault
        cancelToken = nil
        attemptKind = nil
        adoptAttemptDevice(for: vault)
        let library = LibraryModel(vault: vault, snapshot: snapshot, services: services)
        if let position { library.restore(position) }
        self.library = library
        let editor = DatabaseEditor(
            vault: vault,
            identity: pendingIdentity ?? FileIdentity(size: -1, modificationDate: nil),
            services: services, backupKey: id.uuidString, databaseID: id,
            location: { [weak self] in
                guard let self else { throw PlatformError.notFound }
                return try self.resolveLocation()
            })
        pendingIdentity = nil
        editor.onChange = { [weak self] in self?.reloadLibrary() }
        editor.onSaved = { [weak self, weak vault] credentialsChanged in
            guard let self, let vault, self.vault === vault else { return }
            // Typing the new credentials is a full unlock for the material's expiry (D20).
            if credentialsChanged {
                self.fullUnlockAt = self.services.now()
                // A changed key (added, replaced, removed) is what the next unlock needs.
                self.services.settings.setHardwareKeySlot(self.activeDevice?.slot, for: self.id)
                // So is a changed key file; the old one would refuse the right password.
                self.updateKeyFileBookmark(keyFile: self.editor?.newKeyFile, remember: self.keyFileBookmark != nil)
            }
            self.storeQuickUnlockMaterial(vault)
            Task { await self.refreshIdentities() }
        }
        editor.onMerged = { [weak self, weak vault] in
            guard let self, let vault, self.vault === vault else { return }
            Task { await self.refreshIdentities() }
        }
        editor.grantWriteAccess = { [weak self] url in self?.grantWriteAccess(to: url) ?? false }
        editor.mergeWasCut = mergeWasCut
        mergeWasCut = false
        editor.setKeyDevice(activeDevice)
        editor.onKeyChanged = { [weak self] device in self?.adoptKeyChange(device) }
        self.editor = editor
        editor.startWatching()
        editor.findKeptChanges()
        editor.checkWriteAccess()
        state = .unlocked
        unlockForm.reset()
        Task { await refreshIdentities() }
    }

    /// Hands this database's identities to the system's AutoFill store (setting on only).
    /// Runs off the main actor and never blocks or fails an unlock or a save.
    func refreshIdentities() async {
        guard services.settings.identityStoreEnabled, let vault else { return }
        guard let identities = try? await offMain({ try vault.credentialIdentities() }),
            self.vault === vault
        else { return }
        services.identitySync.update(database: id, identities: identities)
    }

    /// The attempt `generation` failed or was cancelled: when it is still the current one,
    /// it ends (its vault locked) and the form shows why. Results of older attempts are
    /// dropped silently.
    private func fail(_ error: any Error, generation: Int) {
        guard generation == attempt, state == .unlocking else { return }
        let denied = attemptDevice?.accessDenied ?? false
        endAttempt()
        state = .locked
        unlockForm.isBusy = false
        let failure: UnlockFailure? =
            switch error {
            case QuickUnlockError.expired: .quickUnlockExpired
            case QuickUnlockError.refused: .quickUnlockFailed
            default:
                if let problem = HardwareKeyProblem.from(error, accessDenied: denied) {
                    .hardwareKey(problem)
                } else {
                    UnlockFailure.from(error)
                }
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
        // A database remembered as using a hardware key asks for it again (never a response).
        if !isClosed, let slot = services.settings.hardwareKeySlot(for: id),
            !unlockForm.hardwareKey.isOn
        {
            unlockForm.hardwareKey.slot = slot
            unlockForm.hardwareKey.isOn = true
        }
        refreshQuickUnlockButton()
    }

    /// Updates `unlockForm.canQuickUnlock` (expiry moves with the clock): call when the tab
    /// gets focus, before offering Touch ID.
    public func refreshQuickUnlockButton() {
        let registry = services.quickUnlockRegistry
        guard !isClosed, quickUnlockPossible, let storedAt = registry.storedAt(id) else {
            unlockForm.canQuickUnlock = false
            return
        }
        unlockForm.canQuickUnlock = !quickUnlockIsExpired(
            storedAt: storedAt, now: services.now(), days: services.settings.quickUnlockDays)
    }

    /// While unlocked: store the material when quick unlock is on, dated by the last full
    /// unlock (`fullUnlockAt`), never by now (D20).
    private func storeQuickUnlockMaterial(_ vault: Vault) {
        let registry = services.quickUnlockRegistry
        guard registry.isEnabled(id), quickUnlockPossible, let fullUnlockAt else { return }
        do {
            let material = try services.quickUnlockClient.material(of: vault)
            let blob = QuickUnlockEnvelope(storedAt: fullUnlockAt, material: material).blob
            try services.quickUnlockStore.store(blob: blob, for: id)
            registry.markStored(id, at: fullUnlockAt)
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
