import Foundation
import KPZPlatform
import Testing

@testable import KPZCloud

/// One phone with one service. `make` again for its extension: same accounts, own copies.
private struct Setup {
    let server: FakeService
    let accounts = MemoryAccounts()
    let folder = FileManager.default.temporaryDirectory.appending(path: "KPZCloud-" + UUID().uuidString)
    let storage: CloudStorage

    init(_ service: CloudService) {
        server = FakeService(service)
        storage = Self.make(server, accounts, folder)
    }

    static func make(_ server: FakeService, _ accounts: MemoryAccounts, _ folder: URL) -> CloudStorage {
        CloudStorage(
            rules: [
                .oneDrive: .oneDrive(clientID: FakeService.clientID(.oneDrive), bundleID: "org.example.app"),
                .dropbox: .dropbox(appKey: FakeService.clientID(.dropbox), bundleID: "org.example.app"),
                .googleDrive: .googleDrive(clientID: FakeService.clientID(.googleDrive)),
            ], web: server, store: accounts, folder: folder, pause: { _ in })
    }

    func signIn() async throws -> CloudAccount {
        let asked = try storage.startSignIn(to: server.service)
        return try #require(try await storage.finish(asked, answer: server.approve(asked))).account
    }

    func save(_ data: Data, to url: URL, over: FileSnapshot, backups: BackupPolicy? = nil) async throws
        -> FileIdentity
    {
        try await storage.save(data, to: url, expected: over.identity, verify: { _ in }, backups: backups)
    }
}

private let one = Data("version one".utf8)
private let two = Data("version two, longer".utf8)
private let three = Data("three".utf8)

@Suite struct CloudStorageTests {
    @Test(arguments: CloudService.allCases)
    func signInTakesOnlyTheAnswerToItsOwnQuestion(service: CloudService) async throws {
        let setup = Setup(service)
        let first = try setup.storage.startSignIn(to: service)
        let second = try setup.storage.startSignIn(to: service)
        let answer = try setup.server.approve(second)
        await #expect(throws: CloudProblem.unexpected) { try await setup.storage.finish(first, answer: answer) }
        let account = try #require(try await setup.storage.finish(second, answer: answer)).account
        #expect(account.label == (service == .oneDrive ? "Test Person" : "test@example.com"))
        #expect(await setup.storage.accounts() == [account])
        let back = URL(string: "\(second.callbackScheme)://x?error=access_denied&state=\(second.state)")!
        #expect(try await setup.storage.finish(second, answer: back) == nil)
        // The page never shows more than it must know.
        #expect(!second.url.absoluteString.contains(second.verifier))
    }

    @Test func googlesPageGivesBackAFile() async throws {
        let setup = Setup(.googleDrive)
        let id = setup.server.put("a.kdbx", one)
        let asked = try setup.storage.startSignIn(to: .googleDrive, picking: true)
        let answer = try setup.server.approve(asked, picking: id)
        let picked = try #require(try await setup.storage.finish(asked, answer: answer)?.picked)
        #expect(try await setup.storage.read(picked).data == one)
        #expect(try await setup.storage.name(of: picked) == "a.kdbx")
    }

    @Test(arguments: CloudService.allCases)
    func listsEveryPageOnceAndFoldersFirst(service: CloudService) async throws {
        let setup = Setup(service)
        let account = try await setup.signIn()
        let folder = setup.server.put("Zoo", nil)
        setup.server.put("b.kdbx", one)
        setup.server.put("a.txt", one)
        let inner = setup.server.put("deep.KDBX.kdbx", one, in: service.picks ? "root" : folder)
        setup.server.pageSize = 1
        let top = try await setup.storage.list(nil, in: account)
        #expect(top.map(\.name) == (service.picks ? ["a.txt", "b.kdbx", "deep.KDBX.kdbx"] : ["Zoo", "a.txt", "b.kdbx"]))
        if !service.picks {
            #expect(try await setup.storage.list(folder, in: account).map(\.id) == [inner])
        }
        let found = try await setup.storage.databases(in: account)
        #expect(Set(found.map(\.name)) == ["b.kdbx", "deep.KDBX.kdbx"] && found.count == 2)
        #expect(found.allSatisfy { $0.changed != nil })
    }

