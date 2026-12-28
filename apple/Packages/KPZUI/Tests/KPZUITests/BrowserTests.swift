// Browser support (M8): the listener follows the setting, a connection is bound to the
// unlocked database, questions are never answered by default, and the views render.

#if os(macOS)
    import Darwin
    import Foundation
    import KPZCore
    import KPZPlatform
    import SwiftUI
    import Testing

    @testable import KPZUI

    private func shortSocketPath() -> String { "/tmp/kpzb-\(UUID().uuidString.prefix(8)).sock" }

    private func connect(_ path: String) -> Int32? {
        let fd = socket(AF_UNIX, SOCK_STREAM, 0)
        var address = sockaddr_un()
        address.sun_family = sa_family_t(AF_UNIX)
        let bytes = Array(path.utf8)
        withUnsafeMutableBytes(of: &address.sun_path) { raw in
            for (i, b) in bytes.enumerated() { raw[i] = b }
            raw[bytes.count] = 0
        }
        let result = withUnsafePointer(to: &address) { pointer in
            pointer.withMemoryRebound(to: sockaddr.self, capacity: 1) {
                Darwin.connect(fd, $0, socklen_t(MemoryLayout<sockaddr_un>.size))
            }
        }
        if result != 0 {
            close(fd)
            return nil
        }
        var noSigPipe: Int32 = 1
        setsockopt(fd, SOL_SOCKET, SO_NOSIGPIPE, &noSigPipe, socklen_t(MemoryLayout<Int32>.size))
        var timeout = timeval(tv_sec: 5, tv_usec: 0)
        setsockopt(fd, SOL_SOCKET, SO_RCVTIMEO, &timeout, socklen_t(MemoryLayout<timeval>.size))
        return fd
    }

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
        let client = try #require(await off { connect(path) })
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

    @MainActor
    @Test func promptAndBrowserSettingsSnapshots() throws {
        let app = TestApp().app
        let sessionID = UUID()
        let pairing = BrowserPrompt(sessionID: sessionID, kind: .pairing(fingerprint: "9f3a 71c2 04bb e8d1 5a66 c0de 2b97 ff30"))
        let consent = BrowserPrompt(
            sessionID: sessionID, kind: .consent(.fill, site: "https://example.test", association: "Demo browser"))
        for (scheme, suffix) in [(ColorScheme.light, "light"), (.dark, "dark")] {
            _ = try Snapshot.write(
                BrowserPromptSheet(bridge: app.browser, prompt: pairing), name: "BrowserPairing-\(suffix)",
                size: CGSize(width: 420, height: 260), colorScheme: scheme, mode: .hostingView)
            _ = try Snapshot.write(
                BrowserPromptSheet(bridge: app.browser, prompt: consent), name: "BrowserConsent-\(suffix)",
                size: CGSize(width: 420, height: 200), colorScheme: scheme, mode: .hostingView)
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
        let client = try #require(await off { connect(path) })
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
            _ = try #require(await waitFor { bridge.prompts.count == count ? true : nil })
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
