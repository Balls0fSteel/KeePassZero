import KPZCloud
import KPZCore
import KPZPlatform
import KPZUI
import SwiftUI
import LocalAuthentication
import UniformTypeIdentifiers

@MainActor
final class PhoneClipboard: ClipboardService {
    private var owned: Int?
    private var timer: Task<Void, Never>?

    func copy(secret: String, clearAfter: Duration?) {
        timer?.cancel()
        timer = nil
        let board = UIPasteboard.general
        var options: [UIPasteboard.OptionsKey: Any] = [.localOnly: true]
        if let clearAfter {
            options[.expirationDate] = Date().addingTimeInterval(Double(clearAfter.components.seconds))
        }
        board.setItems([[UTType.utf8PlainText.identifier: secret, "org.nspasteboard.ConcealedType": Data()]],
                       options: options)
        owned = board.changeCount
        guard let clearAfter else { return }
        timer = Task { [weak self] in
            do { try await Task.sleep(for: clearAfter) } catch { return }
            self?.clearIfOurs()
        }
    }

    /// The app goes to the background, usually to paste this copy elsewhere (D43): the lock
    /// that follows leaves it alone, and the system removes it when its time is up. Without a
    /// time the user asked to keep it.
    func leaveToSystem() {
        timer?.cancel()
        timer = nil
        owned = nil
    }

    func clearIfOurs() {
        timer?.cancel()
        if owned == UIPasteboard.general.changeCount { UIPasteboard.general.items = [] }
        owned = nil
    }
}

@MainActor @Observable
final class PhoneModel {
    let app: AppModel
    /// The cloud services of this build; nil when it names none (D39).
    let cloud: PhoneCloud?
    private(set) var current: DatabaseSession?
    var draft: EntryEditorModel?
    /// The password generator while it is open, from the home screen or over a database.
    var generator: GeneratorModel?
    private(set) var securing = false
    private(set) var blocked = false
    /// Reset navigation and the inactivity timer even if a failed lock
    /// leaves the same library in memory until the owner authenticates.
    var visibleLibraryID: ObjectIdentifier? {
        guard !securing, !blocked else { return nil }
        return current?.library.map(ObjectIdentifier.init)
    }
    var badFile = false
    var notice: String?
    private var backgroundTask = UIBackgroundTaskIdentifier.invalid
    private var authentication: LAContext?
    private var mustFinishLock: Bool {
        draft?.isDirty == true || current?.editor?.hasUnsavedChanges == true ||
            current?.editor?.isSaving == true
    }
    var indexFailed = false

    init(container: SharedContainer = .current(),
         quick: any QuickUnlockStore = SecureEnclaveQuickUnlockStore(),
         cloud storage: CloudStorage? = CloudStorage()) {
        _ = hardenProcess()
        PhoneExport.clearLeftovers()
        let defaults = container.defaults
        app = AppModel(settings: AppSettings(defaults: defaults),
                       recents: RecentDatabases(defaults: defaults),
                       clipboard: PhoneClipboard(), quickUnlock: quick,
                       sharedContainer: container, cloud: storage)
        cloud = storage.map(PhoneCloud.init)
        storage?.keepOnly(app.recents.items.compactMap { CloudAddress.url(fromBookmark: $0.bookmark) })
        app.refreshSharedBookmarks()
        if app.settings.backupCount < 1 { app.settings.backupCount = 10 }
        if defaults === UserDefaults.standard {
            let publish = { [weak self] in
                guard let self else { return }
                indexFailed = !PhoneAutoFillIndex().publish(app.recents, settings: app.settings)
            }
            app.recents.onChange = publish
            let previous = app.settings.onChange
            app.settings.onChange = { key in
                previous?(key)
                if [.recentListEnabled, .quickUnlockDays, .quickUnlockDatabases, .identityStoreEnabled].contains(key) { publish() }
            }
            publish()
        }
    }

    func open(_ url: URL) {
        guard url.isFileURL, !url.hasDirectoryPath, url.pathExtension.lowercased() == "kdbx"
        else { badFile = true; return }
        let started = url.startAccessingSecurityScopedResource()
        defer { if started { url.stopAccessingSecurityScopedResource() } }
        show { app.open(url: url) }
    }

    /// Opens and unlocks a database just made here and moved to `url`.
    func openNew(_ url: URL, password: String, keyFile: URL?) async {
        open(url)
        guard let session = current, session.fileURL == url else { return }
        session.unlockForm.rememberKeyFile = keyFile != nil
        await session.unlock(password: password, keyFile: keyFile)
    }

    /// A database at a cloud service, by its address and file name.
    func open(cloud url: URL, fileName: String) {
        show { app.open(url: url, fileName: fileName) }
    }

    private func show(_ open: () -> DatabaseSession) {
        guard !securing, !blocked, !mustFinishLock else {
            notice = "Finish your current edit or lock the database before opening another file."
            return
        }
        generator = nil
        close()
        current = open()
    }