    @Test(arguments: CloudService.allCases, [true, false])
    func readsAndSaves(service: CloudService, hasHashes: Bool) async throws {
        let setup = Setup(service)
        setup.server.hasHashes = hasHashes
        let account = try await setup.signIn()
        let id = setup.server.put("a.kdbx", one)
        let url = try #require(setup.storage.address(of: id, in: account))
        #expect(CloudAddress.url(fromBookmark: CloudAddress.bookmark(for: url)!) == url)
        #expect(CloudStorage.owner(of: url)?.account == account.id)
        setup.server.shortDownloads = 1
        let read = try await setup.storage.read(url)
        #expect(read.data == one)
        let now = try await setup.save(two, to: url, over: read)
        #expect(setup.server.data(id) == two)
        #expect(setup.server.count == 1)
        // The save is the new version to replace, and nothing is fetched twice.
        let again = try await setup.storage.read(url)
        #expect(again.data == two && !again.identity.differs(from: now))
        _ = try await setup.save(three, to: url, over: again)
        #expect(setup.server.data(id) == three)
    }

    @Test(arguments: CloudService.allCases)
    func aLargeFileGoesInParts(service: CloudService) async throws {
        let setup = Setup(service)
        let account = try await setup.signIn()
        let id = setup.server.put("a.kdbx", one)
        let url = try #require(setup.storage.address(of: id, in: account))
        // Its length is no multiple of a part's, so a misplaced one would show.
        let block = Data((0..<65_521).map { UInt8(truncatingIfNeeded: $0 &* 31 &+ $0 >> 8) })
        var large = Data()
        while large.count < (service == .dropbox ? 65 << 20 : 21 << 20) { large.append(block) }
        let read = try await setup.storage.read(url)
        _ = try await setup.save(large, to: url, over: read)
        #expect(setup.server.data(id) == large)
    }

    @Test(arguments: CloudService.allCases)
    func neverReplacesAVersionItHasNotSeen(service: CloudService) async throws {
        let setup = Setup(service)
        let account = try await setup.signIn()
        let id = setup.server.put("a.kdbx", one)
        let url = try #require(setup.storage.address(of: id, in: account))
        let read = try await setup.storage.read(url)
        // In the last moment, when everything looked unchanged.
        setup.server.beforeUpload = { $0.change(id, three) }
        var newer: FileSnapshot?
        do { _ = try await setup.save(two, to: url, over: read) } catch PlatformError.fileChanged(let now) { newer = now }
        #expect(newer?.data == three)
        #expect(setup.server.data(id) == three)
        _ = try await setup.save(two, to: url, over: try #require(newer))
        #expect(setup.server.data(id) == two)
        // An older version than the last one seen is refused before anything is sent.
        await #expect(throws: PlatformError.self) { try await setup.save(three, to: url, over: read) }
        #expect(setup.server.data(id) == two)
    }

    /// The app and the extension keep copies of their own.
    @Test func theExtensionSeesAChangeOfTheApp() async throws {
        let setup = Setup(.oneDrive)
        let account = try await setup.signIn()
        let id = setup.server.put("a.kdbx", one)
        let url = try #require(setup.storage.address(of: id, in: account))
        let other = Setup.make(setup.server, setup.accounts, setup.folder.appending(path: "extension"))
        let old = try await other.read(url)
        _ = try await setup.save(two, to: url, over: try await setup.storage.read(url))
        await #expect(throws: PlatformError.self) {
            _ = try await other.save(three, to: url, expected: old.identity, verify: { _ in }, backups: nil)
        }
        #expect(try await other.read(url).data == two)
        other.keepOnly([])
        setup.server.offline = true
        await #expect(throws: CloudProblem.offline) { try await other.read(url) }
        #expect(try await setup.storage.read(url).data == two)
    }

    @Test(arguments: CloudService.allCases)
    func savedMeansTheServiceDescribesOurBytes(service: CloudService) async throws {
        let setup = Setup(service)
        let account = try await setup.signIn()
        let id = setup.server.put("a.kdbx", one)
        let url = try #require(setup.storage.address(of: id, in: account))
        var read = try await setup.storage.read(url)
        setup.server.losesLastAnswer = true
        _ = try await setup.save(two, to: url, over: read)
        #expect(setup.server.data(id) == two)
        read = try await setup.storage.read(url)
        setup.server.keepsOtherBytes = true
        await #expect(throws: CloudProblem.notKept) { try await setup.save(three, to: url, over: read) }
    }

