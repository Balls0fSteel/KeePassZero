import KPZPlatform
import KPZUI
import XCTest
@testable import KeePassZero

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

    func testEmbeddedExtensionAndGroup() throws {
        let app = Bundle.main
        let plugins = try XCTUnwrap(app.builtInPlugInsURL)
        let provider = try XCTUnwrap(Bundle(url: plugins.appending(path: "KeePassZeroAutoFill.appex")))
        XCTAssertTrue(SharedContainer.current().isShared)
        XCTAssertEqual(provider.infoDictionary?["KPZAppGroup"] as? String, SharedContainer.current().groupIdentifier)
        for bundle in [app, provider] {
            XCTAssertNotNil(bundle.infoDictionary?["NSFaceIDUsageDescription"])
        }
        let info = provider.infoDictionary?["NSExtension"] as? [String: Any]
        XCTAssertEqual(info?["NSExtensionPointIdentifier"] as? String,
                       "com.apple.authentication-services-credential-provider-ui")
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
