import KPZPlatform
import KPZUI
import SwiftUI
import XCTest
@testable import KPZCloud
@testable import KeePassZero

/// The cloud screens and models over the simulated services of the KPZCloud tests.
@MainActor
final class PhoneCloudTests: XCTestCase {
    private struct Setup {
        let server: FakeService
        let phone: PhoneModel
        let cloud: PhoneCloud
        let accounts: MemoryAccounts
        let quick: InMemoryQuickUnlockStore
        let container: SharedContainer
        let folder: URL
        let file: String
        let account: CloudAccount
        let url: URL
    }

    private static func storage(_ server: FakeService, _ accounts: MemoryAccounts, _ folder: URL) -> CloudStorage {
        CloudStorage(
            rules: [
                .oneDrive: .oneDrive(clientID: FakeService.clientID(.oneDrive), bundleID: "org.example.app"),
                .dropbox: .dropbox(appKey: FakeService.clientID(.dropbox), bundleID: "org.example.app"),
                .googleDrive: .googleDrive(clientID: FakeService.clientID(.googleDrive)),
            ], web: server, store: accounts, folder: folder, pause: { _ in })
    }

    private func exercise(_ service: CloudService = .oneDrive, _ test: (Setup) async throws -> Void) async throws {
        let suite = "PhoneCloudTests." + UUID().uuidString
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        let folder = FileManager.default.temporaryDirectory.appending(path: suite)
        defer {
            defaults.removePersistentDomain(forName: suite)
            try? FileManager.default.removeItem(at: folder)
        }
        let server = FakeService(service)
        let fixture = try XCTUnwrap(Bundle(for: Self.self).url(forResource: "k40_aeskdf10_aes_pw", withExtension: "kdbx"))
        let place = service.picks ? "root" : server.put("Documents", nil)
        let file = server.put("Family.kdbx", try Data(contentsOf: fixture))
        server.put("Work.kdbx", try Data(contentsOf: fixture), in: place)
        let accounts = MemoryAccounts()
        let storage = Self.storage(server, accounts, folder.appending(path: "CloudFiles"))
        let asked = try storage.startSignIn(to: service)
        let done = try await storage.finish(asked, answer: server.approve(asked))
        let account = try XCTUnwrap(done).account
        let container = SharedContainer(groupIdentifier: suite, defaults: defaults, directory: folder)
        let quick = InMemoryQuickUnlockStore()
        let phone = PhoneModel(container: container, quick: quick, cloud: storage)
        let cloud = try XCTUnwrap(phone.cloud)
        await cloud.refresh()
        let url = try XCTUnwrap(storage.address(of: file, in: account))
        try await test(Setup(
            server: server, phone: phone, cloud: cloud, accounts: accounts, quick: quick,
            container: container, folder: folder, file: file, account: account, url: url))
        let key = phone.current?.id.uuidString
        phone.close()
        if let key, let backups = try? BackupStore.standard() { try? backups.deleteAll(key: key) }
    }

    private func copies(_ setup: Setup) -> Int {
        (try? FileManager.default.contentsOfDirectory(atPath: setup.folder.appending(path: "CloudFiles").path))?.count ?? 0
    }

    private func show(_ name: String, _ view: some View) async throws {
        let scene = try XCTUnwrap(UIApplication.shared.connectedScenes.first as? UIWindowScene)
        let window = UIWindow(windowScene: scene)
        window.rootViewController = UIHostingController(rootView: view.environment(\.scenePhase, .active))
        window.makeKeyAndVisible()
        try await Task.sleep(for: .seconds(1.5))
        let image = UIGraphicsImageRenderer(bounds: window.bounds).image { _ in
            window.drawHierarchy(in: window.bounds, afterScreenUpdates: true)
        }
        window.isHidden = true
        let shot = XCTAttachment(image: image)
        shot.name = "cloud-" + name
        shot.lifetime = .keepAlways
        add(shot)
    }

