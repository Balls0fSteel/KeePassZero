// The app wiring without windows: which window shows which session, closing tabs, tabs
// restored locked, quit, lock triggers, settings kept in step, and the Command-C rule.

import AppKit
import Foundation
import KPZPlatform
import SwiftUI
import Testing

@testable import KPZUI

/// Records what the controller asks of the window system.
@MainActor
private final class FakeWindows {
    var opened: [UUID] = []
    var emptyOpened = 0
    /// The session id each fake window shows, by token.
    var shows: [UUID: UUID?] = [:]

    func connect(_ controller: AppController) {
        controller.connect(
            openWindowForSession: { [unowned self] in opened.append($0) },
            openEmptyWindow: { [unowned self] in emptyOpened += 1 })
    }

    /// A window appearing with `sessionID`, as DatabaseWindow registers.
    @discardableResult
    func appear(_ controller: AppController, showing sessionID: UUID? = nil) -> UUID {
        let token = UUID()
        shows[token] = sessionID
        controller.register(window: token, sessionID: sessionID) { [unowned self] id in
            shows[token] = id
        }
        controller.sync()
        return token
    }
}

private func fakeCenters() -> LockTriggers.Centers {
    LockTriggers.Centers(
        workspace: NotificationCenter(), distributed: NotificationCenter(),
        app: NotificationCenter())
}

/// Waits (up to about a second) for `condition`.
@MainActor
private func eventually(_ condition: @MainActor () -> Bool) async -> Bool {
    for _ in 0..<100 {
        if condition() { return true }
        try? await Task.sleep(for: .milliseconds(10))
    }
    return condition()
}

@MainActor
@Suite struct AppControllerTests {
    /// The window can be known before its view registers.
    @Test func closingALockedWindowThatCameBeforeItsViewClosesTheDatabase() async {
        let test = TestApp()
        let controller = AppController(app: test.app, defaults: test.defaults)
        let windows = FakeWindows()
        windows.connect(controller)
        let session = test.app.open(url: fixtureURL(fastFixture))
        let token = UUID()
        let window = NSWindow(
            contentRect: NSRect(x: -6000, y: -4000, width: 200, height: 100), styleMask: [.titled],
            backing: .buffered, defer: true)
        window.isReleasedWhenClosed = false
        controller.attach(window, to: token)
        controller.register(window: token, sessionID: session.id) { _ in }
        #expect(window.tabbingIdentifier == AppController.tabbingIdentifier)
        #expect(window.tab.accessoryView != nil)
        window.close()
        #expect(test.app.sessions.isEmpty)
        #expect(controller.windowSessions.isEmpty)
        #expect(controller.savedTabs().isEmpty)
        #expect(await eventually { windows.emptyOpened == 1 })
    }

    @Test func finderOpenBeforeFirstWindowAndWhileRunning() {
        let test = TestApp()
        let controller = AppController(app: test.app, defaults: test.defaults)
        let windows = FakeWindows()
        let first = fixtureURL(fastFixture)
        controller.openDocument(first)
        windows.connect(controller)
        let welcome = windows.appear(controller)
        #expect(controller.windowSessions == test.app.sessions.map { Optional($0.id) })
        #expect(windows.shows[welcome] == .some(test.app.sessions.first?.id))
        controller.openDocument(fixtureURL(binFixture))
        controller.openDocument(first)
        #expect(test.app.sessions.count == 2)
        #expect(test.app.sessions.allSatisfy { $0.state == .locked })
        #expect(windows.opened == [test.app.sessions.last?.id].compactMap { $0 })
    }

