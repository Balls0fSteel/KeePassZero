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
        var timeout = timeval(tv_sec: 5, tv_usec: 0)
        setsockopt(fd, SOL_SOCKET, SO_RCVTIMEO, &timeout, socklen_t(MemoryLayout<timeval>.size))
        return fd
    }

    private func echoServer(in dir: URL) -> BrowserSocketServer {
        BrowserSocketServer(path: dir.appending(path: "s.sock").path) {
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
        let server = BrowserSocketServer(path: dir.appending(path: "s.sock").path) {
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

        let long = BrowserSocketServer(path: "/tmp/" + String(repeating: "a", count: 120)) { nil }
        #expect(throws: BrowserSocketError.pathTooLong) { try long.start() }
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
