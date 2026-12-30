// The browser socket (M8): owner-only file, framed round trips on a real socket, limits,
// one handler per client, removal on stop.

#if os(macOS)
    import Darwin
    import Foundation
    import Testing

    @testable import KPZPlatform

    /// A short folder (socket paths are limited to 103 bytes; the temporary directory's
    /// path plus a UUID is too long).
    private func shortDirectory() throws -> URL {
        let url = URL(fileURLWithPath: "/tmp/kpz-\(UUID().uuidString.prefix(8))", isDirectory: true)
        try FileManager.default.createDirectory(at: url, withIntermediateDirectories: true)
        return url
    }

    private func connectClient(_ path: String) -> Int32? {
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
                connect(fd, $0, socklen_t(MemoryLayout<sockaddr_un>.size))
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

    private func echoServer(in dir: URL) -> BrowserSocketServer {
        BrowserSocketServer(path: dir.appending(path: "s.sock").path) { _ in
            { request in Data("re:".utf8) + request }
        }
    }

    @Test func socketIsOwnerOnlyFramedAndRemovedOnStop() throws {
        let dir = try shortDirectory()
        defer { try? FileManager.default.removeItem(at: dir) }
        let server = echoServer(in: dir)
        try server.start()
        #expect(server.isRunning)

        let attributes = try FileManager.default.attributesOfItem(atPath: server.path)
        #expect((attributes[.posixPermissions] as? NSNumber)?.intValue == 0o600)

        let client = try #require(connectClient(server.path))
        defer { close(client) }
        for word in ["one", "two"] {
            #expect(BrowserSocketServer.writeFrame(client, Data(word.utf8)))
            let reply = try #require(BrowserSocketServer.readFrame(client))
            #expect(String(decoding: reply, as: UTF8.self) == "re:" + word)
        }

        server.stop()
        #expect(!server.isRunning)
        #expect(!FileManager.default.fileExists(atPath: server.path))
        // The open client was cut off.
        #expect(BrowserSocketServer.readFrame(client) == nil)
    }

    @Test func waitingHandlerNoticesDisconnectWithoutReadingTheNextFrame() throws {
        let dir = try shortDirectory()
        defer { try? FileManager.default.removeItem(at: dir) }
        let waiting = DispatchSemaphore(value: 0)
        let gone = DispatchSemaphore(value: 0)
        let server = BrowserSocketServer(path: dir.appending(path: "s.sock").path) { _, connected in
            { data in
                guard connected() else { return nil }
                if data == Data("question".utf8) {
                    waiting.signal()
                    for _ in 0..<200 {
                        if !connected() { gone.signal(); break }
                        usleep(10_000)
                    }
                    return nil
                }
                return data
            }
        }
        try server.start()
        defer { server.stop() }
        let client = try #require(connectClient(server.path))
        #expect(BrowserSocketServer.writeFrame(client, Data("one".utf8)))
        #expect(BrowserSocketServer.writeFrame(client, Data("question".utf8)))
        #expect(BrowserSocketServer.readFrame(client) == Data("one".utf8))
        #expect(waiting.wait(timeout: .now() + 3) == .success)
        close(client)
        #expect(gone.wait(timeout: .now() + 3) == .success)
    }

    @Test func eachClientGetsItsOwnHandlerAndRefusalClosesTheConnection() throws {
        let dir = try shortDirectory()
        defer { try? FileManager.default.removeItem(at: dir) }
        let counter = Counter()
        let server = BrowserSocketServer(path: dir.appending(path: "s.sock").path) { _ in
            guard let n = counter.next(), n <= 2 else { return nil }
            return { _ in Data("client \(n)".utf8) }
        }
        try server.start()
        defer { server.stop() }
        for expected in ["client 1", "client 2"] {
            let client = try #require(connectClient(server.path))
            defer { close(client) }
            #expect(BrowserSocketServer.writeFrame(client, Data("x".utf8)))
            let reply = try #require(BrowserSocketServer.readFrame(client))
            #expect(String(decoding: reply, as: UTF8.self) == expected)
        }
        // The third is refused: closed without an answer.
        let third = try #require(connectClient(server.path))
        defer { close(third) }
        _ = BrowserSocketServer.writeFrame(third, Data("x".utf8))
        #expect(BrowserSocketServer.readFrame(third) == nil)
    }

    @Test func oversizedRequestClosesTheConnectionWithoutAnAnswer() throws {
        let dir = try shortDirectory()
        defer { try? FileManager.default.removeItem(at: dir) }
        let server = echoServer(in: dir)
        try server.start()
        defer { server.stop() }
        let client = try #require(connectClient(server.path))
        defer { close(client) }
        var length = UInt32(BrowserSocketServer.maxFrame + 1)
        let header = Data(bytes: &length, count: 4)
        _ = header.withUnsafeBytes { write(client, $0.baseAddress!, 4) }
        #expect(BrowserSocketServer.readFrame(client) == nil)
    }

    @Test func staleFileIsReplacedAndLongPathIsRefused() throws {
        let dir = try shortDirectory()
        defer { try? FileManager.default.removeItem(at: dir) }
        let path = dir.appending(path: "s.sock").path
        try Data("stale".utf8).write(to: URL(fileURLWithPath: path))
        let server = echoServer(in: dir)
        try server.start()
        #expect(connectClient(path) != nil)
        server.stop()
        // A restart works (the old accept loop does not come back).
        try server.start()
        #expect(connectClient(path) != nil)
        server.stop()

        let long = BrowserSocketServer(path: "/tmp/" + String(repeating: "a", count: 120)) { _ in nil }
        #expect(throws: BrowserSocketError.pathTooLong) { try long.start() }
    }

    @Test func aPeerThatFailsTheCheckIsClosedBeforeAnyHandlerExists() throws {
        let dir = try shortDirectory()
        defer { try? FileManager.default.removeItem(at: dir) }
        let made = Counter()
        let server = BrowserSocketServer(
            path: dir.appending(path: "s.sock").path, peerVerifier: { _ in false }
        ) { _ in
            _ = made.next()
            return { $0 }
        }
        try server.start()
        defer { server.stop() }
        let client = try #require(connectClient(server.path))
        defer { close(client) }
        _ = BrowserSocketServer.writeFrame(client, Data("x".utf8))
        #expect(BrowserSocketServer.readFrame(client) == nil)
        #expect(made.next() == 1)  // no handler was made for the refused peer
    }

    @Test func theVerifierAndHandlerSeeTheRealPeerProcess() throws {
        let dir = try shortDirectory()
        defer { try? FileManager.default.removeItem(at: dir) }
        let seen = PidBox()
        let me = getpid()
        let server = BrowserSocketServer(
            path: dir.appending(path: "s.sock").path, peerVerifier: { $0 == me }
        ) { pid in
            seen.set(pid)
            return { $0 }
        }
        try server.start()
        defer { server.stop() }
        let client = try #require(connectClient(server.path))
        defer { close(client) }
        #expect(BrowserSocketServer.writeFrame(client, Data("x".utf8)))
        #expect(BrowserSocketServer.readFrame(client) == Data("x".utf8))
        #expect(seen.get() == me)
    }

    private func roundTrip(_ fd: Int32) -> Bool {
        BrowserSocketServer.writeFrame(fd, Data("x".utf8)) && BrowserSocketServer.readFrame(fd) != nil
    }

    @Test func aNewClientAtTheLimitEvictsTheIdleOneThatAskedLongestAgo() throws {
        let dir = try shortDirectory()
        defer { try? FileManager.default.removeItem(at: dir) }
        let server = BrowserSocketServer(
            path: dir.appending(path: "s.sock").path, maxClients: 2
        ) { _ in { $0 } }
        try server.start()
        defer { server.stop() }
        let a = try #require(connectClient(server.path))
        let b = try #require(connectClient(server.path))
        #expect(roundTrip(a))
        usleep(20_000)
        #expect(roundTrip(b))
        // c arrives with both slots taken: a (idle longest) is closed, c is served.
        let c = try #require(connectClient(server.path))
        defer { close(b); close(c) }
        #expect(roundTrip(c))
        #expect(!roundTrip(a))
        close(a)
        #expect(roundTrip(b))
    }

    @Test func aClientThatNeverAskedIsEvictedBeforeOneThatDid() throws {
        let dir = try shortDirectory()
        defer { try? FileManager.default.removeItem(at: dir) }
        let server = BrowserSocketServer(
            path: dir.appending(path: "s.sock").path, maxClients: 2
        ) { _ in { $0 } }
        try server.start()
        defer { server.stop() }
        let real = try #require(connectClient(server.path))
        #expect(roundTrip(real))
        let silent = try #require(connectClient(server.path))
        usleep(50_000)
        let next = try #require(connectClient(server.path))
        defer { close(real); close(silent); close(next) }
        #expect(roundTrip(next))
        #expect(roundTrip(real))
        #expect(!roundTrip(silent))
    }

    @Test func aClientInsideItsHandlerIsNeverEvicted() throws {
        let dir = try shortDirectory()
        defer { try? FileManager.default.removeItem(at: dir) }
        let release = DispatchSemaphore(value: 0)
        let server = BrowserSocketServer(
            path: dir.appending(path: "s.sock").path, maxClients: 1
        ) { _ in
            { request in
                release.wait()
                return request
            }
        }
        try server.start()
        defer { server.stop() }
        let a = try #require(connectClient(server.path))
        defer { close(a) }
        #expect(BrowserSocketServer.writeFrame(a, Data("x".utf8)))
        usleep(100_000)
        // a waits in its handler (a consent prompt): the newcomer is refused instead.
        let b = try #require(connectClient(server.path))
        defer { close(b) }
        #expect(!roundTrip(b))
        release.signal()
        #expect(BrowserSocketServer.readFrame(a) == Data("x".utf8))
    }

    @Test func aClientThatSendsNothingIsDroppedAfterTheFirstFrameTimeout() throws {
        let dir = try shortDirectory()
        defer { try? FileManager.default.removeItem(at: dir) }
        let server = BrowserSocketServer(
            path: dir.appending(path: "s.sock").path, firstFrameTimeout: 0.2
        ) { _ in { $0 } }
        try server.start()
        defer { server.stop() }
        let silent = try #require(connectClient(server.path))
        defer { close(silent) }
        // The server closes it: reading ends (end of input), not the test's 5 s receive timeout.
        let started = Date()
        #expect(BrowserSocketServer.readFrame(silent) == nil)
        #expect(Date().timeIntervalSince(started) < 3)
    }

    @Test func aClientThatAskedOnceStaysHoweverLongItIsSilent() throws {
        let dir = try shortDirectory()
        defer { try? FileManager.default.removeItem(at: dir) }
        let server = BrowserSocketServer(
            path: dir.appending(path: "s.sock").path, firstFrameTimeout: 0.3
        ) { _ in
            { request in
                // A slow answer (a prompt) is longer than the limit and must not count.
                if request == Data("slow".utf8) { usleep(600_000) }
                return request
            }
        }
        try server.start()
        defer { server.stop() }
        let client = try #require(connectClient(server.path))
        defer { close(client) }
        #expect(BrowserSocketServer.writeFrame(client, Data("slow".utf8)))
        #expect(BrowserSocketServer.readFrame(client) == Data("slow".utf8))
        // Now silent for longer than the limit before the first request.
        usleep(900_000)
        #expect(BrowserSocketServer.writeFrame(client, Data("again".utf8)))
        #expect(BrowserSocketServer.readFrame(client) == Data("again".utf8))
    }

    @Test func aClientThatDoesNotReadHoldsUpNoAnnouncementForOthers() throws {
        let dir = try shortDirectory()
        defer { try? FileManager.default.removeItem(at: dir) }
        let big = Data(count: BrowserSocketServer.maxFrame)
        let server = BrowserSocketServer(path: dir.appending(path: "s.sock").path, sendTimeout: 60) { _ in
            { $0 == Data("big".utf8) ? big : $0 }
        }
        try server.start()
        defer { server.stop() }
        // Several, so that one of them comes before the reader in whatever order is used.
        var stuck: [Int32] = []
        defer { for fd in stuck { close(fd) } }
        for _ in 0..<5 {
            let fd = try #require(connectClient(server.path))
            stuck.append(fd)
            #expect(BrowserSocketServer.writeFrame(fd, Data("big".utf8)))
        }
        let reader = try #require(connectClient(server.path))
        defer { close(reader) }
        #expect(roundTrip(reader))
        usleep(200_000)  // the big replies fill their buffers
        for word in ["one", "two"] { server.announce(Data(word.utf8)) }
        #expect(BrowserSocketServer.readFrame(reader) == Data("one".utf8))
        #expect(BrowserSocketServer.readFrame(reader) == Data("two".utf8))
    }

    @Test func aClientThatDoesNotReadIsCutOffAfterTheSendTimeout() throws {
        let dir = try shortDirectory()
        defer { try? FileManager.default.removeItem(at: dir) }
        let big = Data(count: BrowserSocketServer.maxFrame)
        let server = BrowserSocketServer(path: dir.appending(path: "s.sock").path, sendTimeout: 0.3) { _ in
            { $0 == Data("big".utf8) ? big : $0 }
        }
        try server.start()
        defer { server.stop() }
        // Stuck in a reply.
        let asking = try #require(connectClient(server.path))
        defer { close(asking) }
        #expect(BrowserSocketServer.writeFrame(asking, Data("big".utf8)))
        // Stuck in an announcement.
        let told = try #require(connectClient(server.path))
        defer { close(told) }
        #expect(roundTrip(told))
        server.announce(big)
        usleep(1_500_000)
        // Each finds a part of the frame and then the end, not the test's 5 s receive timeout.
        let started = Date()
        #expect(BrowserSocketServer.readFrame(asking) == nil)
        #expect(BrowserSocketServer.readFrame(told) == nil)
        #expect(Date().timeIntervalSince(started) < 3)
    }

    @Test func aSecondServerOnALivePathIsRefusedAndTheFirstKeepsWorking() throws {
        let dir = try shortDirectory()
        defer { try? FileManager.default.removeItem(at: dir) }
        let first = echoServer(in: dir)
        try first.start()
        defer { first.stop() }
        let second = echoServer(in: dir)
        #expect(throws: BrowserSocketError.alreadyRunning) { try second.start() }
        let client = try #require(connectClient(first.path))
        defer { close(client) }
        #expect(BrowserSocketServer.writeFrame(client, Data("hi".utf8)))
        #expect(BrowserSocketServer.readFrame(client) == Data("re:hi".utf8))
    }

    @Test func peerInformationForTheRunningProcess() throws {
        let me = getpid()
        #expect(BrowserPeer.executablePath(of: me) != nil)
        #expect(BrowserPeer.parent(of: me) != nil)
        #expect(!BrowserPeer.askingProcess(proxyPID: me).name.isEmpty)
        #expect(BrowserPeer.askingProcess(proxyPID: 0).name == BrowserPeer.unknownName)
        // This test process is not the bundled proxy of any app: the check refuses it.
        let verify = BrowserPeer.proxyOfThisApp(bundle: Bundle.main)
        #expect(!verify(me))
        #expect(!BrowserPeer.pathMatches(nil, expected: "/x"))
    }

    // MARK: Who is asking (R5)

    @Test func aVerifiedParentShowsItsSignedNameNotItsPath() {
        let shown = BrowserPeer.describe(
            path: "/Applications/Google Chrome.app/Contents/MacOS/x",
            identity: .init(name: "Real Name", team: "ABCDE12345"))
        #expect(shown.verified)
        #expect(shown.name == "Real Name")
        #expect(shown.detail == "Team ABCDE12345")
    }

    @Test func anUnverifiedParentNeverShowsABrowserNameFromItsPath() {
        let shown = BrowserPeer.describe(
            path: "/tmp/Google Chrome.app/Contents/MacOS/spoof", identity: nil)
        #expect(!shown.verified)
        #expect(shown.name == BrowserPeer.unverifiedName)
        #expect(shown.detail == "spoof")
        #expect(BrowserPeer.describe(path: nil, identity: nil).detail == nil)
        // Control characters are dropped and the length is capped.
        let odd = BrowserPeer.describe(path: "/t/a\u{7}b" + String(repeating: "z", count: 200), identity: nil)
        #expect((odd.detail?.count ?? 0) <= 60)
        #expect(odd.detail?.contains("\u{7}") == false)
    }

    @Test func theParentIsJudgedByTheInjectedVerifier() {
        let me = getpid()
        let verified = BrowserPeer.askingProcess(
            proxyPID: me, verifier: { _ in .init(name: "Signed Browser", team: nil) })
        #expect(verified.verified && verified.name == "Signed Browser")
        let unverified = BrowserPeer.askingProcess(proxyPID: me, verifier: { _ in nil })
        #expect(!unverified.verified && unverified.name == BrowserPeer.unverifiedName)
    }

    @Test func anAdHocOrUnsignedProcessDoesNotVerify() {
        // The test runner and this process are not Apple-anchored with a verifiable
        // identity of a third party; at minimum the check must not crash on a bad id.
        #expect(BrowserPeer.verifiedIdentity(of: 0) == nil)
        #expect(BrowserPeer.verifiedIdentity(of: 99_999_999) == nil)
    }

    // MARK: Fail closed (R10)

    @Test func anUnreadableOwnSignatureRefusesEveryPeer() {
        #expect(BrowserPeer.policy(for: .unreadable) == .refuseAll)
        #expect(BrowserPeer.policy(for: .team("not a team")) == .refuseAll)
        #expect(BrowserPeer.policy(for: .noTeam) == .pathOnly)
        if case .requirement = BrowserPeer.policy(for: .team("ABCDE12345")) {} else {
            Issue.record("a team gives a requirement")
        }
        let verify = BrowserPeer.verifier(bundle: Bundle.main, policy: .refuseAll)
        #expect(!verify(getpid()))
    }

    private final class PidBox: @unchecked Sendable {
        private let lock = NSLock()
        private var pid: pid_t = 0
        func set(_ new: pid_t) { lock.lock(); pid = new; lock.unlock() }
        func get() -> pid_t { lock.lock(); defer { lock.unlock() }; return pid }
    }

    private final class Counter: @unchecked Sendable {
        private let lock = NSLock()
        private var n = 0
        func next() -> Int? {
            lock.lock()
            defer { lock.unlock() }
            n += 1
            return n
        }
    }
#endif