    @Test(arguments: CloudService.allCases)
    func theLastVersionSeenOpensWithoutTheService(service: CloudService) async throws {
        let setup = Setup(service)
        let account = try await setup.signIn()
        let id = setup.server.put("a.kdbx", one)
        let url = try #require(setup.storage.address(of: id, in: account))
        setup.server.offline = true
        await #expect(throws: CloudProblem.offline) { try await setup.storage.read(url) }
        setup.server.offline = false
        _ = try await setup.storage.read(url)
        #expect(setup.storage.state(of: url) == .fresh)

        setup.server.offline = true
        let kept = try await setup.storage.read(url)
        #expect(kept.data == one && setup.storage.state(of: url) == .offline)
        // An old copy is no reason to call a save a conflict, or to call it done.
        await #expect(throws: CloudProblem.offline) { try await setup.save(two, to: url, over: kept) }

        setup.server.offline = false
        setup.server.signedOut = true
        setup.server.expireAccess()
        #expect(try await setup.storage.read(url).data == one)
        #expect(setup.storage.state(of: url) == .signIn)
        _ = try await setup.signIn()
        #expect(try await setup.storage.read(url).data == one)
        #expect(setup.storage.state(of: url) == .fresh)

        setup.storage.forget(url)
        setup.server.offline = true
        await #expect(throws: CloudProblem.offline) { try await setup.storage.read(url) }
    }

    @Test(arguments: CloudService.allCases)
    func renewsATokenOnceAndWaitsALittle(service: CloudService) async throws {
        let setup = Setup(service)
        let account = try await setup.signIn()
        let id = setup.server.put("a.kdbx", one)
        let url = try #require(setup.storage.address(of: id, in: account))
        setup.server.expireAccess()
        let tokens = setup.server.count("token")
        async let a = setup.storage.list(nil, in: account)
        async let b = setup.storage.databases(in: account)
        _ = try await (a, b)
        #expect(setup.server.count("token") - tokens <= 2)
        setup.server.busy = [503, 429]
        #expect(try await setup.storage.read(url).data == one)
        setup.storage.forget(url)
        setup.server.busy = [503, 503, 503]
        await #expect(throws: CloudProblem.offline) { try await setup.storage.read(url) }
        setup.server.busy = [429]
        setup.server.retryAfter = "3600"
        await #expect(throws: CloudProblem.offline) { try await setup.storage.read(url) }
    }

    @Test(arguments: CloudService.allCases)
    func signingOutForgetsTheAccount(service: CloudService) async throws {
        let setup = Setup(service)
        let account = try await setup.signIn()
        let id = setup.server.put("a.kdbx", one)
        let url = try #require(setup.storage.address(of: id, in: account))
        try await setup.storage.signOut(account)
        #expect(await setup.storage.accounts().isEmpty)
        #expect(setup.server.revoked == (service != .oneDrive))
        await #expect(throws: CloudProblem.signIn) { try await setup.storage.read(url) }
    }

    /// The side button locks the phone while a save still runs.
    @Test func aSaveEndsWithTheKeychainClosed() async throws {
        let setup = Setup(.oneDrive)
        let account = try await setup.signIn()
        let id = setup.server.put("a.kdbx", one)
        let url = try #require(setup.storage.address(of: id, in: account))
        let read = try await setup.storage.read(url)
        setup.accounts.closed = true
        _ = try await setup.save(two, to: url, over: read)
        #expect(setup.server.data(id) == two)
        await #expect(throws: CloudProblem.self) { try await setup.signIn() }
        setup.accounts.closed = false
        #expect(await setup.storage.accounts() == [account])
    }

    @Test func aCancelledSaveEndsAtOnceAndChangesNothing() async throws {
        let setup = Setup(.oneDrive)
        let account = try await setup.signIn()
        let id = setup.server.put("a.kdbx", one)
        let url = try #require(setup.storage.address(of: id, in: account))
        let read = try await setup.storage.read(url)
        setup.server.hangsAtUpload = true
        let task = Task { try await setup.save(two, to: url, over: read) }
        try await Task.sleep(for: .milliseconds(50))
        task.cancel()
        await #expect(throws: CancellationError.self) { try await task.value }
        #expect(setup.server.data(id) == one)
    }

