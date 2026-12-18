// The Unix-domain socket the browser proxy connects to (M8, D16). The listener lives in the
// app-group container, owner-only (0600), and exists only while browser support is on.
// Each accepted client is served on its own thread: frames come in as a 4-byte length plus
// JSON (the same framing as the browser's native messaging, 1 MiB cap checked before any
// allocation), each is answered with one frame. Nothing here looks inside a frame, logs, or
// touches the main thread; the handler may block while the user decides.

#if os(macOS)
    import Darwin
    import Foundation

    /// Why the listener could not start. No paths in the cases.
    public enum BrowserSocketError: Error, Equatable, Sendable {
        /// The path does not fit a Unix socket address (103 bytes at most).
        case pathTooLong
        /// socket, bind, chmod or listen failed (errno given).
        case failed(Int32)
        /// Another instance answers on this path.
        case alreadyRunning
    }

    /// Handles the frames of one accepted client: the reply to a request, or nil to close.
    public typealias BrowserFrameHandler = @Sendable (Data) -> Data?

    /// Decides whether the process with this id may talk to the app (nil: only the uid
    /// check applies). See `BrowserPeer.proxyOfThisApp`.
    public typealias BrowserPeerVerifier = @Sendable (pid_t) -> Bool

    /// Listens on a Unix socket and relays frames to one handler per client.
    public final class BrowserSocketServer: @unchecked Sendable {
        /// The frame limit in both directions, as `kpz_browser::framing::MAX_MESSAGE`.
        public static let maxFrame = 1024 * 1024
        /// The longest Unix socket path macOS accepts.
        public static let maxPathBytes = 103

        public let path: String
        /// Most clients served at once; more are closed at once.
        public static let maxClients = 8
        private let makeHandler: @Sendable (_ peer: pid_t) -> BrowserFrameHandler?
        private let verifier: BrowserPeerVerifier?
        private let clientLimit: Int
        private let lock = NSLock()
        private var listenFD: Int32 = -1
        private var running = false
        private var generation = 0
        private var clients: Set<Int32> = []
        private var acceptThread: Thread?

        /// - Parameters:
        ///   - path: the socket's path (a file name in the app-group container).
        ///   - peerVerifier: called with the peer's process id before anything is read or a
        ///     handler is made; false closes the connection. nil: no process check.
        ///   - maxClients: how many clients may be open at once.
        ///   - makeHandler: called on the accepting thread for each verified client (with its
        ///     process id); nil refuses (the connection is closed at once). The returned
        ///     handler runs on that client's thread.
        public init(
            path: String, peerVerifier: BrowserPeerVerifier? = nil,
            maxClients: Int = BrowserSocketServer.maxClients,
            makeHandler: @escaping @Sendable (_ peer: pid_t) -> BrowserFrameHandler?
        ) {
            self.path = path
            self.verifier = peerVerifier
            self.clientLimit = maxClients
            self.makeHandler = makeHandler
        }

        deinit { stop() }

        public var isRunning: Bool {
            lock.lock()
            defer { lock.unlock() }
            return running
        }

        /// Creates the socket file (owner-only) and starts accepting. A stale file from a
        /// crashed run is replaced.
        public func start() throws {
            lock.lock()
            defer { lock.unlock() }
            guard !running else { return }
            guard path.utf8.count <= Self.maxPathBytes else { throw BrowserSocketError.pathTooLong }
            let fd = socket(AF_UNIX, SOCK_STREAM, 0)
            guard fd >= 0 else { throw BrowserSocketError.failed(errno) }
            _ = fcntl(fd, F_SETFD, FD_CLOEXEC)
            var noSigPipe: Int32 = 1
            setsockopt(fd, SOL_SOCKET, SO_NOSIGPIPE, &noSigPipe, socklen_t(MemoryLayout<Int32>.size))
            // A live listener on the path is not ours to remove; only a stale file is.
            if Self.answers(path) {
                close(fd)
                throw BrowserSocketError.alreadyRunning
            }
            unlink(path)
            // The socket is bound inside a private (0700) folder next to its final place,
            // made owner-only there, and only then moved into place: the file is never
            // visible with wider permissions. (umask would do it too, but it is process
            // wide and would change files other threads create meanwhile.)
            let folder = (path as NSString).deletingLastPathComponent + "/.kz"
            let staged = folder + "/s"
            guard staged.utf8.count <= Self.maxPathBytes else {
                close(fd)
                throw BrowserSocketError.pathTooLong
            }
            unlink(staged)
            rmdir(folder)
            guard mkdir(folder, 0o700) == 0 else {
                let e = errno
                close(fd)
                throw BrowserSocketError.failed(e)
            }
            func cleanup() {
                unlink(staged)
                rmdir(folder)
            }
            var address = sockaddr_un()
            address.sun_family = sa_family_t(AF_UNIX)
            let bytes = Array(staged.utf8)
            withUnsafeMutableBytes(of: &address.sun_path) { raw in
                for (i, b) in bytes.enumerated() { raw[i] = b }
                raw[bytes.count] = 0
            }
            let bound = withUnsafePointer(to: &address) { pointer in
                pointer.withMemoryRebound(to: sockaddr.self, capacity: 1) {
                    bind(fd, $0, socklen_t(MemoryLayout<sockaddr_un>.size))
                }
            }
            guard bound == 0 else {
                let e = errno
                close(fd)
                cleanup()
                throw BrowserSocketError.failed(e)
            }
            // Owner only, before it appears under its real name and before anyone can
            // connect (listen comes after).
            guard chmod(staged, 0o600) == 0, rename(staged, path) == 0, listen(fd, 8) == 0 else {
                let e = errno
                close(fd)
                cleanup()
                unlink(path)
                throw BrowserSocketError.failed(e)
            }
            rmdir(folder)
            listenFD = fd
            running = true
            generation += 1
            let mine = generation
            let thread = Thread { [weak self] in self?.acceptLoop(fd, mine) }
            thread.name = "KeePassZero.browser.accept"
            thread.qualityOfService = .utility
            acceptThread = thread
            thread.start()
        }

        /// Closes the listener and every client and removes the socket file.
        public func stop() {
            lock.lock()
            guard running else {
                lock.unlock()
                return
            }
            running = false
            listenFD = -1
            // Under the lock: a client thread removes its descriptor from the set under the
            // same lock before closing it, so none of these can have been reused.
            // Wakes the client threads blocked in read; each closes its own descriptor.
            for client in clients { shutdown(client, SHUT_RDWR) }
            lock.unlock()
            // The accept loop notices within 200 ms and closes the listener itself.
            unlink(path)
        }

        // MARK: Threads

        /// True when something accepts connections on `path`.
        private static func answers(_ path: String) -> Bool {
            var info = stat()
            guard lstat(path, &info) == 0 else { return false }
            let fd = socket(AF_UNIX, SOCK_STREAM, 0)
            guard fd >= 0 else { return false }
            defer { close(fd) }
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
            return result == 0
        }

        private func isCurrent(_ mine: Int) -> Bool {
            lock.lock()
            defer { lock.unlock() }
            return running && generation == mine
        }

        private func acceptLoop(_ fd: Int32, _ mine: Int) {
            defer { close(fd) }
            while isCurrent(mine) {
                var poller = pollfd(fd: fd, events: Int16(POLLIN), revents: 0)
                let ready = poll(&poller, 1, 200)
                guard ready > 0 else { continue }
                let client = accept(fd, nil, nil)
                guard client >= 0 else { continue }
                _ = fcntl(client, F_SETFD, FD_CLOEXEC)
                var noSigPipe: Int32 = 1
                setsockopt(
                    client, SOL_SOCKET, SO_NOSIGPIPE, &noSigPipe, socklen_t(MemoryLayout<Int32>.size))
                // Only this user's processes (the socket is 0600 and in a private folder
                // already; this is the second lock).
                var uid: uid_t = 0
                var gid: gid_t = 0
                guard getpeereid(client, &uid, &gid) == 0, uid == getuid(),
                    let pid = BrowserPeer.pid(of: client),
                    verifier?(pid) ?? true,
                    reserve(client),
                    let handler = makeHandler(pid)
                else {
                    release(client)
                    continue
                }
                let thread = Thread { [weak self] in self?.serve(client, handler) }
                thread.name = "KeePassZero.browser.client"
                thread.qualityOfService = .userInitiated
                thread.start()
            }
        }

        /// Adds `fd` to the open clients unless the limit is reached.
        private func reserve(_ fd: Int32) -> Bool {
            lock.lock()
            defer { lock.unlock() }
            guard running, clients.count < clientLimit else { return false }
            clients.insert(fd)
            return true
        }

        /// Forgets and closes `fd` in one step under the lock (so `stop` never sees a
        /// descriptor that is closed or reused).
        private func release(_ fd: Int32) {
            lock.lock()
            clients.remove(fd)
            close(fd)
            lock.unlock()
        }

        private func serve(_ fd: Int32, _ handler: BrowserFrameHandler) {
            defer { release(fd) }
            while let request = Self.readFrame(fd) {
                guard let reply = handler(request), reply.count <= Self.maxFrame,
                    Self.writeFrame(fd, reply)
                else { return }
            }
        }

        // MARK: Frames

        /// One frame body, or nil at end of input, a cut-short frame or an announced length
        /// above the limit (checked before allocating).
        public static func readFrame(_ fd: Int32) -> Data? {
            guard let header = readExactly(fd, 4) else { return nil }
            let length = header.withUnsafeBytes { Int($0.loadUnaligned(as: UInt32.self)) }
            guard length <= maxFrame else { return nil }
            if length == 0 { return Data() }
            return readExactly(fd, length)
        }

        public static func writeFrame(_ fd: Int32, _ body: Data) -> Bool {
            var length = UInt32(body.count)
            var frame = Data(bytes: &length, count: 4)
            frame.append(body)
            return frame.withUnsafeBytes { raw in
                var offset = 0
                while offset < raw.count {
                    let n = write(fd, raw.baseAddress! + offset, raw.count - offset)
                    if n < 0, errno == EINTR { continue }
                    guard n > 0 else { return false }
                    offset += n
                }
                return true
            }
        }

        private static func readExactly(_ fd: Int32, _ count: Int) -> Data? {
            var buffer = [UInt8](repeating: 0, count: count)
            var offset = 0
            while offset < count {
                let n = buffer.withUnsafeMutableBytes {
                    read(fd, $0.baseAddress! + offset, count - offset)
                }
                if n < 0, errno == EINTR { continue }
                guard n > 0 else { return nil }
                offset += n
            }
            return Data(buffer)
        }
    }
#endif