    @Test func finderAcceptsOnlyDatabaseFileURLs() throws {
        let test = TestApp()
        let controller = AppController(app: test.app, defaults: test.defaults)
        controller.openDocument(try #require(URL(string: "https://example.invalid/test.kdbx")))
        controller.openDocument(URL(fileURLWithPath: "/test.keyx"))
        controller.openDocument(URL(fileURLWithPath: "/folder.kdbx", isDirectory: true))
        #expect(test.app.sessions.isEmpty)
        controller.openDocument(fixtureURL(fastFixture).deletingPathExtension().appendingPathExtension("KDBX"))
        #expect(test.app.sessions.count == 1)
    }

    @Test func welcomeWindowTakesTheFirstSessionAndNewWindowsTheRest() {
        let test = TestApp()
        let controller = AppController(app: test.app, defaults: test.defaults)
        let windows = FakeWindows()
        windows.connect(controller)
        let welcome = windows.appear(controller)
        #expect(windows.shows[welcome] == .some(nil))

        let first = test.app.open(url: fixtureURL(fastFixture))
        controller.sync()
        #expect(windows.shows[welcome] == .some(first.id))
        #expect(windows.opened.isEmpty)

        let second = test.app.open(url: fixtureURL(binFixture))
        controller.sync()
        controller.sync()  // every window syncs; only one window is asked for
        #expect(windows.opened == [second.id])

        windows.appear(controller, showing: second.id)
        controller.sync()
        #expect(windows.opened == [second.id])
        #expect(controller.windowSessions == [first.id, second.id])
    }

    @Test func openingAnOpenDatabaseAgainOpensNoWindow() {
        let test = TestApp()
        let controller = AppController(app: test.app, defaults: test.defaults)
        let windows = FakeWindows()
        windows.connect(controller)
        windows.appear(controller)
        controller.open(urls: [fixtureURL(fastFixture)])
        controller.open(urls: [fixtureURL(fastFixture)])
        #expect(test.app.sessions.count == 1)
        #expect(windows.opened.isEmpty)
    }

    @Test func closingATabLocksAndClosesItsSession() async {
        let test = TestApp()
        let controller = AppController(app: test.app, defaults: test.defaults)
        let windows = FakeWindows()
        windows.connect(controller)
        let session = await test.unlocked()
        let token = windows.appear(controller)
        #expect(windows.shows[token] == .some(session.id))
        #expect(session.state == .unlocked)

        controller.windowWillClose(token)
        #expect(session.state == .locked)
        #expect(test.app.sessions.isEmpty)
        #expect(controller.savedTabs().isEmpty)
        // The last database closed: the welcome window comes back.
        #expect(await eventually { windows.emptyOpened == 1 })
    }

    @Test func closingTheWelcomeWindowDoesNotReopenIt() async {
        let test = TestApp()
        let controller = AppController(app: test.app, defaults: test.defaults)
        let windows = FakeWindows()
        windows.connect(controller)
        let token = windows.appear(controller)
        controller.windowWillClose(token)
        try? await Task.sleep(for: .milliseconds(50))
        #expect(windows.emptyOpened == 0)
    }

    @Test func openTabsComeBackLockedAfterARelaunch() async throws {
        let test = TestApp()
        let controller = AppController(app: test.app, defaults: test.defaults)
        let session = await test.unlocked()
        controller.sync()
        #expect(controller.savedTabs().map(\.id) == [session.id])

        let library = try #require(session.library)
        let entry = try #require(library.visibleEntries.first)
        library.expandedGroups = [entry.groupID, "missing"]
        library.selection = .group(entry.groupID)
        library.selectedEntryID = entry.id
        library.searchText = "never persisted"
        controller.prepareForTermination()
        controller.finishTermination()

        // A new app over the same defaults and files.
        let relaunched = AppModel(
            settings: AppSettings(defaults: test.defaults),
            recents: RecentDatabases(defaults: test.defaults), clipboard: InMemoryClipboard(),
            quickUnlock: InMemoryQuickUnlockStore(isAvailable: false),
            bookmarks: BookmarkStore(), fileReader: FileReader(),
            quickUnlockClient: FakeQuickUnlockClient(password: fastPassword),
            files: test.files, defaults: test.defaults, now: { .now })
        _ = AppController(app: relaunched, defaults: test.defaults)
        #expect(relaunched.sessions.map(\.id) == [session.id])
        #expect(relaunched.sessions.first?.state == .locked)
        let restored = try #require(relaunched.sessions.first)
        #expect(restored.displayName == session.displayName)
        #expect(restored.library == nil)
        restored.unlockForm.password = fastPassword
        await restored.unlock()
        let resumed = try #require(restored.library)
        #expect(resumed.selection == .group(entry.groupID))
        #expect(resumed.expandedGroups == [entry.groupID])
        #expect(resumed.selectedEntryID == entry.id)
        #expect(resumed.searchText.isEmpty)
        relaunched.removeRecent(id: restored.id)
        restored.lock()
        #expect(test.defaults.dictionary(forKey: AppModel.positionsKey)?.isEmpty == true)
    }

    @Test func noTabsAreRememberedWhileTheRecentListIsOff() async {
        let test = TestApp()
        test.app.settings.recentListEnabled = false
        let controller = AppController(app: test.app, defaults: test.defaults)
        _ = await test.unlocked()
        controller.sync()
        #expect(controller.savedTabs().isEmpty)
        #expect(test.defaults.object(forKey: AppController.openTabsKey) == nil)
    }

    @Test func quittingKeepsTheTabsLocksAndClearsTheClipboard() async {
        let test = TestApp()
        let controller = AppController(app: test.app, defaults: test.defaults)
        let windows = FakeWindows()
        windows.connect(controller)
        let session = await test.unlocked()
        let token = windows.appear(controller)
        session.library?.select(entry: session.library?.visibleEntries.first?.id)
        session.library?.detail?.copyPassword()
        #expect(test.clipboard.contents != nil)

        controller.prepareForTermination()
        controller.windowWillClose(token)  // windows closing during quit are not tab closes
        #expect(test.app.sessions.count == 1)
        controller.finishTermination()
        #expect(session.state == .locked)
        #expect(test.clipboard.contents == nil)
        #expect(controller.savedTabs().map(\.id) == [session.id])
    }

    @Test func lockTriggersLockEveryDatabase() async {
        let test = TestApp()
        let controller = AppController(app: test.app, defaults: test.defaults)
        let centers = fakeCenters()
        controller.start(
            triggers: LockTriggers(
                settings: test.app.settings, centers: centers, idleSeconds: { 0 }))
        let session = await test.unlocked()
        centers.workspace.post(name: NSWorkspace.willSleepNotification, object: nil)
        #expect(await eventually { session.state == .locked })
        controller.finishTermination()
    }

    @Test func settingsStayInStepWithTheServices() async {
        let test = TestApp()
        let controller = AppController(app: test.app, defaults: test.defaults)
        controller.start(
            triggers: LockTriggers(
                settings: test.app.settings, centers: fakeCenters(), idleSeconds: { 0 }))

        test.app.settings.idleLockMinutes = 3
        #expect(await eventually { controller.idleMinutesInUse == 3 })

        test.app.settings.recentListEnabled = false
        #expect(await eventually { !test.app.recents.isEnabled })

        test.app.recents.isEnabled = true
        #expect(await eventually { test.app.settings.recentListEnabled })
        controller.finishTermination()
    }

    @Test func touchIDIsOfferedOncePerLockWhenTheTabBecomesKey() async {
        let test = TestApp()
        let controller = AppController(app: test.app, defaults: test.defaults)
        let windows = FakeWindows()
        windows.connect(controller)
        let session = await test.unlocked()
        #expect(session.setQuickUnlockEnabled(true))
        session.lock()
        let token = windows.appear(controller)
        #expect(session.unlockForm.canQuickUnlock)

        controller.windowDidBecomeKey(token)
        #expect(await eventually { session.state == .unlocked })
        controller.sessionStateChanged(session)

        // Unlocked in between (the view reports it): offered again on the next lock.
        session.lock()
        controller.windowDidBecomeKey(token)
        #expect(await eventually { session.state == .unlocked })
        // Not reported as unlocked (as after a cancelled prompt): no second offer.
        session.lock()
        controller.windowDidBecomeKey(token)
        try? await Task.sleep(for: .milliseconds(50))
        #expect(session.state == .locked)
    }

    /// Opening a database with no empty window asks for one window, not two.
    @Test func openingWithoutAnEmptyWindowAsksForOneWindow() {
        let test = TestApp()
        let controller = AppController(app: test.app, defaults: test.defaults)
        let windows = FakeWindows()
        windows.connect(controller)
        controller.open(urls: [fixtureURL(fastFixture)])
        let session = try? #require(test.app.sessions.first)
        #expect(windows.opened == [session?.id].compactMap { $0 })
        controller.open(urls: [fixtureURL(fastFixture)])
        #expect(windows.opened.count == 1)
    }

    /// A Touch ID offer queued when the tab became key is dropped when the session locks
    /// again, or the tab closes, before it runs.
    @Test(arguments: [false, true])
    func aQueuedTouchIDOfferDiesWithALockOrItsTab(closeTab: Bool) async {
        let test = TestApp()
        let controller = AppController(app: test.app, defaults: test.defaults)
        let windows = FakeWindows()
        windows.connect(controller)
        let session = await test.unlocked()
        #expect(session.setQuickUnlockEnabled(true))
        session.lock()
        let token = windows.appear(controller)
        #expect(session.unlockForm.canQuickUnlock)

        controller.windowDidBecomeKey(token)
        // Before the offer runs:
        if closeTab { controller.windowWillClose(token) } else { session.lock() }
        try? await Task.sleep(for: .milliseconds(100))
        #expect(session.state == .locked)
        #expect(test.quickUnlockGate.loads == 0)
        guard closeTab else { return }
        // A closed session never unlocks again.
        #expect(session.isClosed)
        await session.quickUnlock()
        session.unlockForm.password = fastPassword
        await session.unlock()
        #expect(session.state == .locked)
    }

    @Test func commandCCopiesTextWhenSelectedElseThePassword() {
        let detail = EntryDetailModel(
            entryID: "e1", title: "Demo",
            fields: [FieldRow(id: "Password", label: "Password", value: nil, isConcealed: true)])
        #expect(CommandRouting.copyRoute(textSelected: false, detail: detail) == .password)
        #expect(CommandRouting.copyRoute(textSelected: true, detail: detail) == .selectedText)
        #expect(CommandRouting.copyRoute(textSelected: false, detail: nil) == .selectedText)
        let noPassword = EntryDetailModel(entryID: "e2", title: "Demo")
        #expect(CommandRouting.copyRoute(textSelected: false, detail: noPassword) == .selectedText)
    }

    @Test func onlyWebURLsAreOpened() {
        func detail(_ url: String) -> EntryDetailModel {
            EntryDetailModel(
                entryID: "e", title: "Demo",
                fields: [FieldRow(id: "URL", label: "URL", value: url, isConcealed: false)])
        }
        #expect(CommandRouting.webURL(in: detail("https://example.test"))?.host == "example.test")
        #expect(CommandRouting.webURL(in: detail("file:///etc/hosts")) == nil)
        #expect(CommandRouting.webURL(in: detail("cmd://run")) == nil)
        #expect(CommandRouting.webURL(in: nil) == nil)
    }
}
