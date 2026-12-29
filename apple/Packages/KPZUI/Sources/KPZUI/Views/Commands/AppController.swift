// The Mac app's wiring around AppModel: one window tab per database (D8), tabs restored
// locked on launch, lock triggers (D12), settings kept in step with the services, and the
// screen-capture block. The App target only creates one controller and installs it.

import Foundation
import KPZPlatform
import Observation

#if os(macOS)
    import AppKit
#endif

/// Owns the app model and the windows that show its sessions.
///
/// Each window registers a slot: a token, the session it shows (nil: the welcome view) and
/// how to make it show another one. `sync()` gives every session without a window one: an
/// empty (welcome) window takes it, else a new window is opened, which joins the tab group.
@MainActor
@Observable
public final class AppController {
    /// The `WindowGroup` id of the database windows.
    public static let windowGroupID = "database"
    /// UserDefaults key of the tabs to reopen at launch (bookmarks and names, no secrets).
    public static let openTabsKey = "openDatabaseTabs"
    /// Tabbing identifier shared by every database window, so they tab together.
    public static let tabbingIdentifier = "KeePassZero.database"

    public let app: AppModel

    /// True from the moment the app agreed to quit: closing windows then neither closes
    /// sessions nor forgets the open tabs.
    public private(set) var isTerminating = false

    /// The unlocked database whose window asks where a setup link's code goes; stays the
    /// same while it is unlocked, so the sheet does not move between windows.
    private var codeSetupSessionID: UUID?

    @ObservationIgnored private let defaults: UserDefaults
    @ObservationIgnored private var slots: [UUID: Slot] = [:]
    /// Registration order of the slots, for a stable choice.
    @ObservationIgnored private var slotOrder: [UUID] = []
    /// Sessions a new window was requested for, not yet registered.
    @ObservationIgnored private var pending: Set<UUID> = []
    /// Sessions Touch ID was offered for since they last locked.
    @ObservationIgnored private var offeredQuickUnlock: Set<UUID> = []
    /// Touch ID offers queued or running, by session; cancelled when the tab closes.
    @ObservationIgnored private var quickUnlockTasks: [UUID: Task<Void, Never>] = [:]
    @ObservationIgnored private var keyCounter = 0
    @ObservationIgnored private var lockTriggers: LockTriggers?
    @ObservationIgnored private var watchers: [Task<Void, Never>] = []
    @ObservationIgnored private var openWindowForSession: (@MainActor (UUID) -> Void)?
    @ObservationIgnored private var openEmptyWindow: (@MainActor () -> Void)?

    /// One window and what it shows.
    private final class Slot {
        var sessionID: UUID?
        let claim: @MainActor (UUID?) -> Void
        var lastKey = 0
        #if os(macOS)
            weak var window: NSWindow?
            var observers: [any NSObjectProtocol] = []
        #endif

        init(sessionID: UUID?, claim: @escaping @MainActor (UUID?) -> Void) {
            self.sessionID = sessionID
            self.claim = claim
        }
    }

    #if os(macOS)
        private struct WeakWindow { weak var window: NSWindow? }
        /// Windows reported before their view registered: `register` attaches them.
        @ObservationIgnored private var earlyWindows: [UUID: WeakWindow] = [:]
    #endif

    /// Reopens the tabs saved at the last quit (locked) and aligns the recent list with
    /// the settings. Call `start()` once the app has launched.
    public init(app: AppModel, defaults: UserDefaults = .standard) {
        self.app = app
        self.defaults = defaults
        if app.recents.isEnabled != app.settings.recentListEnabled {
            app.recents.isEnabled = app.settings.recentListEnabled
        }
        if app.settings.recentListEnabled {
            app.restore(savedTabs())
        } else {
            defaults.removeObject(forKey: Self.openTabsKey)
        }
    }

    // MARK: Launch and quit