    func testOpenEditSaveAndForget() async throws {
        for service in CloudService.allCases {
            try await exercise(service) { setup in
                let phone = setup.phone
                phone.open(cloud: setup.url, fileName: "Family.kdbx")
                let session = try XCTUnwrap(phone.current)
                await session.unlock(password: "demopass", keyFile: nil)
                let editor = try XCTUnwrap(session.editor)
                let root = try XCTUnwrap(session.library?.groups.first?.id)
                let before = setup.server.data(setup.file)
                try editor.apply(.addEntry(groupId: root))
                let saved = await editor.save()
                XCTAssertTrue(saved)
                XCTAssertNotEqual(setup.server.data(setup.file), before)
                let backups = try BackupStore.standard()
                let key = session.id.uuidString
                defer { try? backups.deleteAll(key: key) }
                XCTAssertEqual(try backups.list(key: key).count, 1)
                phone.close()
                XCTAssertEqual(copies(setup), 1)
                let recent = try XCTUnwrap(phone.app.recents.items.first)
                XCTAssertEqual(PhoneCloud.service(of: recent), service)
                phone.forget(recent)
                XCTAssertEqual(copies(setup), 0)
                // Not remembered: nothing stays after closing either.
                phone.setRemembered(false)
                phone.open(cloud: setup.url, fileName: "Family.kdbx")
                await phone.current?.unlock(password: "demopass", keyFile: nil)
                XCTAssertEqual(phone.current?.state, .unlocked)
                phone.close()
                XCTAssertEqual(copies(setup), 0)
            }
        }
    }

    func testAutoFillReadsTheCloudFileItself() async throws {
        try await exercise { setup in
            let index = PhoneAutoFillIndex(account: UUID().uuidString)
            defer { index.clear() }
            setup.phone.open(cloud: setup.url, fileName: "Family.kdbx")
            setup.phone.close()
            XCTAssertTrue(index.publish(setup.phone.app.recents, settings: setup.phone.app.settings))
            XCTAssertEqual(index.read().items.first?.shared?.cloud, setup.url)
            // Its own copies, the same accounts.
            let own = Self.storage(setup.server, setup.accounts, setup.folder.appending(path: "Extension"))
            let provider = AutoFillModel(index: index.read(), quickUnlock: setup.quick, cloud: own)
            provider.begin(mode: .password, services: [])
            provider.unlockForm.password = "demopass"
            await provider.unlock()
            XCTAssertTrue(provider.isUnlocked)
            provider.cancel()
        }
    }

    /// Without the app group, as on a phone.
    func testAFileOnThePhoneReachesAutoFillWithoutAnAppGroup() throws {
        let suite = "PhoneCloudTests." + UUID().uuidString
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        defer { defaults.removePersistentDomain(forName: suite) }
        let phone = PhoneModel(
            container: SharedContainer(groupIdentifier: nil, defaults: defaults, directory: nil),
            quick: InMemoryQuickUnlockStore(), cloud: nil)
        XCTAssertNil(phone.cloud)
        phone.open(try XCTUnwrap(Bundle(for: Self.self).url(forResource: "k40_aeskdf10_aes_pw", withExtension: "kdbx")))
        XCTAssertNotNil(phone.app.recents.items.first?.shared?.plain)
        phone.close()
    }

    func testABuildWithoutIDsHasNoCloud() {
        XCTAssertNil(CloudStorage(bundle: Bundle(for: Self.self)))
    }

    func testScreens() async throws {
        try await exercise { setup in
            let phone = setup.phone
            try await show("services", PhoneCloudBrowser(cloud: setup.cloud) { _, _ in })
            func folder(_ item: CloudItem? = nil) -> some View {
                NavigationStack {
                    PhoneCloudFolder(cloud: setup.cloud, place: .init(account: setup.account, folder: item)) { _, _ in }
                }
            }
            try await show("folder", folder())
            setup.server.offline = true
            try await show("folder-offline", folder())
            setup.server.offline = false
            phone.open(cloud: setup.url, fileName: "Family.kdbx")
            phone.close()
            try await show("home", PhoneRoot(phone: phone))
            phone.open(try XCTUnwrap(phone.app.recents.items.first))
            let session = try XCTUnwrap(phone.current)
            await session.unlock(password: "demopass", keyFile: nil)
            session.lock()
            setup.server.offline = true
            await session.unlock(password: "demopass", keyFile: nil)
            XCTAssertEqual(session.state, .unlocked)
            XCTAssertEqual(setup.cloud.storage.state(of: setup.url), .offline)
            try await show("library-offline", PhoneRoot(phone: phone))
            session.lock()
            setup.server.offline = false
            // Signed out and with no copy here, it cannot open.
            await setup.cloud.signOut(setup.account)
            setup.cloud.storage.forget(setup.url)
            await session.unlock(password: "demopass", keyFile: nil)
            XCTAssertEqual(session.unlockForm.failure, .cloud(.signIn))
            try await show("unlock-signin", PhoneRoot(phone: phone))
        }
        try await exercise(.googleDrive) { setup in
            try await show("google", NavigationStack {
                PhoneCloudFolder(cloud: setup.cloud, place: .init(account: setup.account)) { _, _ in }
            })
        }
    }
}
