// Browser support (M8): the listener follows the setting, a connection is bound to the
// unlocked database, questions are never answered by default, and the views render.

#if os(macOS)
    import AppKit
    import Darwin
    import Foundation
    import KPZCore
    import KPZPlatform
    import SwiftUI
    import Testing

    @testable import KPZUI

    @MainActor
    @Test func browserSupportIsOffByDefaultAndNeedsAnAppGroup() {
        let t = TestApp()
        #expect(!t.app.settings.browserSupportEnabled)
        t.app.browser.refresh()
        #expect(t.app.browser.status == .off)
        // Turning it on in a build without an app group says why, and opens nothing.
        t.app.settings.browserSupportEnabled = true
        #expect(t.app.browser.status == .unavailable(.noSharedContainer))
        t.app.settings.browserSupportEnabled = false
        #expect(t.app.browser.status == .off)
    }

    @MainActor
    @Test func listenerFollowsTheSettingAndIsOwnerOnly() throws {
        let t = TestApp()
        let path = shortSocketPath()
        t.app.browser.socketPathOverride = path
        t.app.browser.peerVerifierOverride = { _ in true }
        t.app.settings.browserSupportEnabled = true
        #expect(t.app.browser.status == .listening)
        let mode = try FileManager.default.attributesOfItem(atPath: path)[.posixPermissions] as? NSNumber
        #expect(mode?.intValue == 0o600)
        t.app.settings.browserSupportEnabled = false
        #expect(t.app.browser.status == .off)
        #expect(!FileManager.default.fileExists(atPath: path))
    }

    @MainActor
    @Test func aConnectionOutlivesALockAndFindsTheDatabaseThatIsOpen() async throws {
        let t = TestApp()
        let path = shortSocketPath()
        t.app.browser.socketPathOverride = path
        t.app.browser.peerVerifierOverride = { _ in true }
        t.app.settings.browserSupportEnabled = true
        defer { t.app.settings.browserSupportEnabled = false }

        // One connection all the way. A broken request tells the two states apart: "database
        // not opened" (1) comes from a closed gate, anything else from the protocol.
        let client = try #require(await off { connectBrowser(path) })
        defer { close(client) }
        // What the app says without being asked is kept apart from the replies.
        var told: [String] = []
        func next() async throws -> [String: Any] {
            let frame = try #require(await off { BrowserSocketServer.readFrame(client, timeout: 20) })
            return try #require(JSONSerialization.jsonObject(with: frame) as? [String: Any])
        }
        func ask(_ body: String) async throws -> [String: Any] {
            _ = await off { BrowserSocketServer.writeFrame(client, Data(body.utf8)) }
            while true {
                let reply = try await next()
                guard let action = reply["action"] as? String, action.hasPrefix("database-") else { return reply }
                told.append(action)
            }
        }
        func hear() async throws -> String? {
            told.isEmpty ? try await next()["action"] as? String : told.removeFirst()
        }
        // Nothing unlocked: the protocol answers all the same, so the extension can say why.
        #expect(try await ask("not json")["errorCode"] != nil)
        #expect(t.app.browser.targetSession() == nil)

        let session = await t.unlocked()
        #expect(try await ask("not json")["errorCode"] as? Int != 1)
        let gate = try #require(session.editor?.browserGate)
        #expect(try await hear() == "database-unlocked")

        session.lock()
        #expect(try await hear() == "database-locked")
        #expect(!gate.open)
        #expect(try await ask("not json")["errorCode"] as? Int != 1)

        // The next database that opens answers on the same connection.
        let second = await t.unlocked()
        #expect(second.editor?.browserGate !== gate)
        #expect(try await hear() == "database-unlocked")
        #expect(try await ask("not json")["errorCode"] as? Int != 1)
        withExtendedLifetime(session) {}
    }

    @MainActor
    @Test func questionsWaitForTheUserAndAnythingElseIsARefusal() async throws {
        let t = TestApp()
        let path = shortSocketPath()
        t.app.browser.socketPathOverride = path
        t.app.browser.peerVerifierOverride = { _ in true }
        t.app.settings.browserSupportEnabled = true
        defer { t.app.settings.browserSupportEnabled = false }
        let bridge = t.app.browser
        let sessionID = UUID()

        // Allowed once by the user.
        let first = onThread {
            bridge.ask(sessionID, .consent(.fill, site: "https://example.test", association: "laptop"))
        }
        let prompt = try #require(await waitFor { bridge.prompt(for: sessionID) })
        #expect(prompt.kind == .consent(.fill, site: "https://example.test", association: "laptop"))
        bridge.answer(prompt, allow: true)
        #expect(await first.value == .allowed(name: ""))
        #expect(bridge.prompts.isEmpty)

        // Allowed for the site until the lock.
        let lasting = onThread {
            bridge.ask(sessionID, .consent(.fill, site: "https://example.test", association: "laptop"))
        }
        let lastingPrompt = try #require(await waitFor { bridge.prompt(for: sessionID) })
        bridge.answer(lastingPrompt, allow: true, untilLocked: true)
        #expect(await lasting.value == .allowedUntilLocked)

        // A pairing carries the name the user typed.
        let pairing = onThread { bridge.ask(sessionID, .pairing(fingerprint: "ab12 cd34")) }
        let pairPrompt = try #require(await waitFor { bridge.prompt(for: sessionID) })
        bridge.answer(pairPrompt, allow: true, name: "Work laptop")
        #expect(await pairing.value == .allowed(name: "Work laptop"))

        // Turning the support off refuses what is waiting.
        let waiting = onThread {
            bridge.ask(sessionID, .consent(.save, site: "https://example.test", association: "laptop"))
        }
        _ = try #require(await waitFor { bridge.prompt(for: sessionID) })
        t.app.settings.browserSupportEnabled = false
        #expect(await waiting.value == .denied)
        #expect(bridge.prompts.isEmpty)
    }

    @MainActor
    @Test func noAnswerWithinTheTimeoutIsARefusal() async throws {
        let t = TestApp()
        t.app.browser.socketPathOverride = shortSocketPath()
        t.app.settings.browserSupportEnabled = true
        defer { t.app.settings.browserSupportEnabled = false }
        let bridge = t.app.browser
        bridge.promptTimeout = 0.2
        let answer = await onThread {
            bridge.ask(UUID(), .consent(.totp, site: "", association: "laptop"))
        }.value
        #expect(answer == .denied)
        #expect(await waitFor { bridge.prompts.isEmpty ? true : nil } == true)
    }

    @MainActor
    @Test func pairingsOfTheOpenDatabaseAreListed() async throws {
        let t = TestApp()
        let bridge = t.app.browser
        bridge.refreshAssociations()
        #expect(bridge.targetName == nil)
        #expect(bridge.associations.isEmpty)
        let session = await t.unlocked()
        bridge.refreshAssociations()
        #expect(bridge.targetName == session.displayName)
        #expect(bridge.associations.isEmpty)
        bridge.revoke("nobody")  // nothing there: no change, no crash
        #expect(session.editor?.hasUnsavedChanges == false)
    }

    /// Two unlocked copies of a database, each paired with a browser under the name "Chrome".
    @MainActor
    private func twoPaired(_ t: TestApp, in folder: URL) async throws -> (DatabaseSession, DatabaseSession) {
        let path = shortSocketPath()
        let bridge = t.app.browser
        bridge.socketPathOverride = path
        bridge.peerVerifierOverride = { _ in true }
        t.app.settings.autoSave = false
        t.app.settings.browserSupportEnabled = true
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        var sessions: [DatabaseSession] = []
        for name in ["A", "B"] {
            let url = folder.appending(path: "\(name).kdbx")
            try FileManager.default.copyItem(at: fixtureURL(fastFixture), to: url)
            let session = t.app.open(url: url)
            session.unlockForm.password = fastPassword
            await session.unlock()
            bridge.noteActive(session.id)
            let client = try await BrowserTestClient(path: path)
            defer { client.disconnect() }
            _ = try await client.exchangeKeys()
            let pairing = Task { try await client.send(.associate) }
            let prompt = try #require(await waitFor { bridge.prompt(for: session.id) })
            bridge.answer(prompt, allow: true, name: "Chrome")
            #expect(try await pairing.value.errorCode == nil)
            #expect(try session.browserVault?.browserAssociations() == ["Chrome"])
            sessions.append(session)
        }
        return (sessions[0], sessions[1])
    }

    @MainActor
    @Test func revokeRemovesThePairingOfTheDatabaseThatIsListed() async throws {
        let t = TestApp()
        let folder = FileManager.default.temporaryDirectory.appending(path: "KPZUIRevoke-\(UUID().uuidString)")
        defer {
            t.app.settings.browserSupportEnabled = false
            try? FileManager.default.removeItem(at: folder)
        }
        let (a, b) = try await twoPaired(t, in: folder)
        let bridge = t.app.browser

        // Another database comes to the front after the list was read.
        bridge.noteActive(a.id)
        bridge.refreshAssociations()
        #expect(bridge.targetName == a.displayName)
        bridge.noteActive(b.id)
        bridge.revoke("Chrome")
        #expect(try a.browserVault?.browserAssociations() == [])
        #expect(try b.browserVault?.browserAssociations() == ["Chrome"])
        #expect(bridge.targetName == b.displayName)

        // The listed database locks: the click must not fall through to the other one.
        bridge.noteActive(a.id)
        bridge.refreshAssociations()
        a.lock()
        bridge.revoke("Chrome")
        #expect(try b.browserVault?.browserAssociations() == ["Chrome"])
        #expect(bridge.targetName == b.displayName)
        b.lock()
    }

    @MainActor
    @Test func theOpenSettingsFollowTheDatabaseInFront() async throws {
        let t = TestApp()
        t.app.settings.autoSave = false
        let first = await t.unlocked()
        let second = await t.unlocked(otpFixture, password: otpPassword)
        #expect(first.displayName != second.displayName)
        let bridge = t.app.browser
        bridge.noteActive(first.id)
        // In a real window that stays off screen: changes reach only a view that is shown.
        let window = NSWindow(
            contentRect: NSRect(x: -6000, y: -4000, width: 480, height: 580),
            styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentViewController = NSHostingController(
            rootView: BrowserSettings(settings: t.app.settings, bridge: bridge))
        window.orderBack(nil)
        defer { window.orderOut(nil) }
        #expect(await waitFor { bridge.targetName == first.displayName ? true : nil } == true)
        bridge.noteActive(second.id)
        #expect(await waitFor { bridge.targetName == second.displayName ? true : nil } == true)
        second.lock()
        #expect(await waitFor { bridge.targetName == first.displayName ? true : nil } == true)
        first.lock()
        #expect(await waitFor { bridge.targetName == nil ? true : nil } == true)
    }

    private func passkeyRequest(creating: Bool = false, timeout: UInt32 = 120_000) -> BrowserPasskeyRequest {
        BrowserPasskeyRequest(
            createFor: creating ? "Personal" : nil,
            origin: "https://login.example.test", rpId: "example.test", association: "Demo browser",
            accounts: creating ? ["New entry in “Browser Passwords”", "Example · Personal"] : ["Personal", "Work"],
            suggestedIndex: creating ? 1 : nil, verification: .required, timeoutMs: timeout)
    }

    @MainActor
    @Test func browserPasskeyChoiceIsVerifiedOnceAndExpiresWithTheRequest() async throws {
        let t = TestApp()
        let bridge = t.app.browser
        bridge.socketPathOverride = shortSocketPath()
        t.app.settings.browserSupportEnabled = true
        defer { t.app.settings.browserSupportEnabled = false }
        let client = BrowserClient(process: "Test browser", gate: BrowserGate())
        let session = UUID()
        let request = passkeyRequest()
        let answer = onThread { bridge.ask(session, .passkey(request), client: client) }
        let prompt = try #require(await waitFor { bridge.prompt(for: session) })
        #expect(prompt.kind == .passkey(request))
        bridge.approvePasskey(prompt, account: -1, verified: true)
        bridge.approvePasskey(prompt, account: 2, verified: true)
        bridge.approvePasskey(prompt, account: 1, verified: false)
        #expect(bridge.prompt(for: session)?.id == prompt.id)
        bridge.approvePasskey(prompt, account: 1, verified: true)
        #expect(await answer.value == .passkey(BrowserPasskeyChoice(index: 1, verified: true)))

        let registration = passkeyRequest(creating: true)
        let create = onThread { bridge.ask(session, .passkey(registration), client: client) }
        let confirmation = try #require(await waitFor { bridge.prompt(for: session) })
        #expect(confirmation.kind == .passkey(registration))
        bridge.approvePasskey(confirmation, account: 2, verified: true)
        bridge.approvePasskey(confirmation, account: 0, verified: false)
        #expect(bridge.prompt(for: session)?.id == confirmation.id)
        bridge.approvePasskey(confirmation, account: 1, verified: true)
        #expect(await create.value == .passkey(BrowserPasskeyChoice(index: 1, verified: true)))

        let short = passkeyRequest(timeout: 100)
        let expired = onThread { bridge.ask(session, .passkey(short), client: client) }
        bridge.approvePasskey(prompt, account: 1, verified: true)
        #expect(await expired.value == .denied)
        let next = onThread { bridge.ask(session, .passkey(request), client: client) }
        let waiting = try #require(await waitFor { bridge.prompt(for: session) })
        client.gate.close()
        bridge.approvePasskey(waiting, account: 0, verified: true)
        #expect(await next.value == .denied)
    }

    /// Exercise the editor and bridge independently of the encrypted protocol tests in Rust.
    private final class TestRegistration: BrowserPasskeySaveProtocol {
        func remainingMs() -> UInt32 { 30_000 }
        func discardUnwritten(vault: Vault) -> UInt64? { try? vault.undo() }
        func applyTo(vault: Vault) throws {
            let group = try vault.info().rootGroupId
            _ = try vault.apply(
                .createPasskey(groupId: group, entryId: nil, rpId: "example.test", userName: "Demo",
                    userHandle: Data([1, 2, 3])), now: Date())
        }
    }

    @MainActor
    @Test func browserRegistrationWaitsForDiskWithAutoSaveOff() async throws {
        let t = TestApp()
        let dir = FileManager.default.temporaryDirectory.appending(path: "KPZRegister-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: dir) }
        let file = dir.appending(path: "db.kdbx")
        try FileManager.default.copyItem(at: fixtureURL(fastFixture), to: file)
        let backups = BackupStore(root: dir.appending(path: "Backups"))
        t.app.services.backupStore = { backups }
        t.app.settings.autoSave = false
        let bridge = t.app.browser
        bridge.socketPathOverride = shortSocketPath()
        t.app.settings.browserSupportEnabled = true
        defer { t.app.settings.browserSupportEnabled = false }
        let session = t.app.open(url: file)
        session.unlockForm.password = fastPassword
        await session.unlock()
        defer { session.lock() }
        let editor = try #require(session.editor)
        let client = BrowserClient(process: "Test browser", gate: editor.browserGate)
        let id = session.id
        func register(_ client: BrowserClient) async -> Vault? {
            await onThread { bridge.savePasskey(TestRegistration(), sessionID: id, client: client) }.value
        }
        let other = BrowserClient(process: "Other", gate: BrowserGate())
        #expect(await register(other) == nil)
        #expect(!editor.hasUnsavedChanges)
        t.app.settings.backupCount = 3
        t.app.services.backupStore = { nil }
        #expect(await register(client) == nil)
        #expect(!editor.hasUnsavedChanges)
        #expect(try editor.vault.passkeys(rpId: "example.test").isEmpty)
        t.app.services.backupStore = { backups }
        #expect(await register(client) === editor.vault)
        #expect(!editor.hasUnsavedChanges)
        let reopened = try Vault.open(bytes: Data(contentsOf: file), credentials: .password(fastPassword))
        let keys = try reopened.passkeys(rpId: "example.test")
        #expect(keys.count == 1)
        #expect(try editor.vault.passkeys(rpId: "example.test") == keys)
        t.files.grantReadOnly(file)
        #expect(!editor.canSaveBrowserPasskey())
        #expect(editor.lastFailure == .noWriteAccess)
        #expect(await register(client) == nil)
        #expect(try editor.vault.passkeys(rpId: "example.test") == keys)
        client.drop()
        #expect(await register(client) == nil)
    }

    @MainActor
    @Test func promptAndBrowserSettingsSnapshots() throws {
        let app = TestApp().app
        let sessionID = UUID()
        let pairing = BrowserPrompt(sessionID: sessionID, kind: .pairing(fingerprint: "9f3a 71c2 04bb e8d1 5a66 c0de 2b97 ff30"))
        let consent = BrowserPrompt(
            sessionID: sessionID, kind: .consent(.fill, site: "https://example.test", association: "Demo browser"))
        let passkey = BrowserPrompt(
            sessionID: sessionID, kind: .passkey(passkeyRequest()), process: "Test browser")
        let registration = BrowserPrompt(
            sessionID: sessionID, kind: .passkey(passkeyRequest(creating: true)), process: "Test browser")
        for (scheme, suffix) in [(ColorScheme.light, "light"), (.dark, "dark")] {
            _ = try Snapshot.write(
                BrowserPromptSheet(bridge: app.browser, prompt: registration), name: "BrowserCreatePasskey-\(suffix)",
                size: CGSize(width: 420, height: 358), colorScheme: scheme, mode: .hostingView)
            _ = try Snapshot.write(
                BrowserPromptSheet(bridge: app.browser, prompt: pairing), name: "BrowserPairing-\(suffix)",
                size: CGSize(width: 420, height: 260), colorScheme: scheme, mode: .hostingView)
            _ = try Snapshot.write(
                BrowserPromptSheet(bridge: app.browser, prompt: consent), name: "BrowserConsent-\(suffix)",
                size: CGSize(width: 420, height: 200), colorScheme: scheme, mode: .hostingView)
            _ = try Snapshot.write(
                BrowserPromptSheet(bridge: app.browser, prompt: passkey), name: "BrowserPasskey-\(suffix)",
                size: CGSize(width: 420, height: 312), colorScheme: scheme, mode: .hostingView)
            _ = try Snapshot.write(
                BrowserSettings(settings: app.settings, bridge: app.browser), name: "SettingsBrowser-\(suffix)",
                size: CGSize(width: 480, height: 580), colorScheme: scheme, mode: .hostingView)
        }
    }

    @MainActor
    @Test func aPeerThatIsNotTheBundledProxyIsClosedBeforeAnyHandler() async throws {
        let t = TestApp()
        let path = shortSocketPath()
        t.app.browser.socketPathOverride = path
        // No override: the real check runs, and this test process is not the bundled proxy.
        t.app.settings.browserSupportEnabled = true
        defer { t.app.settings.browserSupportEnabled = false }
        let session = await t.unlocked()
        let client = try #require(await off { connectBrowser(path) })
        let reply = await off {
            defer { close(client) }
            _ = BrowserSocketServer.writeFrame(client, Data("not json".utf8))
            return BrowserSocketServer.readFrame(client)
        }
        #expect(reply == nil)
        withExtendedLifetime(session) {}
    }

    @MainActor
    @Test func aPromptNamesWhoIsAskingAndTheSafeButtonStaysTheDefault() async throws {
        let t = TestApp()
        t.app.browser.socketPathOverride = shortSocketPath()
        t.app.settings.browserSupportEnabled = true
        defer { t.app.settings.browserSupportEnabled = false }
        let bridge = t.app.browser
        let client = BrowserClient(process: "Some Browser", gate: BrowserGate())
        let sessionID = UUID()
        let asking = onThread {
            bridge.ask(sessionID, .consent(.fill, site: "https://example.test", association: "x"), client: client)
        }
        let prompt = try #require(await waitFor { bridge.prompt(for: sessionID) })
        #expect(prompt.process == "Some Browser")
        bridge.answer(prompt, allow: false)
        #expect(await asking.value == .denied)
        // Without a known peer the prompt says so.
        let unknown = BrowserPrompt(sessionID: sessionID, kind: .pairing(fingerprint: "aa"))
        #expect(unknown.process == BrowserPeer.unknownName)
    }

    @MainActor
    @Test func oneOpenQuestionPerConnectionAndAFewOverall() async throws {
        let t = TestApp()
        t.app.browser.socketPathOverride = shortSocketPath()
        t.app.settings.browserSupportEnabled = true
        defer { t.app.settings.browserSupportEnabled = false }
        let bridge = t.app.browser
        var attention = 0
        bridge.onNeedsAttention = { attention += 1 }
        let sessionID = UUID()
        let site = BrowserPrompt.Kind.consent(.fill, site: "https://example.test", association: "x")

        // A connection that asks again while its question is open is dropped, both refused.
        let greedy = BrowserClient(process: "A", gate: BrowserGate())
        let first = onThread { bridge.ask(sessionID, site, client: greedy) }
        _ = try #require(await waitFor { bridge.prompt(for: sessionID) })
        let second = onThread { bridge.ask(sessionID, site, client: greedy) }
        #expect(await second.value == .denied)
        #expect(await first.value == .denied)
        #expect(greedy.dropped)
        #expect(bridge.prompts.isEmpty)

        // Four connections may each have one question open; the fifth is refused at once.
        attention = 0
        var open: [Task<BrowserAnswer, Never>] = []
        for _ in 0..<BrowserBridge.maxOpenPrompts {
            let c = BrowserClient(process: "B", gate: BrowserGate())
            open.append(onThread { bridge.ask(sessionID, site, client: c) })
            let count = open.count
            try #require(await waitFor { bridge.prompts.count == count ? true : nil } == true)
        }
        let extra = BrowserClient(process: "C", gate: BrowserGate())
        let refused = onThread { bridge.ask(sessionID, site, client: extra) }
        #expect(await refused.value == .denied)
        #expect(bridge.prompts.count == BrowserBridge.maxOpenPrompts)
        #expect(attention == 1)  // the app came forward once, not once per question
        t.app.settings.browserSupportEnabled = false
        for task in open { #expect(await task.value == .denied) }
    }

    /// Runs blocking socket code off the main actor.
    private func off<T: Sendable>(_ body: @escaping @Sendable () -> T) async -> T {
        await onThread { body() }.value
    }
#endif