    /// Starts the lock triggers (sleep, screen lock, user switch, idle, quit; D12) and the
    /// watchers that keep services in step with the settings. `triggers` is for tests.
    public func start(triggers: LockTriggers? = nil) {
        guard lockTriggers == nil else { return }
        // Fresh bookmarks the AutoFill extension can resolve (the plain ones end with a
        // restart of the Mac).
        app.refreshSharedBookmarks()
        #if os(macOS)
            app.browser.onNeedsAttention = { NSApp.activate() }
            app.browser.refreshManifests()
            app.browser.refresh()
        #endif
        let settings = app.settings
        let triggers = triggers ?? LockTriggers(idleMinutes: settings.idleLockMinutes, settings: settings)
        lockTriggers = triggers
        app.observe(triggers)
        triggers.start()
        watch { settings.idleLockMinutes } onChange: { [weak self] minutes in
            self?.lockTriggers?.idleMinutes = minutes
        }
        // The two-way sync compares with the other side, not with the last value seen:
        // Observations may coalesce a quick off-and-on, and a skipped value lost an update.
        watch(everyChange: true) { settings.recentListEnabled } onChange: { [weak self] enabled in
            self?.recentListSettingChanged(enabled)
        }
        let recents = app.recents
        watch(everyChange: true) { recents.isEnabled } onChange: { [weak self] enabled in
            guard let self, self.app.settings.recentListEnabled != enabled else { return }
            self.app.settings.recentListEnabled = enabled
        }
        #if os(macOS)
            watch { settings.blockScreenCapture } onChange: { [weak self] _ in
                self?.applyScreenCapture()
            }
        #endif
    }

    /// The idle limit the lock triggers use now (tests).
    public var idleMinutesInUse: Int? { lockTriggers?.idleMinutes }

    /// The app agreed to quit: remember the open tabs; later window closes are not the
    /// user closing tabs.
    public func prepareForTermination() {
        saveOpenTabs()
        isTerminating = true
    }

    /// Last step before the process ends: lock everything and clear the clipboard if it
    /// still holds our copy. Synchronous: the lock-trigger stream would not run in time.
    public func finishTermination() {
        if !isTerminating { prepareForTermination() }
        #if os(macOS)
            app.browser.stop()
        #endif
        app.lockAll()
        app.clipboard.clearIfOurs()
        lockTriggers?.stop()
        for task in watchers { task.cancel() }
        watchers.removeAll()
    }

    // MARK: Windows

    /// Lets the controller open windows (from a window's or the commands' environment).
    public func connect(
        openWindowForSession: @escaping @MainActor (UUID) -> Void,
        openEmptyWindow: @escaping @MainActor () -> Void
    ) {
        self.openWindowForSession = openWindowForSession
        self.openEmptyWindow = openEmptyWindow
    }

    /// A window appeared. `claim` makes it show another session (nil: the welcome view).
    public func register(
        window token: UUID, sessionID: UUID?, claim: @escaping @MainActor (UUID?) -> Void
    ) {
        if let slot = slots[token] {
            slot.sessionID = sessionID
            return
        }
        slots[token] = Slot(sessionID: sessionID, claim: claim)
        slotOrder.append(token)
        if let sessionID { pending.remove(sessionID) }
        #if os(macOS)
            if let window = earlyWindows.removeValue(forKey: token)?.window { attach(window, to: token) }
        #endif
    }

    /// The window `token` now shows `sessionID`.
    public func update(window token: UUID, sessionID: UUID?) {
        slots[token]?.sessionID = sessionID
        if let sessionID { pending.remove(sessionID) }
    }

    /// The session a window should show, or nil for the welcome view.
    public func session(for id: UUID?) -> DatabaseSession? {
        guard let id else { return nil }
        return app.sessions.first { $0.id == id }
    }

    /// The session ids each registered window shows (tests).
    public var windowSessions: [UUID?] {
        slotOrder.compactMap { slots[$0] }.map(\.sessionID)
    }

    /// Gives each session without a window one, and saves the open tabs.
    public func sync() {
        guard !isTerminating else { return }
        let live = Set(app.sessions.map(\.id))
        pending.formIntersection(live)
        var shown = Set(slots.values.compactMap(\.sessionID)).union(pending)
        for session in app.sessions where !shown.contains(session.id) {
            shown.insert(session.id)
            if let token = emptySlot(), let slot = slots[token] {
                slot.sessionID = session.id
                slot.claim(session.id)
                #if os(macOS)
                    // Opening into an already active welcome window does not
                    // generate another didBecomeKey notification.
                    if slot.window?.isKeyWindow == true { windowDidBecomeKey(token) }
                    if let window = slot.window { updateTabAccessory(window, session: session) }
                #endif
            } else if let openWindowForSession {
                pending.insert(session.id)
                openWindowForSession(session.id)
            }
        }
        saveOpenTabs()
        placeCodeSetup()
    }

