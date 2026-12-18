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

    @Test func clientsAboveTheLimitAreClosedAndASlotFreesWhenOneLeaves() throws {
        let dir = try shortDirectory()
        defer { try? FileManager.default.removeItem(at: dir) }
        let server = BrowserSocketServer(
            path: dir.appending(path: "s.sock").path, maxClients: 2
        ) { _ in { $0 } }
        try server.start()
        defer { server.stop() }
        func roundTrip(_ fd: Int32) -> Bool {
            BrowserSocketServer.writeFrame(fd, Data("x".utf8)) && BrowserSocketServer.readFrame(fd) != nil
        }
        let a = try #require(connectClient(server.path))
        let b = try #require(connectClient(server.path))
        #expect(roundTrip(a) && roundTrip(b))
        let c = try #require(connectClient(server.path))
        defer { close(c) }
        #expect(!roundTrip(c))
        close(a)
        defer { close(b) }
        // The freed slot is usable again (the server notices the close within a moment).
        var admitted = false
        for _ in 0..<100 where !admitted {
            if let d = connectClient(server.path) {
                admitted = roundTrip(d)
                close(d)
            }
            if !admitted { usleep(20_000) }
        }
        #expect(admitted)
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
        #expect(!BrowserPeer.askingProcessName(proxyPID: me).isEmpty)
        #expect(BrowserPeer.askingProcessName(proxyPID: 0) == BrowserPeer.unknownName)
        #expect(
            BrowserPeer.displayName(
                forExecutable: "/Applications/Some Browser.app/Contents/MacOS/Some Browser")
                == "Some Browser")
        #expect(BrowserPeer.displayName(forExecutable: "/usr/bin/tool") == "tool")
        // This test process is not the bundled proxy of any app: the check refuses it.
        let verify = BrowserPeer.proxyOfThisApp(bundle: Bundle.main)
        #expect(!verify(me))
        #expect(!BrowserPeer.pathMatches(nil, expected: "/x"))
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
