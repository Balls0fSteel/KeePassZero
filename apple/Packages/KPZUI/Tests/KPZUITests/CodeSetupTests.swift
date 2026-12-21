// One-time-code setup links: what is accepted, which window asks, which entries are
// suggested, and the code stored in a new or an existing entry and read back.

import AppKit
import Foundation
import KPZCore
import KPZPlatform
import SwiftUI
import Testing

@testable import KPZUI

private let secret = "JBSWY3DPEHPK3PXP"

private func link(_ text: String = "totp/Example:jdoe?secret=\(secret)&issuer=Example") throws -> URL {
    try #require(URL(string: "otpauth://" + text))
}

private func request(_ text: String) throws -> CodeSetupRequest {
    try CodeSetupRequest(link: link(text).absoluteString)
}

/// An unlocked copy of a fixture (auto-save off).
@MainActor
private func openCopy(_ t: TestApp, _ fixture: String = fastFixture, password: String = fastPassword)
    async throws -> (session: DatabaseSession, url: URL)
{
    let dir = FileManager.default.temporaryDirectory.appending(path: "KPZUICode-\(UUID().uuidString)")
    try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
    let url = dir.appending(path: "db.kdbx")
    try FileManager.default.copyItem(at: fixtureURL(fixture), to: url)
    let backups = BackupStore(root: dir.appending(path: "Backups"))
    t.app.services.backupStore = { backups }
    t.app.settings.autoSave = false
    let session = t.app.open(url: url)
    session.unlockForm.password = password
    await session.unlock()
    #expect(session.state == .unlocked)
    return (session, url)
}

private func removeCopy(_ url: URL) {
    try? FileManager.default.removeItem(at: url.deletingLastPathComponent())
}

@MainActor
@Suite struct CodeSetupTests {
    @Test func onlySetupLinksAreTakenAndBadOnesSayWhy() throws {
        let app = TestApp().app
        #expect(!app.receiveCodeSetup(URL(filePath: "/demo/db.kdbx")))
        #expect(!app.receiveCodeSetup(try #require(URL(string: "https://example.com"))))
        #expect(app.codeSetup == nil && app.codeSetupProblem == nil)

        #expect(app.receiveCodeSetup(try link("totp/x")))
        #expect(app.codeSetup == nil && app.codeSetupProblem == .unreadable)
        #expect(app.receiveCodeSetup(try link("hotp/x?secret=\(secret)&counter=1")))
        #expect(app.codeSetup == nil && app.codeSetupProblem == .unsupported)

        #expect(app.receiveCodeSetup(try link()))
        let waiting = try #require(app.codeSetup)
        #expect(app.codeSetupProblem == nil)
        #expect(waiting.issuer == "Example" && waiting.account == "jdoe")
        #expect(!"\(waiting)".contains(secret) && !String(reflecting: waiting).contains(secret))
    }

    @Test func aWaitingLinkExpiresAndALockTriggerDropsIt() async throws {
        let app = TestApp().app
        app.receiveCodeSetup(try link(), lifetime: .milliseconds(20))
        #expect(app.codeSetup != nil)
        let gone = await waitFor { app.codeSetup == nil ? true : nil }
        #expect(gone == true)

        app.receiveCodeSetup(try link())
        app.handle(.screenLocked)
        #expect(app.codeSetup == nil)
    }

    @Test func theWindowUsedLastAsksAndALockedOneWaits() async throws {
        let t = TestApp()
        let controller = AppController(app: t.app, defaults: t.defaults)
        let first = t.app.open(url: fixtureURL(fastFixture))
        let second = t.app.open(url: fixtureURL(otpFixture))
        let tokens = [UUID(), UUID()]
        for (token, session) in zip(tokens, [first, second]) {
            controller.register(window: token, sessionID: session.id) { _ in }
        }

        // Everything locked: the link waits, and the first database unlocked takes it.
        controller.openURL(try link())
        #expect(t.app.codeSetup != nil)
        #expect(controller.codeSetup(for: first.id) == nil && controller.codeSetup(for: second.id) == nil)
        first.unlockForm.password = fastPassword
        await first.unlock()
        controller.sessionStateChanged(first)
        #expect(controller.codeSetup(for: first.id) != nil)

        // It stays there when another database unlocks, and moves when it locks.
        second.unlockForm.password = otpPassword
        await second.unlock()
        controller.sessionStateChanged(second)
        #expect(controller.codeSetup(for: first.id) != nil && controller.codeSetup(for: second.id) == nil)
        first.lock()
        controller.sessionStateChanged(first)
        #expect(controller.codeSetup(for: first.id) == nil && controller.codeSetup(for: second.id) != nil)

        // With both open, a new link goes to the one in front.
        first.unlockForm.password = fastPassword
        await first.unlock()
        controller.windowDidBecomeKey(tokens[1])
        controller.windowDidBecomeKey(tokens[0])
        controller.openURL(try link())
        #expect(controller.codeSetup(for: first.id) != nil)
        t.app.endCodeSetup()
        #expect(controller.codeSetup(for: first.id) == nil)
        t.app.lockAll()
    }