    /// Brings the tab that shows `session` to the front, giving it a window first if needed.
    public func show(_ session: DatabaseSession) {
        sync()
        #if os(macOS)
            if let slot = slots.values.first(where: { $0.sessionID == session.id }),
                let window = slot.window
            {
                window.makeKeyAndOrderFront(nil)
                return
            }
        #endif
        // A window already shows it, or one was requested and has not registered yet.
        if slots.values.contains(where: { $0.sessionID == session.id }) { return }
        if pending.contains(session.id) { return }
        // A Finder event can arrive before the first window connects. Leave that
        // session unclaimed so the first sync can give it a window.
        guard let openWindowForSession else { return }
        pending.insert(session.id)
        openWindowForSession(session.id)
    }

    /// What the system hands over: a database from Finder, or a one-time-code setup link.
    public func openURL(_ url: URL) {
        guard !isTerminating else { return }
        guard app.receiveCodeSetup(url) else { return openDocument(url) }
        codeSetupSessionID = nil
        placeCodeSetup()
        if let session = session(for: codeSetupSessionID) { show(session) }
    }

    /// The setup link the window of `sessionID` asks about, if it is the one to ask.
    func codeSetup(for sessionID: UUID?) -> CodeSetupRequest? {
        guard let sessionID, sessionID == codeSetupSessionID,
            session(for: sessionID)?.state == .unlocked
        else { return nil }
        return app.codeSetup
    }

    /// Picks the window that asks: the unlocked database used last, else the first one to
    /// be unlocked.
    private func placeCodeSetup() {
        guard app.codeSetup != nil else {
            if codeSetupSessionID != nil { codeSetupSessionID = nil }
            return
        }
        if session(for: codeSetupSessionID)?.state == .unlocked { return }
        let target = app.sessions
            .filter { $0.state == .unlocked }
            .max { lastKey(of: $0.id) < lastKey(of: $1.id) }?.id
        if codeSetupSessionID != target { codeSetupSessionID = target }
    }

    private func lastKey(of id: UUID) -> Int {
        slots.values.first { $0.sessionID == id }?.lastKey ?? 0
    }

    /// Only accept local database documents, including files in provider folders.
    public func openDocument(_ url: URL) {
        guard !isTerminating, url.isFileURL, url.pathExtension.lowercased() == "kdbx",
            !url.hasDirectoryPath else { return }
        open(urls: [url])
    }

    /// Opens `urls` (each in its own tab; one already open selects its tab).
    public func open(urls: [URL]) {
        var last: DatabaseSession?
        for url in urls { last = app.open(url: url) }
        sync()
        if let last { show(last) }
    }

    /// The window `token` is closing: its session locks and closes (D8). When it was the
    /// last database, the welcome window comes back.
    public func windowWillClose(_ token: UUID) {
        guard let slot = slots.removeValue(forKey: token) else { return }
        slotOrder.removeAll { $0 == token }
        #if os(macOS)
            for observer in slot.observers { NotificationCenter.default.removeObserver(observer) }
        #endif
        guard !isTerminating, let id = slot.sessionID else { return }
        offeredQuickUnlock.remove(id)
        quickUnlockTasks.removeValue(forKey: id)?.cancel()
        guard let session = session(for: id) else { return }
        #if os(macOS)
            // SwiftUI reports tab closure after the window is gone. Restore the tab
            // if a draft was invalid or the user cancelled the close.
            if session.library?.entryWindows.resolveChanges() == false {
                openWindowForSession?(id)
                return
            }
        #endif
        guard let editor = session.editor, editor.isDirty || editor.isSaving else {
            finishClosing(session)
            return
        }
        // Unsaved edits: the window is gone, but the session stays until they are written
        // (or kept). When neither works, it comes back in a window of its own, unlocked,
        // with the banner saying why: closing a tab never drops an edit.
        Task { @MainActor [weak self] in
            if await session.closeSavingFirst() {
                self?.finishClosing(session)
            } else {
                self?.openWindowForSession?(session.id)
            }
        }
    }