    @Test func verifiesAndBacksUpBeforeAnythingIsSent() async throws {
        let setup = Setup(.dropbox)
        let account = try await setup.signIn()
        let id = setup.server.put("a.kdbx", one)
        let url = try #require(setup.storage.address(of: id, in: account))
        let read = try await setup.storage.read(url)
        await #expect(throws: PlatformError.verifyFailed) {
            _ = try await setup.storage.save(
                two, to: url, expected: read.identity, verify: { _ in throw CloudProblem.unexpected }, backups: nil)
        }
        let store = BackupStore(root: setup.folder.appending(path: "backups"))
        let policy = BackupPolicy(store: store, key: "k", keep: 5)
        setup.server.offline = true
        for _ in 0..<3 {
            await #expect(throws: CloudProblem.offline) { try await setup.save(two, to: url, over: read, backups: policy) }
        }
        setup.server.offline = false
        #expect(setup.server.data(id) == one)
        _ = try await setup.save(two, to: url, over: read, backups: policy)
        let kept = try store.list(key: "k")
        #expect(kept.count == 1)
        #expect(try store.restore(kept[0], key: "k") == one)
        // Backups are on but cannot be kept: nothing is replaced.
        let blocked = setup.folder.appending(path: "file")
        try Data().write(to: blocked)
        let now = try await setup.storage.read(url)
        await #expect(throws: PlatformError.self) {
            _ = try await setup.save(
                three, to: url, over: now, backups: BackupPolicy(store: BackupStore(root: blocked), key: "k", keep: 1))
        }
        #expect(setup.server.data(id) == two)
    }

    @Test func whatOthersShareIsAskedForInTheirDrive() async throws {
        let setup = Setup(.oneDrive)
        let account = try await setup.signIn()
        let id = setup.server.put("theirs.kdbx", one, shared: true)
        let item = try #require(try await setup.storage.list(nil, in: account).first)
        #expect(item.id == "drive-2/" + id && item.name == "theirs.kdbx" && item.size == one.count)
        let url = try #require(setup.storage.address(of: item.id, in: account))
        _ = try await setup.save(two, to: url, over: try await setup.storage.read(url))
        #expect(setup.server.data(id) == two)
    }

    @Test func aFileInGooglesTrashCountsAsMissing() async throws {
        let setup = Setup(.googleDrive)
        let account = try await setup.signIn()
        let id = setup.server.put("a.kdbx", one)
        let url = try #require(setup.storage.address(of: id, in: account))
        let read = try await setup.storage.read(url)
        setup.server.trash(id)
        await #expect(throws: CloudProblem.fileMissing) { try await setup.storage.read(url) }
        await #expect(throws: CloudProblem.fileMissing) { try await setup.save(two, to: url, over: read) }
        #expect(setup.server.data(id) == one)
    }

    @Test func aBuildWithoutIDsHasNoServices() {
        #expect(CloudStorage(bundle: Bundle(for: FakeService.self)) == nil)
    }

    @Test func checksumsAndHeaders() {
        for size in [0, 1, 19, 20, 21, 160, 1000, 4096] {
            let data = Data((0..<size).map { UInt8(truncatingIfNeeded: $0 &* 73 &+ 5) })
            #expect(quickXorHash(data) == slowHash(data))
            #expect(quickXorHash(Data([9]) + data) == slowHash(Data([9]) + data))
            #expect(quickXorHash((Data([9]) + data).dropFirst()) == slowHash(data))
        }
        #expect(Dropbox.ascii(["path": "/Tőke 🔑"]) == #"{"path":"\/T\u0151ke \ud83d\udd11"}"#)
    }

    @Test func addressesAreNotGuessed() {
        for text in ["https://a/b/c", "kpz-cloud://onedrive/a", "kpz-cloud://onedrive/a/b/c", "nonsense"] {
            #expect(CloudAddress.url(fromBookmark: Data(text.utf8)) == nil)
        }
        let url = CloudAddress.make(service: "onedrive", account: "a/b?c", file: "drive!1/ID #ő")!
        #expect(CloudAddress.parts(url)?.account == "a/b?c")
        #expect(CloudAddress.parts(url)?.file == "drive!1/ID #ő")
    }
}
