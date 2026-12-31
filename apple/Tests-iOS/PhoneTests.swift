import KPZPlatform
import KPZUI
import XCTest
@testable import VaultBadger

@MainActor
final class PhoneTests: XCTestCase {
    private let fast = "k40_aeskdf10_aes_pw"
    private func fixture(_ name: String, _ ext: String = "kdbx") throws -> URL {
        try XCTUnwrap(Bundle(for: PhoneTests.self).url(forResource: name, withExtension: ext))
    }

    private func exercise(_ test: (PhoneModel, SharedContainer, InMemoryQuickUnlockStore) async throws -> Void) async throws {
        let suite = "PhoneTests." + UUID().uuidString
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        let folder = FileManager.default.temporaryDirectory.appending(path: suite)
        defer {
            defaults.removePersistentDomain(forName: suite)
            try? FileManager.default.removeItem(at: folder)
        }
        let container = SharedContainer(groupIdentifier: suite, defaults: defaults, directory: folder)
        let store = InMemoryQuickUnlockStore()
        try await test(PhoneModel(container: container, quick: store), container, store)
    }

    func testEmbeddedExtensionAndUsageDescriptions() throws {
        let app = Bundle.main
        let plugins = try XCTUnwrap(app.builtInPlugInsURL)
        let provider = try XCTUnwrap(Bundle(url: plugins.appending(path: "VaultBadgerAutoFill.appex")))
        XCTAssertEqual(app.infoDictionary?["CFBundleDisplayName"] as? String, "VaultBadger")
        XCTAssertEqual(provider.infoDictionary?["CFBundleDisplayName"] as? String, "VaultBadger AutoFill")
        XCTAssertNil(provider.infoDictionary?["KPZAppGroup"])
        XCTAssertNil(app.infoDictionary?["KPZAppGroup"])
        for bundle in [app, provider] {
            XCTAssertNotNil(bundle.infoDictionary?["NSFaceIDUsageDescription"])
        }
        // Lists the app under "Set Up Codes In" in the system settings.
        let types = app.infoDictionary?["CFBundleURLTypes"] as? [[String: Any]]
        XCTAssertEqual(types?.first?["CFBundleURLSchemes"] as? [String], [AppModel.codeSetupScheme])
        let info = provider.infoDictionary?["NSExtension"] as? [String: Any]
        XCTAssertEqual(info?["NSExtensionPointIdentifier"] as? String,
                       "com.apple.authentication-services-credential-provider-ui")
        // iOS offers the extension for passkeys, also for a scanned code of another device.
        let attributes = info?["NSExtensionAttributes"] as? [String: Any]
        let capabilities = attributes?["ASCredentialProviderExtensionCapabilities"] as? [String: Any]
        XCTAssertEqual(capabilities?["ProvidesPasskeys"] as? Bool, true)
        XCTAssertEqual(capabilities?["SupportsSavePasswordCredentials"] as? Bool, true)
        XCTAssertNotNil(app.infoDictionary?["NSCameraUsageDescription"])
    }

    func testLicencesAndPrivacyManifestsAreInTheApp() throws {
        for section in LicenceTexts.load(resources: Bundle.main.resourceURL) {
            XCTAssertGreaterThan(section.text.count, 1000, section.title)
        }
        let plugins = try XCTUnwrap(Bundle.main.builtInPlugInsURL)
        let provider = try XCTUnwrap(Bundle(url: plugins.appending(path: "VaultBadgerAutoFill.appex")))
        // Apple wants one beside each program that uses the functions it lists.
        for bundle in [Bundle.main, provider] {
            let url = bundle.bundleURL.appending(path: "PrivacyInfo.xcprivacy")
            let manifest = try XCTUnwrap(
                PropertyListSerialization.propertyList(from: Data(contentsOf: url), format: nil) as? [String: Any])
            XCTAssertEqual(manifest["NSPrivacyTracking"] as? Bool, false)
            XCTAssertEqual((manifest["NSPrivacyCollectedDataTypes"] as? [Any])?.count, 0)
            let uses = try XCTUnwrap(manifest["NSPrivacyAccessedAPITypes"] as? [[String: Any]])
            XCTAssertEqual(Set(uses.compactMap { $0["NSPrivacyAccessedAPIType"] as? String }),
                           ["NSPrivacyAccessedAPICategoryUserDefaults", "NSPrivacyAccessedAPICategoryFileTimestamp"])
        }
    }

