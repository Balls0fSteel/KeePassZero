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
        t.app.settings.browserSupportEnabled = true
        #expect(t.app.browser.status == .listening)
        let mode = try FileManager.default.attributesOfItem(atPath: path)[.posixPermissions] as? NSNumber
        #expect(mode?.intValue == 0o600)
        t.app.settings.browserSupportEnabled = false
        #expect(t.app.browser.status == .off)
        #expect(!FileManager.default.fileExists(atPath: path))
    }

    @MainActor
    @Test func aConnectionIsBoundToTheUnlockedDatabaseAndRefusedWhenLocked() async throws {
        let t = TestApp()
        let path = shortSocketPath()
        t.app.browser.socketPathOverride = path
        t.app.settings.browserSupportEnabled = true
        defer { t.app.settings.browserSupportEnabled = false }

        // Nothing unlocked: the connection is closed without an answer.
        let refused = try #require(await off { connect(path) })
        let none = await off {
            _ = BrowserSocketServer.writeFrame(refused, Data("{}".utf8))
            defer { close(refused) }
            return BrowserSocketServer.readFrame(refused)
        }
        #expect(none == nil)

        let session = await t.unlocked()
        let client = try #require(await off { connect(path) })
        let reply = await off {
            defer { close(client) }
            _ = BrowserSocketServer.writeFrame(client, Data("not json".utf8))
            return BrowserSocketServer.readFrame(client)
        }
        // An error reply of the protocol, not silence.
        let body = try #require(reply)
        let object = try #require(JSONSerialization.jsonObject(with: body) as? [String: Any])
        #expect(object["errorCode"] != nil)
        withExtendedLifetime(session) {}
    }

    @MainActor
    @Test func questionsWaitForTheUserAndAnythingElseIsARefusal() async throws {
        let t = TestApp()
        let path = shortSocketPath()
        t.app.browser.socketPathOverride = path
        t.app.settings.browserSupportEnabled = true
        defer { t.app.settings.browserSupportEnabled = false }
        let bridge = t.app.browser
        let sessionID = UUID()

        // Allowed once by the user.
        let first = Task.detached {
            bridge.ask(sessionID, .consent(.fill, site: "https://example.test", association: "laptop"))
        }
        let prompt = try #require(await waitFor { bridge.prompt(for: sessionID) })
        #expect(prompt.kind == .consent(.fill, site: "https://example.test", association: "laptop"))
        bridge.answer(prompt, allow: true)
        #expect(await first.value == .allowed(name: ""))
        #expect(bridge.prompts.isEmpty)

        // A pairing carries the name the user typed.
        let pairing = Task.detached { bridge.ask(sessionID, .pairing(fingerprint: "ab12 cd34")) }
        let pairPrompt = try #require(await waitFor { bridge.prompt(for: sessionID) })
        bridge.answer(pairPrompt, allow: true, name: "Work laptop")
        #expect(await pairing.value == .allowed(name: "Work laptop"))

        // Turning the support off refuses what is waiting.
        let waiting = Task.detached {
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
        let answer = await Task.detached {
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

    /// Runs blocking socket code off the main actor.
    private func off<T: Sendable>(_ body: @escaping @Sendable () -> T) async -> T {
        await Task.detached { body() }.value
    }
#endif