    @Test func databasesStillOpenThroughTheSameDoor() {
        let t = TestApp()
        let controller = AppController(app: t.app, defaults: t.defaults)
        controller.openURL(fixtureURL(fastFixture))
        #expect(t.app.sessions.count == 1 && t.app.codeSetup == nil)
    }

    @Test func suggestionsFollowTheServiceThenTheAccount() throws {
        func score(_ title: String, _ user: String, _ url: String, _ text: String) throws -> Int? {
            CodeSetupModel.score(
                EntryRow(id: "1", title: title, userName: user, url: url), for: try request(text))
        }
        let github = "totp/GitHub:me%40example.com?secret=\(secret)&issuer=GitHub"
        #expect(try score("GitHub", "ME@example.com", "", github) == 2)
        #expect(try score("Work code", "other", "https://github.com/login", github) == 1)
        #expect(try score("Git Hub", "other", "", github) == 1)
        #expect(try score("Bank", "me@example.com", "https://bank.example", github) == nil)
        #expect(try score("", "", "", github) == nil)
        // No service named: the account is all there is.
        #expect(try score("Bank", "me@example.com", "", "totp/me%40example.com?secret=\(secret)") == 1)
        // A short name must match the title, not any part of it.
        #expect(try score("Xerox", "", "", "totp/X?secret=\(secret)&issuer=X") == nil)
        #expect(try score("X", "", "", "totp/X?secret=\(secret)&issuer=X") == 1)
    }

    @Test func aNewEntryHoldsTheCodeAndIsSelected() async throws {
        let t = TestApp()
        let (session, url) = try await openCopy(t)
        defer { removeCopy(url) }
        t.app.receiveCodeSetup(try link())
        let model = CodeSetupModel(app: t.app, request: try #require(t.app.codeSetup), session: session)
        #expect(!model.canStore)
        #expect(!model.store())
        model.choice = .newEntry
        #expect(!model.replacesCode)
        #expect(model.store())
        #expect(t.app.codeSetup == nil)

        let library = try #require(session.library)
        let row = try #require(await waitFor { library.entriesInUse.first { $0.title == "Example" } })
        #expect(row.userName == "jdoe" && row.hasOneTimeCode)
        let selected = await waitFor { library.selectedEntryID == row.id ? true : nil }
        #expect(selected == true)
        #expect(library.detail?.oneTimeCode?.count == 6)

        let editor = try #require(session.editor)
        #expect(await editor.save())
        let saved = try Vault.open(
            bytes: Data(contentsOf: url), credentials: .password(fastPassword), cancel: nil)
        let code = try saved.totp(id: row.id, at: t.clock.now)
        #expect(code?.code == library.detail?.oneTimeCode)
        // One step back removes the entry and its code together.
        try editor.undo()
        let undone = await waitFor { library.entriesInUse.contains { $0.id == row.id } ? nil : true }
        #expect(undone == true)
        session.lock()
    }

    @Test func anExistingEntryKeepsItsFieldsAndAHiddenOneIsShown() async throws {
        let t = TestApp()
        let (session, url) = try await openCopy(t)
        defer { removeCopy(url) }
        let library = try #require(session.library)
        let row = try #require(library.entriesInUse.first { $0.userName == "jdoe" })
        library.selection = .smart(.oneTimeCodes)  // a list the entry is not in
        #expect(library.visibleEntries.isEmpty)

        // The link names the entry: chosen without a click.
        let text = "totp/\(row.title.replacing(" ", with: "%20")):jdoe?secret=\(secret)"
        t.app.receiveCodeSetup(try link(text))
        let model = CodeSetupModel(app: t.app, request: try #require(t.app.codeSetup), session: session)
        #expect(model.suggested.map(\.id) == [row.id])
        #expect(model.choice == .entry(row.id))
        model.query = "nothing like it"
        #expect(model.choice == nil && model.suggested.isEmpty && model.others.isEmpty)
        model.query = ""
        model.choice = .entry(row.id)
        #expect(model.store())

        let shown = await waitFor { library.detail?.hasOneTimeCode == true ? true : nil }
        #expect(shown == true && library.selectedEntryID == row.id)
        let vault = try #require(session.editor).vault
        #expect(try vault.revealString(id: row.id, field: "Password") == "hunter2")
        #expect(try vault.entry(id: row.id).fields.first { $0.name == "otp" }?.protected == true)
        session.lock()
    }

    @Test func replacingACodeIsSaidFirst() async throws {
        let t = TestApp()
        let (session, url) = try await openCopy(t, otpFixture, password: otpPassword)
        defer { removeCopy(url) }
        let library = try #require(session.library)
        let row = try #require(library.entriesInUse.first { $0.hasOneTimeCode && $0.title.count >= 3 })
        let title = try #require(
            row.title.addingPercentEncoding(withAllowedCharacters: .alphanumerics))
        t.app.receiveCodeSetup(try link("totp/\(title)?secret=\(secret)&issuer=\(title)"))
        let model = CodeSetupModel(app: t.app, request: try #require(t.app.codeSetup), session: session)
        #expect(model.suggested.contains { $0.id == row.id })
        #expect(model.choice != .entry(row.id))  // never chosen for the user
        model.choice = .entry(row.id)
        #expect(model.replacesCode)
        #expect(model.store())
        let vault = try #require(session.editor).vault
        let fresh = try Vault.create(
            settings: NewVaultSettings(name: "x", kdf: .aesKdf(rounds: 10)),
            credentials: .password("x"), now: t.clock.now)
        let root = try fresh.info().rootGroupId
        let id = try #require(
            try fresh.apply(
                .setUpOneTimeCode(groupId: root, entryId: nil, uri: link().absoluteString), now: t.clock.now
            ).createdId)
        #expect(
            try vault.totp(id: row.id, at: t.clock.now)?.code == fresh.totp(id: id, at: t.clock.now)?.code)
        session.lock()
    }