    func testFilesReopenLockAndQuickUnlock() async throws {
        try await exercise { phone, container, store in
            let url = try fixture(fast)
            let original = try Data(contentsOf: url)
            phone.open(url)
            let session = try XCTUnwrap(phone.current)
            XCTAssertNotNil(phone.app.recents.items.first?.shared)
            await session.unlock(password: "incorrect", keyFile: nil)
            XCTAssertNil(session.library)
            await session.unlock(password: "demopass", keyFile: nil)
            let library = try XCTUnwrap(session.library)
            let entry = try XCTUnwrap(library.visibleEntries.first)
            library.selection = .group(entry.groupID)
            library.selectedEntryID = entry.id
            XCTAssertTrue(session.setQuickUnlockEnabled(true))
            phone.lock()
            XCTAssertNil(session.library)
            XCTAssertTrue(library.visibleEntries.isEmpty)
            phone.close()
            let next = PhoneModel(container: container, quick: store)
            let recent = try XCTUnwrap(next.app.recents.items.first)
            next.open(recent)
            let reopened = try XCTUnwrap(next.current)
            XCTAssertEqual(reopened.state, .locked)
            await reopened.quickUnlock()
            XCTAssertEqual(reopened.library?.selection, .group(entry.groupID))
            XCTAssertTrue(reopened.library?.selectedEntryID == entry.id)
            next.close()
            next.forget(recent)
            XCTAssertTrue(next.app.recents.items.isEmpty)
            XCTAssertNil(try store.storedDate(for: recent.id))
            XCTAssertTrue(try Data(contentsOf: url) == original)
        }
    }

    func testIdleLockAndClipboardFollowTheSettings() async throws {
        try await exercise { phone, container, _ in
            let settings = phone.app.settings
            XCTAssertEqual(settings.idleLockMinutes, 5)
            XCTAssertEqual(settings.clipboardSeconds, 30)
            XCTAssertFalse(phone.shouldLock(idle: .seconds(299)))
            XCTAssertTrue(phone.shouldLock(idle: .seconds(300)))
            settings.idleLockMinutes = 1
            XCTAssertTrue(phone.shouldLock(idle: .seconds(60)))
            settings.idleLockMinutes = 0
            XCTAssertFalse(phone.shouldLock(idle: .seconds(100_000)))
            XCTAssertEqual(AppSettings(defaults: container.defaults).idleLockMinutes, 0)

            // Without a time the copy stays until the next lock.
            settings.clipboardSeconds = 0
            phone.open(try fixture(fast))
            let session = try XCTUnwrap(phone.current)
            await session.unlock(password: "demopass", keyFile: nil)
            let library = try XCTUnwrap(session.library)
            library.selectedEntryID = library.visibleEntries.first?.id
            library.detail?.copyPassword()
            XCTAssertTrue(UIPasteboard.general.numberOfItems == 1)
            phone.lock()
            XCTAssertNil(session.library)
            XCTAssertTrue(UIPasteboard.general.numberOfItems == 0)
        }
    }

    func testKeyFileAndSwitch() async throws {
        try await exercise { phone, _, _ in
            phone.open(try fixture("keyfile_xmlv2_a", "keyx"))
            XCTAssertTrue(phone.badFile)
            XCTAssertNil(phone.current)
            phone.open(try fixture("k40_argon2d_aes_pw_keyfile_xmlv2"))
            let first = try XCTUnwrap(phone.current)
            first.unlockForm.rememberKeyFile = true
            await first.unlock(password: "demopass", keyFile: try fixture("keyfile_xmlv2_a", "keyx"))
            XCTAssertNotNil(first.library)
            XCTAssertNotNil(phone.app.recents.items.first?.sharedKeyFile)
            phone.open(try fixture(fast))
            XCTAssertNil(first.library)
            XCTAssertEqual(phone.current?.state, .locked)
            phone.close()
        }
    }