    private func finishClosing(_ session: DatabaseSession) {
        app.close(session)
        saveOpenTabs()
        if app.sessions.isEmpty, slots.isEmpty, let openEmptyWindow {
            // After the close finishes, not inside it.
            Task { @MainActor in openEmptyWindow() }
        }
    }

    /// The window `token` became key: refresh the Touch ID button (its expiry moves with the
    /// clock) and offer Touch ID once per lock (UX.md, Unlock form).
    public func windowDidBecomeKey(_ token: UUID) {
        keyCounter += 1
        guard let slot = slots[token] else { return }
        slot.lastKey = keyCounter
        #if os(macOS)
            if let id = slot.sessionID { app.browser.noteActive(id) }
        #endif
        guard let session = session(for: slot.sessionID) else { return }
        session.refreshQuickUnlockButton()
        guard session.state == .locked, session.unlockForm.canQuickUnlock,
            !session.unlockForm.isBusy, !offeredQuickUnlock.contains(session.id)
        else { return }
        offeredQuickUnlock.insert(session.id)
        // The offer runs after this call returns: by then the tab may have closed, moved to
        // another session, or the session may have locked or started another attempt. Any
        // of those makes it stale.
        let id = session.id
        let generation = session.unlockGeneration
        quickUnlockTasks[id]?.cancel()
        quickUnlockTasks[id] = Task { [weak self, weak session] in
            guard let self, let session, !Task.isCancelled,
                session.unlockGeneration == generation, !session.isClosed,
                self.slots[token]?.sessionID == id,
                self.app.sessions.contains(where: { $0 === session })
            else { return }
            await session.quickUnlock()
            // A newer offer cancels this one before replacing it.
            if !Task.isCancelled { self.quickUnlockTasks[id] = nil }
        }
    }

    /// A session's state changed: once unlocked, the next lock offers Touch ID again.
    public func sessionStateChanged(_ session: DatabaseSession) {
        if session.state == .unlocked { offeredQuickUnlock.remove(session.id) }
        placeCodeSetup()
        #if os(macOS)
            for slot in slots.values where slot.sessionID == session.id {
                if let window = slot.window { updateTabAccessory(window, session: session) }
            }
        #endif
    }

    /// An empty (welcome) window to take a session: the most recently key one.
    private func emptySlot() -> UUID? {
        slotOrder
            .filter { slots[$0]?.sessionID == nil }
            .max { (slots[$0]?.lastKey ?? 0) < (slots[$1]?.lastKey ?? 0) }
    }

    // MARK: Restoring tabs

    /// The tabs saved for the next launch.
    public func savedTabs() -> [RestorableSession] {
        guard let data = defaults.data(forKey: Self.openTabsKey),
            let saved = try? JSONDecoder().decode([RestorableSession].self, from: data)
        else { return [] }
        return saved
    }

    /// Saves the open tabs (bookmarks and names only). Like the recent list, nothing is
    /// kept while that list is turned off.
    private func saveOpenTabs() {
        guard !isTerminating else { return }
        guard app.settings.recentListEnabled,
            let data = try? JSONEncoder().encode(app.restorableSessions)
        else {
            defaults.removeObject(forKey: Self.openTabsKey)
            return
        }
        defaults.set(data, forKey: Self.openTabsKey)
    }

    private func recentListSettingChanged(_ enabled: Bool) {
        if app.recents.isEnabled != enabled { app.recents.isEnabled = enabled }
        saveOpenTabs()
    }

    // MARK: Observation

    /// Calls `onChange` on the main actor each time `value` changes (not for the first).
    /// With `everyChange`, it is called for every observed value, equal or not.
    private func watch<Value: Equatable & Sendable>(
        everyChange: Bool = false,
        _ value: @escaping @MainActor @Sendable () -> Value,
        onChange: @escaping @MainActor (Value) -> Void
    ) {
        let initial = value()
        let stream = Observations { value() }
        watchers.append(
            Task { @MainActor in
                var last = initial
                for await current in stream {
                    guard !Task.isCancelled else { return }
                    if everyChange || current != last {
                        last = current
                        onChange(current)
                    }
                }
            })
    }