    @Test func aLockedDatabaseRefusesAndTheLinkStays() async throws {
        let t = TestApp()
        let (session, url) = try await openCopy(t)
        defer { removeCopy(url) }
        t.app.receiveCodeSetup(try link())
        let model = CodeSetupModel(app: t.app, request: try #require(t.app.codeSetup), session: session)
        model.choice = .newEntry
        session.lock()
        #expect(!model.canStore && !model.store())
        #expect(model.databases.isEmpty)
        #expect(t.app.codeSetup != nil)
    }

    /// The real window root in an off-screen window: the sheet opens over the unlocked
    /// database, closes with the link, and a locked database shows the banner instead.
    @Test func theDatabaseWindowShowsTheSheet() async throws {
        let t = TestApp()
        let (session, url) = try await openCopy(t)
        defer { removeCopy(url) }
        let controller = AppController(app: t.app, defaults: t.defaults)
        let window = NSWindow(
            contentRect: NSRect(x: -4000, y: -4000, width: 900, height: 600),
            styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = NSHostingView(
            rootView: DatabaseWindow(controller: controller, sessionID: .constant(session.id)))
        window.orderBack(nil)
        defer { window.orderOut(nil) }
        let registered = await waitFor { controller.windowSessions == [session.id] ? true : nil }
        #expect(registered == true)
        #expect(window.attachedSheet == nil)

        controller.openURL(try link())
        let opened = await waitFor { window.attachedSheet != nil ? true : nil }
        #expect(opened == true)
        t.app.endCodeSetup()
        let closed = await waitFor { window.attachedSheet == nil ? true : nil }
        #expect(closed == true)

        session.lock()
        controller.openURL(try link())
        try await Task.sleep(for: .milliseconds(100))
        #expect(window.attachedSheet == nil && t.app.codeSetup != nil)
        try Snapshot.write(
            DatabaseWindow(controller: controller, sessionID: .constant(session.id)),
            name: "CodeSetup-window-locked", size: CGSize(width: 900, height: 600),
            mode: .hostingView)
    }

    @Test func setupSnapshots() async throws {
        let t = TestApp()
        let (session, url) = try await openCopy(t, otpFixture, password: otpPassword)
        defer { removeCopy(url) }
        let row = try #require(session.library?.entriesInUse.first { $0.hasOneTimeCode && $0.title.count >= 3 })
        let title = try #require(
            row.title.addingPercentEncoding(withAllowedCharacters: .alphanumerics))
        t.app.receiveCodeSetup(try link("totp/\(title):demo?secret=\(secret)&issuer=\(title)"))
        let model = CodeSetupModel(app: t.app, request: try #require(t.app.codeSetup), session: session)
        model.choice = .entry(row.id)
        let refused = TestApp().app
        refused.receiveCodeSetup(try link("totp/x"))
        let banners = VStack(spacing: 0) {
            CodeSetupBanner(app: t.app, unlocked: false)
            CodeSetupBanner(app: refused, unlocked: true)
            Spacer()
        }
        for (scheme, suffix) in [(ColorScheme.light, "light"), (.dark, "dark")] {
            try Snapshot.write(
                CodeSetupView(model: model) { _ in }, name: "CodeSetup-\(suffix)",
                size: CGSize(width: 460, height: 520), colorScheme: scheme, mode: .hostingView)
            try Snapshot.write(
                banners, name: "CodeSetupBanner-\(suffix)", size: CGSize(width: 640, height: 120),
                colorScheme: scheme, mode: .hostingView)
        }
        session.lock()
    }
}