    func testBiometricsUnavailableAndAutoFillCancellation() async throws {
        try await exercise { phone, container, store in
            phone.open(try fixture(fast))
            let session = try XCTUnwrap(phone.current)
            await session.unlock(password: "demopass", keyFile: nil)
            XCTAssertTrue(session.setQuickUnlockEnabled(true))
            phone.lock()
            store.setAvailable(false)
            session.refreshQuickUnlockButton()
            XCTAssertFalse(session.unlockForm.canQuickUnlock)
            await session.quickUnlock()
            XCTAssertNil(session.library)
            await session.unlock(password: "demopass", keyFile: nil)
            XCTAssertNotNil(session.library)
            phone.close()

            let provider = AutoFillModel(container: container, quickUnlock: store)
            provider.begin(mode: .password, services: [])
            provider.onComplete = { _ in XCTFail("Cancelled request delivered a credential") }
            provider.unlockForm.password = "incorrect"
            await provider.unlock()
            XCTAssertFalse(provider.isUnlocked)
            provider.unlockForm.password = "demopass"
            await provider.unlock()
            XCTAssertTrue(provider.isUnlocked)
            provider.cancel()
            XCTAssertFalse(provider.isUnlocked)
            XCTAssertFalse(provider.chooseFirst())
        }
    }

