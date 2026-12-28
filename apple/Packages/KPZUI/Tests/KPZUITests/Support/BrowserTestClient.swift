// The browser's side of a connection, for tests: frames over the real socket, and a few
// encrypted requests.

#if os(macOS)
    import Darwin
    import Foundation
    import KPZPlatform
    import Testing

    func shortSocketPath() -> String { "/tmp/kpzb-\(UUID().uuidString.prefix(8)).sock" }

    func connectBrowser(_ path: String) -> Int32? {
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

    /// A browser with the all-zero public key. With it the shared key is the same whatever
    /// key the app made, so its messages can be written down here, sealed beforehand with
    /// `kpz_browser::crypto::KeyPair::seal` (Swift has no NaCl box). Replies stay sealed.
    struct BrowserTestClient: Sendable {
        /// A request's action, its nonce (one byte repeated) and its sealed message.
        struct Sealed: Sendable {
            let action: String
            let nonceByte: UInt8
            let message: String

            /// `{"action":"get-databasehash"}`, twice: a nonce is accepted once.
            static let hash = Sealed(
                action: "get-databasehash", nonceByte: 0x10,
                message: "G1qlY0w9uVfeQm8AIcdOpMEsUpSzJ4tnqMtFJvFf4YpeE5AfXPhXpLyziQoI")
            static let hashAgain = Sealed(
                action: "get-databasehash", nonceByte: 0x20,
                message: "i12JqSG1NRKMpV6si8sCpyCpjBLUMG8V9jeKZGEeK7BeN7lBHCavdjAJjMPd")
            /// `associate` with the all-zero `key` and an `idKey` of 32 bytes 9.
            static let associate = Sealed(
                action: "associate", nonceByte: 0x30,
                message: "2eEk1ubABFoo1bCy10sUMENRLXVV4zw5Y8jDnP7mQr6Re07IjYJrDR6eLb5JQ9UOzYO2qCMfh00RwXywztgVUYzoo7W6"
                    + "VXWw/qTL+gNmXHf+rjIUjzB1sQt9YLxeomDxS5nYR/2NXBAKHHxlTC3gkV6RQxJWYm/ydzHp8ZRqCfW92c7riGXzgQth"
                    + "0yNVEzLDQU0=")

            private static func nonce(_ first: UInt8, _ rest: UInt8) -> String {
                Data([first] + [UInt8](repeating: rest, count: 23)).base64EncodedString()
            }
            var nonce: String { Self.nonce(nonceByte, nonceByte) }
            /// The nonce of the reply: one more.
            var replyNonce: String { Self.nonce(nonceByte + 1, nonceByte) }
        }

        /// The parts of a reply that are not sealed.
        struct Reply: Decodable, Sendable {
            var action: String?
            var errorCode: Int?
            var requestID: String?
            var nonce: String?
            var message: String?
            var publicKey: String?
        }

        let fd: Int32

        init(path: String) async throws {
            fd = try #require(await onThread { connectBrowser(path) }.value)
        }

        func disconnect() { close(fd) }

        func exchangeKeys() async throws -> Reply {
            try await ask([
                "action": "change-public-keys", "clientID": "test",
                "publicKey": Data(count: 32).base64EncodedString(),
                "nonce": Data(repeating: 1, count: 24).base64EncodedString(),
            ])
        }

        func send(_ request: Sealed, id: String = "") async throws -> Reply {
            try await ask([
                "action": request.action, "clientID": "test", "nonce": request.nonce,
                "message": request.message, "requestID": id,
            ])
        }

        /// The reply; what the app says without being asked is skipped.
        private func ask(_ request: [String: String]) async throws -> Reply {
            let body = try JSONEncoder().encode(request)
            let fd = fd
            let frame = await onThread { () -> Data? in
                guard BrowserSocketServer.writeFrame(fd, body) else { return nil }
                while let frame = BrowserSocketServer.readFrame(fd, timeout: 20) {
                    if !frame.starts(with: Data(#"{"action":"database-"#.utf8)) { return frame }
                }
                return nil
            }.value
            return try JSONDecoder().decode(Reply.self, from: #require(frame))
        }
    }
#endif