    func open(_ recent: RecentDatabase) {
        guard !securing, !blocked, !mustFinishLock else { return }
        close()
        current = app.open(recent: recent)
    }

    /// A code from the scanner. iOS runs the passkey exchange with the other device and
    /// calls the AutoFill extension; the app makes no connection for it.
    func handle(_ code: ScannedCode) {
        switch code {
        case .passkey(let url):
            UIApplication.shared.open(url) { [weak self] opened in
                guard !opened else { return }
                self?.notice = "iOS did not accept this passkey code. Scan it with the Camera app instead."
            }
        case .codeSetup(let url):
            _ = app.receiveCodeSetup(url)
        }
    }

    func close() {
        guard !securing, !blocked else { return }
        if mustFinishLock { lock(closeAfter: true); return }
        draft?.discard()
        draft = nil
        if let current {
            app.close(current)
            // Nothing stays of a database that is not remembered.
            if let url = current.fileURL, CloudAddress.isCloud(url), !app.recents.contains(id: current.id) {
                cloud?.storage.forget(url)
            }
        }
        current = nil
    }

    func setRemembered(_ enabled: Bool) {
        if !enabled {
            for recent in app.recents.items { forget(recent) }
        }
        app.recents.isEnabled = enabled
        app.settings.recentListEnabled = enabled
    }

    func forget(_ recent: RecentDatabase) {
        try? app.quickUnlock.remove(for: recent.id)
        app.settings.setQuickUnlockEnabled(false, for: recent.id)
        app.removeRecent(id: recent.id)
        if let url = CloudAddress.url(fromBookmark: recent.bookmark) { cloud?.storage.forget(url) }
    }

    func finishForm() {
        let changed = current?.editor?.hasUnsavedChanges == true
        draft = nil
        if changed { save() }
    }

    func save() {
        guard let editor = current?.editor, !securing, !blocked else { return }
        Task { _ = await editor.save() }
    }

    /// Nothing was touched for `idle`: time to lock, unless the settings turn that off.
    func shouldLock(idle: Duration) -> Bool {
        app.settings.idleLockAfter.map { idle >= $0 } ?? false
    }

    /// `leaving`: the app goes to the background, so a copy stays for the app it is meant for.
    func lock(closeAfter: Bool = false, leaving: Bool = false) {
        authentication?.invalidate()
        authentication = nil
        // Also without a database: the generator shows and copies passwords then, too.
        generator = nil
        if leaving { (app.clipboard as? PhoneClipboard)?.leaveToSystem() }
        app.clipboard.clearIfOurs()
        // The picker goes with the library, but perhaps only once the app is in front again.
        PhoneExport.clearFromDatabase()
        guard let session = current, !securing else { return }
        session.library?.detail?.concealAll()
        if !mustFinishLock {
            draft?.discard()
            draft = nil
            session.lock()
            blocked = false
            if closeAfter { close() }
            return
        }
        securing = true
        let editing = draft
        let editor = session.editor
        backgroundTask = UIApplication.shared.beginBackgroundTask(withName: "Secure database") { [weak self] in
            self?.endBackgroundTask()
        }
        Task {
            let safe: Bool
            let unfinished = editing?.isDirty == true || editor?.recoveryOnly == true
            if let editing, editing.isDirty {
                safe = await session.lockKeepingDraft(editing)
            } else {
                safe = await session.lockSavingFirst()
            }
            endBackgroundTask()
            securing = false
            blocked = !safe
            if editing?.isClosed == true || safe { draft = nil }
            guard safe else { return }
            if unfinished || editor?.hasUnsavedChanges == true {
                notice = editor?.hasUnsavedKey == true
                    ? "The new master key is not in the file yet: unlock it with the old one. Your changes are in encrypted recovery on this iPhone, under the new key. Use Recover a Backup to save that copy."
                    : "Changes are in encrypted recovery on this iPhone. Unlock to merge them or use Recover a Backup."
            }
            if closeAfter { close() }
        }
    }

    private func endBackgroundTask() {
        if backgroundTask != .invalid {
            UIApplication.shared.endBackgroundTask(backgroundTask)
            backgroundTask = .invalid
        }
    }

    /// Keep a refused lock completely covered. Only the phone owner may
    /// return to an invalid or conflicting draft to correct it.
    func resumeEditing() async {
        guard blocked, !securing, current?.editor?.recoveryOnly != true else { return }
        let context = LAContext()
        authentication = context
        defer { if authentication === context { authentication = nil } }
        if (try? await context.evaluatePolicy(.deviceOwnerAuthentication,
                localizedReason: "Return to unsaved changes in KeePassZero")) == true,
           authentication === context, !securing, UIApplication.shared.applicationState != .background {
            blocked = false
        }
    }
}
