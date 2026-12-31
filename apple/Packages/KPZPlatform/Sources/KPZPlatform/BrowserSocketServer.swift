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
    /// False once the proxy disconnects, even while the handler awaits approval.
    public typealias BrowserConnected = @Sendable () -> Bool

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
        /// Most clients served at once. When all slots are taken, the connection that has
        /// been idle longest (one that never sent a request first) is closed to make room
        /// for the new one, so idle connections cannot lock the real extension out (R11).
        public static let maxClients = 8
        /// A client that has not completed a frame this long after connecting is dropped. After
        /// the first there is no limit: the extension does not come back by itself, so a browser
        /// left alone would need its Reload (D47).
        public static let firstFrameTimeout: TimeInterval = 60
        /// Once a frame has begun, a pause between its pieces may last this long.
        public static let stallTimeout: TimeInterval = 30
        /// A client that takes nothing of a frame for this long is dropped.
        public static let sendTimeout: TimeInterval = 10
        private let makeHandler: @Sendable (_ peer: pid_t, _ connected: @escaping BrowserConnected) -> BrowserFrameHandler?
        private let verifier: BrowserPeerVerifier?
        private let clientLimit: Int
        private let firstTimeout: TimeInterval
        private let sendLimit: TimeInterval
        private let lock = NSLock()
        private var listenFD: Int32 = -1
        private var running = false
        private var generation = 0
        private struct ClientState {
            var requested = false
            var busy = false
            var lastActivity = Date()
            /// Held for a whole frame: replies and `announce` come from different threads.
            let writing = NSLock()
            /// One queue per client: one that does not read holds up only its own.
            let announcements = DispatchQueue(label: "VaultBadger.browser.announce", qos: .utility)
        }
        private var clients: [Int32: ClientState] = [:]
        private var acceptThread: Thread?

        /// - Parameters:
        ///   - path: the socket's path (a file name in the app-group container).
        ///   - peerVerifier: called with the peer's process id before anything is read or a
        ///     handler is made; false closes the connection. nil: no process check.
        ///   - maxClients: how many clients may be open at once.
        ///   - makeHandler: called on the accepting thread for each verified client (with its
        ///     process id); nil refuses (the connection is closed at once). The returned
        ///     handler runs on that client's thread.
        public convenience init(
            path: String, peerVerifier: BrowserPeerVerifier? = nil,
            maxClients: Int = BrowserSocketServer.maxClients,
            firstFrameTimeout: TimeInterval = BrowserSocketServer.firstFrameTimeout,
            sendTimeout: TimeInterval = BrowserSocketServer.sendTimeout,
            makeHandler: @escaping @Sendable (_ peer: pid_t) -> BrowserFrameHandler?
        ) {
            self.init(path: path, peerVerifier: peerVerifier, maxClients: maxClients,
                firstFrameTimeout: firstFrameTimeout, sendTimeout: sendTimeout
            ) { peer, _ in makeHandler(peer) }
        }

        /// A registration can wait for both a prompt and a save. Allow the
        /// handler to stop waiting if its connection goes away during either.
        public init(
            path: String, peerVerifier: BrowserPeerVerifier? = nil,
            maxClients: Int = BrowserSocketServer.maxClients,
            firstFrameTimeout: TimeInterval = BrowserSocketServer.firstFrameTimeout,
            sendTimeout: TimeInterval = BrowserSocketServer.sendTimeout,
            makeHandler: @escaping @Sendable (_ peer: pid_t, _ connected: @escaping BrowserConnected) -> BrowserFrameHandler?
        ) {
            self.path = path
            self.verifier = peerVerifier
            self.clientLimit = maxClients
            self.firstTimeout = firstFrameTimeout
            self.sendLimit = sendTimeout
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
            thread.name = "VaultBadger.browser.accept"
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
            for client in clients.keys { shutdown(client, SHUT_RDWR) }
            lock.unlock()
            // The accept loop notices within 200 ms and closes the listener itself.
            unlink(path)
        }

        /// Sends a frame nobody asked for to every client that has sent a request, from
        /// background queues. A client that is gone is skipped.
        public func announce(_ body: Data) {
            guard body.count <= Self.maxFrame else { return }
            lock.lock()
            defer { lock.unlock() }
            for (client, state) in clients where state.requested {
                // A copy of the descriptor: a client that leaves meanwhile closes only its own.
                let fd = dup(client)
                guard fd >= 0 else { continue }
                let writing = state.writing
                state.announcements.async {
                    _ = Self.send(fd, body, writing)
                    close(fd)
                }
            }
        }

        /// Writes one whole frame. When that fails the connection is cut, as the client may
        /// have a part of it and would take the next frame for the rest.
        private static func send(_ fd: Int32, _ body: Data, _ writing: NSLock) -> Bool {
            writing.lock()
            defer { writing.unlock() }
            if writeFrame(fd, body) { return true }
            shutdown(fd, SHUT_RDWR)
            return false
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
                var limit = timeval(
                    tv_sec: Int(sendLimit), tv_usec: Int32(sendLimit.truncatingRemainder(dividingBy: 1) * 1_000_000))
                setsockopt(
                    client, SOL_SOCKET, SO_SNDTIMEO, &limit, socklen_t(MemoryLayout<timeval>.size))
                // Only this user's processes (the socket is 0600 and in a private folder
                // already; this is the second lock).
                var uid: uid_t = 0
                var gid: gid_t = 0
                guard getpeereid(client, &uid, &gid) == 0, uid == getuid(),
                    let pid = BrowserPeer.pid(of: client),
                    verifier?(pid) ?? true,
                    reserve(client),
                    let writing = writingLock(client),
                    let handler = makeHandler(pid, { [weak self] in self?.connected(client, writing) == true })
                else {
                    release(client)
                    continue
                }
                let thread = Thread { [weak self] in self?.serve(client, handler) }
                thread.name = "VaultBadger.browser.client"
                thread.qualityOfService = .userInitiated
                thread.start()
            }
        }

        /// Adds `fd` to the open clients. At the limit, the idle client that never asked
        /// anything (else the one idle longest) is shut down to make room; its own thread
        /// closes it. A client inside its handler (a prompt is open) is never evicted.
        private func reserve(_ fd: Int32) -> Bool {
            lock.lock()
            defer { lock.unlock() }
            guard running else { return false }
            if clients.count >= clientLimit {
                let victim = clients.filter { !$0.value.busy }
                    .min { ($0.value.requested ? 1 : 0, $0.value.lastActivity) < ($1.value.requested ? 1 : 0, $1.value.lastActivity) }
                guard let victim else { return false }
                // Wakes its thread (read returns at once); the slot frees when that thread
                // has released it, so this connection takes the freed place only now.
                shutdown(victim.key, SHUT_RDWR)
                clients[victim.key] = nil
                // The descriptor stays open (so its number cannot be reused) until its
                // own thread closes it in `release`.
            }
            clients[fd] = ClientState()
            return true
        }

        private func update(_ fd: Int32, _ change: (inout ClientState) -> Void) {
            lock.lock()
            if clients[fd] != nil { change(&clients[fd]!) }
            lock.unlock()
        }

        /// Forgets and closes `fd` in one step under the lock (so `stop` never sees a
        /// descriptor that is closed or reused).
        private func release(_ fd: Int32) {
            lock.lock()
            clients[fd] = nil
            close(fd)
            lock.unlock()
        }

        /// Peek without consuming the next frame. The per-client lock identifies
        /// this connection even after the system reuses the descriptor number.
        private func connected(_ fd: Int32, _ writing: NSLock) -> Bool {
            lock.lock()
            defer { lock.unlock() }
            guard running, clients[fd]?.writing === writing else { return false }
            var byte: UInt8 = 0
            let count = recv(fd, &byte, 1, MSG_PEEK | MSG_DONTWAIT)
            return count > 0 || (count < 0 && (errno == EAGAIN || errno == EINTR))
        }

        private func serve(_ fd: Int32, _ handler: BrowserFrameHandler) {
            defer { release(fd) }
            while true {
                let wait = clientRequested(fd) ? .infinity : firstTimeout
                guard let request = Self.readFrame(fd, timeout: wait) else { return }
                update(fd) { $0.requested = true; $0.busy = true }
                let reply = handler(request)
                update(fd) { $0.busy = false; $0.lastActivity = Date() }
                guard let reply, reply.count <= Self.maxFrame, let writing = writingLock(fd) else { return }
                guard Self.send(fd, reply, writing) else { return }
            }
        }

        /// Nil when the client was evicted.
        private func writingLock(_ fd: Int32) -> NSLock? {
            lock.lock()
            defer { lock.unlock() }
            return clients[fd]?.writing
        }

        private func clientRequested(_ fd: Int32) -> Bool {
            lock.lock()
            defer { lock.unlock() }
            return clients[fd]?.requested ?? false
        }

        // MARK: Frames

        /// One frame body, or nil at end of input, a cut-short frame or an announced length
        /// above the limit (checked before allocating).
        ///
        /// With `timeout`, waiting for the frame to begin ends after that many seconds (nil
        /// result), and a pause inside a frame ends after `stallTimeout`.
        public static func readFrame(_ fd: Int32, timeout: TimeInterval? = nil) -> Data? {
            guard let header = readExactly(fd, 4, firstWait: timeout) else { return nil }
            let length = header.withUnsafeBytes { Int($0.loadUnaligned(as: UInt32.self)) }
            guard length <= maxFrame else { return nil }
            if length == 0 { return Data() }
            return readExactly(fd, length, firstWait: timeout == nil ? nil : stallTimeout)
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

        /// True when `fd` has data (or end of input) within `seconds`, which may be infinite.
        private static func waitReadable(_ fd: Int32, seconds: TimeInterval) -> Bool {
            var poller = pollfd(fd: fd, events: Int16(POLLIN), revents: 0)
            let ms = seconds == .infinity ? -1 : Int32(min(max(seconds, 0) * 1000, 1_000_000_000))
            while true {
                let r = poll(&poller, 1, ms)
                if r < 0, errno == EINTR { continue }
                return r > 0
            }
        }

        private static func readExactly(_ fd: Int32, _ count: Int, firstWait: TimeInterval? = nil)
            -> Data?
        {
            var buffer = [UInt8](repeating: 0, count: count)
            var offset = 0
            while offset < count {
                if let firstWait {
                    // The first piece may take `firstWait`; later pieces the stall limit.
                    guard waitReadable(fd, seconds: offset == 0 ? firstWait : stallTimeout) else {
                        return nil
                    }
                }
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