    func testMissingFileAndDisabledRecents() async throws {
        try await exercise { phone, container, store in
            let local = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString + ".kdbx")
            try FileManager.default.copyItem(at: fixture(fast), to: local)
            defer { try? FileManager.default.removeItem(at: local) }
            phone.open(local)
            let recent = try XCTUnwrap(phone.app.recents.items.first)
            phone.close()
            try FileManager.default.removeItem(at: local)
            phone.open(recent)
            let session = try XCTUnwrap(phone.current)
            await session.unlock(password: "demopass", keyFile: nil)
            XCTAssertNil(session.library)
            XCTAssertNotNil(session.unlockForm.errorMessage)
            phone.close()
            phone.setRemembered(false)
            phone.open(try fixture(fast))
            XCTAssertTrue(phone.app.recents.items.isEmpty)
            let provider = AutoFillModel(container: container, quickUnlock: store)
            provider.begin(mode: .password, services: [])
            XCTAssertTrue(provider.choosableDatabases.isEmpty)
            XCTAssertTrue(provider.recentListOff)
        }
    }

    func testPhoneLockCoversInvalidDraftAndStopsFileSwitch() async throws {
        try await exercise { phone, _, _ in
            phone.open(try fixture(fast))
            let session = try XCTUnwrap(phone.current)
            await session.unlock(password: "demopass", keyFile: nil)
            let editor = try XCTUnwrap(session.editor)
            let root = try XCTUnwrap(session.library?.groups.first?.id)
            let draft = EntryEditorModel(editor: editor, newIn: root)
            phone.draft = draft
            draft.addField()
            phone.open(try fixture("gen_k41_chacha20_argon2id_pw_otp_refs"))
            XCTAssertTrue(phone.current === session)
            XCTAssertNotNil(phone.visibleLibraryID)
            phone.lock()
            XCTAssertNil(phone.visibleLibraryID)
            XCTAssertTrue(phone.securing)
            for _ in 0..<120 where phone.securing { try await Task.sleep(for: .milliseconds(50)) }
            XCTAssertTrue(phone.blocked)
            XCTAssertNil(phone.visibleLibraryID)
            XCTAssertTrue(draft.isDirty)
            phone.close()
            XCTAssertTrue(phone.current === session)
            draft.cancel()
            phone.lock()
            XCTAssertFalse(phone.blocked)
            XCTAssertNil(session.library)
        }
    }

    func testDeviceOnlyAutoFillIndex() async throws {
        try await exercise { phone, _, store in
            let index = PhoneAutoFillIndex(account: UUID().uuidString)
            defer { index.clear() }
            phone.open(try fixture("gen_k41_chacha20_argon2id_pw_otp_refs"))
            let session = try XCTUnwrap(phone.current)
            await session.unlock(password: "fixturepass", keyFile: nil)
            XCTAssertTrue(session.setQuickUnlockEnabled(true))
            phone.close()
            XCTAssertTrue(index.publish(phone.app.recents, settings: phone.app.settings))
            let snapshot = index.read()
            XCTAssertEqual(snapshot.items.count, 1)
            XCTAssertTrue(snapshot.items.first?.bookmark.isEmpty == true)
            XCTAssertNil(snapshot.items.first?.keyFileBookmark)
            let provider = AutoFillModel(index: snapshot, quickUnlock: store)
            provider.begin(mode: .password, services: [])
            await provider.unlockFormAppeared()
            XCTAssertTrue(provider.isUnlocked)
            provider.cancel()
            phone.setRemembered(false)
            XCTAssertTrue(index.publish(phone.app.recents, settings: phone.app.settings))
            XCTAssertTrue(index.read().items.isEmpty)
            XCTAssertFalse(index.read().enabled)
        }
    }

    /// D43: a copy is for another app, so the lock that leaving brings must not take it.
    func testACopyOutlivesLeavingTheAppButNotALockInside() async throws {
        try await exercise { phone, _, _ in
            let board = UIPasteboard.general
            defer { board.items = [] }
            phone.app.clipboard.copy(secret: "leaving", clearAfter: .seconds(2))
            phone.lock(leaving: true)
            XCTAssertEqual(board.string, "leaving")
            // The system takes it at its time, without the app.
            try await Task.sleep(for: .seconds(4))
            XCTAssertFalse(board.hasStrings)

            phone.app.clipboard.copy(secret: "inside", clearAfter: .seconds(60))
            phone.lock()
            XCTAssertFalse(board.hasStrings)
        }
    }

    func testAutoFillSavesALoginAndFillsIt() async throws {
        try await exercise { phone, _, store in
            let local = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString + ".kdbx")
            try FileManager.default.copyItem(at: fixture(fast), to: local)
            defer { try? FileManager.default.removeItem(at: local) }
            let index = PhoneAutoFillIndex(account: UUID().uuidString)
            defer { index.clear() }
            phone.open(local)
            let recent = try XCTUnwrap(phone.app.recents.items.first)
            phone.close()
            XCTAssertTrue(index.publish(phone.app.recents, settings: phone.app.settings))
            let backups = try BackupStore.standard()
            defer { try? FileManager.default.removeItem(at: backups.root.appending(path: recent.id.uuidString)) }

            var saved = false
            let maker = AutoFillModel(index: index.read(), quickUnlock: store)
            maker.onComplete = { if case .passwordSaved = $0 { saved = true } }
            maker.beginPasswordSaving(PasswordSaveRequest(
                site: AutoFillService(identifier: "https://shop.example/join", isURL: true),
                userName: "erin", password: "made-up-pw"))
            maker.unlockForm.password = "demopass"
            await maker.unlock()
            await maker.saveLogin()
            XCTAssertNil(maker.failure)
            XCTAssertTrue(saved)

            var filled: AutoFillResult?
            let user = AutoFillModel(index: index.read(), quickUnlock: store)
            user.onComplete = { filled = $0 }
            user.begin(mode: .password, services: [AutoFillService(identifier: "shop.example", isURL: false)])
            user.unlockForm.password = "demopass"
            await user.unlock()
            XCTAssertEqual(user.suggested.count, 1)
            XCTAssertTrue(user.chooseFirst())
            XCTAssertEqual(filled, .password(user: "erin", password: "made-up-pw"))
        }
    }

    func testAutoFillSavesAPasskeyAndSignsInWithIt() async throws {
        try await exercise { phone, _, store in
            let local = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString + ".kdbx")
            try FileManager.default.copyItem(at: fixture(fast), to: local)
            defer { try? FileManager.default.removeItem(at: local) }
            let original = try Data(contentsOf: local)
            let index = PhoneAutoFillIndex(account: UUID().uuidString)
            defer { index.clear() }
            phone.open(local)
            let recent = try XCTUnwrap(phone.app.recents.items.first)
            phone.close()
            XCTAssertTrue(index.publish(phone.app.recents, settings: phone.app.settings))
            XCTAssertEqual(index.read().identities, false)
            phone.app.settings.identityStoreEnabled = true
            XCTAssertTrue(index.publish(phone.app.recents, settings: phone.app.settings))
            XCTAssertEqual(index.read().identities, true)

            let hash = Data(repeating: 7, count: 32)
            var saved: Data?
            let maker = AutoFillModel(index: index.read(), quickUnlock: store)
            maker.onComplete = { result in
                if case .passkeyRegistration(_, _, let answer, _) = result { saved = answer.credentialId }
            }
            maker.beginPasskeyRegistration(PasskeyRegistrationRequest(
                relyingParty: "new.example", userName: "dave", userHandle: Data([1, 2, 3]),
                clientDataHash: hash, supportedAlgorithms: [-7], excludedCredentials: []))
            maker.unlockForm.password = "demopass"
            await maker.unlock()
            await maker.registerPasskey()
            XCTAssertNil(maker.failure)
            let credential = try XCTUnwrap(saved)
            XCTAssertFalse(maker.isUnlocked)
            let backups = try BackupStore.standard()
            let key = recent.id.uuidString
            defer { try? FileManager.default.removeItem(at: backups.root.appending(path: key)) }
            let backup = try XCTUnwrap(backups.list(key: key).first)
            XCTAssertEqual(try backups.restore(backup, key: key), original)

            var signedIn = false
            let user = AutoFillModel(index: index.read(), quickUnlock: store)
            user.onComplete = { result in
                if case .passkeyAssertion(_, _, let answer) = result { signedIn = answer.credentialId == credential }
            }
            user.beginPasskeyAssertion(PasskeyAssertionRequest(
                relyingParty: "new.example", clientDataHash: hash, allowedCredentials: [credential]))
            user.unlockForm.password = "demopass"
            await user.unlock()
            XCTAssertTrue(user.chooseFirst())
            XCTAssertTrue(signedIn)

            // The app reads the passkey's entry, too.
            phone.open(recent)
            let session = try XCTUnwrap(phone.current)
            await session.unlock(password: "demopass", keyFile: nil)
            XCTAssertEqual(session.library?.visibleEntries.contains { $0.userName == "dave" }, true)
            phone.close()
        }
    }

    func testAutoFillReadsSharedBookmarksAndRelocks() async throws {
        try await exercise { phone, container, store in
            phone.open(try fixture("gen_k41_chacha20_argon2id_pw_otp_refs"))
            let session = try XCTUnwrap(phone.current)
            await session.unlock(password: "fixturepass", keyFile: nil)
            XCTAssertTrue(session.setQuickUnlockEnabled(true))
            phone.close()
            for mode in [AutoFillMode.password, .oneTimeCode] {
                let provider = AutoFillModel(container: container, quickUnlock: store)
                provider.begin(mode: mode, services: [AutoFillService(identifier: "login.example.com", isURL: false)])
                XCTAssertEqual(provider.phase, .locked)
                if mode == .password {
                    provider.unlockForm.password = "fixturepass"
                    await provider.unlock()
                } else {
                    await provider.unlockFormAppeared()
                }
                XCTAssertTrue(provider.isUnlocked)
                var valid = false
                provider.onComplete = { result in
                    switch result {
                    case .password(let user, let value):
                        valid = mode == .password && user == "alice@example.com" && value == "sentinel-pw-7Q2x"
                    case .oneTimeCode(let value):
                        valid = mode == .oneTimeCode && value.count == 8 && value.allSatisfy(\.isNumber)
                    default: break
                    }
                }
                XCTAssertTrue(provider.chooseFirst())
                XCTAssertTrue(valid)
                XCTAssertFalse(provider.isUnlocked)
            }
        }
    }
}