    // MARK: AppKit windows

    #if os(macOS)
        var editingSession: DatabaseSession? {
            app.sessions.first { $0.library?.entryWindows.focused != nil }
        }

        public func resolveEntryWindows() -> Bool {
            app.sessions.allSatisfy { $0.library?.entryWindows.resolveChanges() != false }
        }

        /// The NSWindow of the window `token`: tabbing, screen-capture block, lock glyph,
        /// key and close notifications.
        public func attach(_ window: NSWindow, to token: UUID) {
            guard let slot = slots[token] else {
                earlyWindows[token] = WeakWindow(window: window)
                return
            }
            guard slot.window !== window else { return }
            for observer in slot.observers { NotificationCenter.default.removeObserver(observer) }
            slot.window = window
            window.tabbingMode = .preferred
            window.tabbingIdentifier = Self.tabbingIdentifier
            ScreenCapture.setBlocked(app.settings.blockScreenCapture, for: window)
            if let session = session(for: slot.sessionID) {
                updateTabAccessory(window, session: session)
            }
            let center = NotificationCenter.default
            slot.observers = [
                center.addObserver(
                    forName: NSWindow.willCloseNotification, object: window, queue: .main
                ) { [weak self] _ in
                    MainActor.assumeIsolated { self?.windowWillClose(token) }
                },
                center.addObserver(
                    forName: NSWindow.didBecomeKeyNotification, object: window, queue: .main
                ) { [weak self] _ in
                    MainActor.assumeIsolated { self?.windowDidBecomeKey(token) }
                },
            ]
            if window.isKeyWindow { windowDidBecomeKey(token) }
            // A window opened for a session joins the tab group of the window the user was
            // in, even when the system's tab preference says otherwise.
            Task { @MainActor [weak self, weak window] in
                guard let self, let window else { return }
                self.joinTabGroup(window, token: token)
            }
        }

        private func joinTabGroup(_ window: NSWindow, token: UUID) {
            guard (window.tabbedWindows?.count ?? 1) <= 1 else { return }
            let host = slotOrder
                .filter { $0 != token }
                .compactMap { slots[$0] }
                .filter { $0.window?.isVisible == true && $0.window !== window }
                .max { $0.lastKey < $1.lastKey }?
                .window
            guard let host, host.tabGroup !== window.tabGroup else { return }
            host.addTabbedWindow(window, ordered: .above)
            window.makeKeyAndOrderFront(nil)
        }

        /// The window's tab shows a lock while its database is locked (UX.md).
        private func updateTabAccessory(_ window: NSWindow, session: DatabaseSession) {
            guard session.state != .unlocked else {
                window.tab.accessoryView = nil
                return
            }
            let label = String(localized: "Locked", bundle: .module)
            let image = NSImage(systemSymbolName: "lock.fill", accessibilityDescription: label)
            let view = NSImageView(image: image ?? NSImage())
            view.contentTintColor = .secondaryLabelColor
            view.setAccessibilityLabel(label)
            window.tab.accessoryView = view
        }

        /// Applies `AppSettings.blockScreenCapture` to every database window (D12).
        public func applyScreenCapture() {
            let blocked = app.settings.blockScreenCapture
            for session in app.sessions {
                session.library?.entryWindows.applyScreenCapture(blocked)
            }
            for slot in slots.values {
                if let window = slot.window { ScreenCapture.setBlocked(blocked, for: window) }
            }
        }

        /// File > Open: picks databases with the system's open panel and opens each in a tab.
        public func runOpenPanel() {
            let panel = NSOpenPanel()
            panel.canChooseFiles = true
            panel.canChooseDirectories = false
            panel.allowsMultipleSelection = true
            panel.message = String(localized: "Choose a KeePass database to open.", bundle: .module)
            panel.prompt = String(localized: "Open", bundle: .module)
            panel.begin { [weak self] response in
                guard response == .OK else { return }
                let urls = panel.urls
                MainActor.assumeIsolated { self?.open(urls: urls) }
            }
        }
    #endif
}
