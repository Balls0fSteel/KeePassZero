// Browser support in the app (M8, D16): the socket the browser proxy connects to, one FFI
// `BrowserConnection` per connection, and the questions the user answers (pairing, consent per
// request). Everything off by default (setting `browserSupportEnabled`); the socket exists
// only while the setting is on. Socket work and the connection's calls run on background
// threads; the host callbacks block their thread while a prompt is on screen and never
// auto-allow: no answer within two minutes is a refusal.

#if os(macOS)
    import Foundation
    import KPZCore
    import KPZPlatform
    import Observation

    /// What a browser asks for.
    public enum BrowserRequestKind: Sendable, Equatable {
        case fill, save, totp
    }

    /// Only the local UI sees the account names in a passkey question.
    public struct BrowserPrompt: Identifiable, Sendable, Equatable {
        public enum Kind: Sendable, Equatable {
            /// A new browser wants to pair; `fingerprint` identifies its key.
            case pairing(fingerprint: String)
            /// One request; `site` is empty for a one-time code; `association` names the
            /// pairing it came in under.
            case consent(BrowserRequestKind, site: String, association: String)
            case passkey(BrowserPasskeyRequest)
        }

        public let id: UUID
        /// The database tab the question belongs to (the sheet shows in its window).
        public let sessionID: UUID
        public let kind: Kind
        /// Who is asking: the application that started the browser helper (the browser),
        /// found from the verified peer process; "Unknown process" when it cannot be told.
        public let process: String
        /// A second line under `process`: the signing team of a verified program, the file
        /// name of an unverified one.
        public let processDetail: String?
        /// The connection the question came from (one open question per connection).
        let clientID: UUID?

        init(
            sessionID: UUID, kind: Kind, process: String = BrowserPeer.unknownName,
            processDetail: String? = nil, clientID: UUID? = nil
        ) {
            self.id = UUID()
            self.sessionID = sessionID
            self.kind = kind
            self.process = process
            self.processDetail = processDetail
            self.clientID = clientID
        }
    }

    /// One accepted browser connection: who it is, the editor's gate, and whether it was
    /// dropped for asking again while a question of its own was still open.
    final class BrowserClient: @unchecked Sendable {
        let id = UUID()
        let process: String
        let processDetail: String?
        let gate: BrowserGate
        private let lock = NSLock()
        private let connected: BrowserConnected
        private var droppedFlag = false

        init(process: String, processDetail: String? = nil, gate: BrowserGate,
            connected: @escaping BrowserConnected = { true }) {
            self.process = process
            self.processDetail = processDetail
            self.gate = gate
            self.connected = connected
        }

        var dropped: Bool {
            lock.lock()
            defer { lock.unlock() }
            return droppedFlag || !connected()
        }

        func drop() {
            lock.lock()
            droppedFlag = true
            lock.unlock()
        }
    }

    enum BrowserAnswer: Sendable, Equatable {
        case denied
        case allowed(name: String)
        /// This kind of request from this browser and site, until the database locks (D44).
        case allowedUntilLocked
        case passkey(BrowserPasskeyChoice)
    }

    /// One browser thread waiting for the user or for a verified write.
    private final class BrowserTicket<Value: Sendable>: @unchecked Sendable {
        private let semaphore = DispatchSemaphore(value: 0)
        private let lock = NSLock()
        private var answer: Value?
        private let refusal: Value

        init(refusal: Value) { self.refusal = refusal }

        func resolve(_ new: Value) {
            lock.lock()
            defer { lock.unlock() }
            guard answer == nil else { return }
            answer = .some(new)
            semaphore.signal()
        }

        /// The answer; a timeout is a refusal, and so is `stop` turning true (checked every
        /// tenth of a second: the editor is closing).
        func wait(timeout: TimeInterval, stop: @Sendable () -> Bool = { false }) -> Value {
            let end = DispatchTime.now() + timeout
            while true {
                if stop() { resolve(refusal); break }
                let slice = min(end, .now() + 0.1)
                if semaphore.wait(timeout: slice) == .success { break }
                if DispatchTime.now() >= end { resolve(refusal); break }
            }
            lock.lock()
            defer { lock.unlock() }
            return answer ?? refusal
        }
    }
    private typealias PromptTicket = BrowserTicket<BrowserAnswer>

    /// Browser support: listener, prompts, pairings, manifest install.
    @MainActor
    @Observable
    public final class BrowserBridge {
        /// Why browser support cannot run.
        public enum Unavailable: Sendable, Equatable {
            /// No app group (an ad-hoc build): the proxy has no common place to meet the app.
            case noSharedContainer
            /// The socket path would be longer than a Unix socket allows.
            case pathTooLong
            /// The socket could not be created.
            case listenFailed
        }

        public enum Status: Sendable, Equatable {
            case off, listening, unavailable(Unavailable)
        }

        public private(set) var status: Status = .off
        /// Questions waiting, oldest first.
        public private(set) var prompts: [BrowserPrompt] = []
        /// Pairings of the database browsers connect to now.
        public private(set) var associations: [String] = []
        /// Display name of that database; nil when none is unlocked.
        public private(set) var targetName: String?
        /// Browsers a manifest was installed for.
        public private(set) var installedBrowsers: [NativeMessagingBrowser] = []
        /// The result of the last manifest install, for display.
        public private(set) var installMessage: InstallMessage?

        public enum InstallMessage: Sendable, Equatable {
            case installed(NativeMessagingBrowser)
            case failed(NativeMessagingBrowser, NativeMessagingError)
        }

        /// Asks the app to come forward when a question needs the user (set by the app).
        @ObservationIgnored public var onNeedsAttention: (@MainActor () -> Void)?
        /// The time a question waits for an answer.
        @ObservationIgnored nonisolated(unsafe) var promptTimeout: TimeInterval = 120

        @ObservationIgnored private let settings: AppSettings
        @ObservationIgnored private let container: SharedContainer?
        @ObservationIgnored private let installer: NativeMessagingInstaller
        @ObservationIgnored let proxyURL: URL?
        @ObservationIgnored var sessions: @MainActor () -> [DatabaseSession] = { [] }
        @ObservationIgnored private var server: BrowserSocketServer?
        @ObservationIgnored private var tickets: [UUID: PromptTicket] = [:]
        private var activeSessionID: UUID?
        /// The database `associations` was read from.
        @ObservationIgnored private var listedSessionID: UUID?
        /// Whether the browsers were last told that a database is open.
        @ObservationIgnored private var announced = false
        /// A socket path for tests (instead of the app group's).
        @ObservationIgnored var socketPathOverride: String?
        /// Replaces the peer check (tests: the test process is not the bundled proxy).
        @ObservationIgnored var peerVerifierOverride: BrowserPeerVerifier?
        /// Questions open at once over all connections; more are refused.
        static let maxOpenPrompts = 4

        /// The proxy inside the app bundle (see `tools/embed-proxy.sh`).
        public static var bundledProxy: URL {
            Bundle.main.bundleURL.appending(path: "Contents/Helpers/vaultbadger-proxy")
        }

        public init(
            settings: AppSettings, sharedContainer: SharedContainer?,
            proxyURL: URL? = BrowserBridge.bundledProxy
        ) {
            self.settings = settings
            self.container = sharedContainer
            self.proxyURL = proxyURL
            self.installer = NativeMessagingInstaller(defaults: settings.storage)
            installedBrowsers = installer.installedBrowsers
        }

        // MARK: Listener

        /// Starts or stops the listener to match the setting. Safe to call often.
        public func refresh() {
            guard settings.browserSupportEnabled else {
                stop()
                status = .off
                return
            }
            guard server == nil else { return }
            let path: String
            if let override = socketPathOverride {
                path = override
            } else {
                guard let directory = container?.directory else {
                    status = .unavailable(.noSharedContainer)
                    return
                }
                guard let made = browserSocketPath(container: directory.path) else {
                    status = .unavailable(.pathTooLong)
                    return
                }
                path = made
            }
            let verifier = peerVerifierOverride ?? BrowserPeer.proxyOfThisApp()
            let server = BrowserSocketServer(path: path, peerVerifier: verifier) { [weak self] peer, connected in
                guard let self else { return nil }
                let process = BrowserPeer.askingProcess(proxyPID: peer)
                return onMainThread { self.makeHandler(process: process, connected: connected) }
            }
            do {
                try server.start()
                self.server = server
                status = .listening
                announced = targetSession() != nil
                watchTarget(for: server)
            } catch BrowserSocketError.pathTooLong {
                status = .unavailable(.pathTooLong)
            } catch {
                status = .unavailable(.listenFailed)
            }
        }

        /// Tells the browsers when a database opened, or when none is open any more, so that a page
        /// loaded while everything was locked goes on without being loaded again.
        private func watchTarget(for watched: BrowserSocketServer) {
            guard server === watched else { return }
            let open = withObservationTracking {
                targetSession() != nil
            } onChange: { [weak self, weak watched] in
                Task { @MainActor in
                    if let watched { self?.watchTarget(for: watched) }
                }
            }
            guard open != announced else { return }
            announced = open
            watched.announce(Self.stateMessage(open: open))
        }

        /// Closes the socket and refuses every waiting question (quit, setting turned off).
        public func stop() {
            server?.stop()
            server = nil
            for ticket in tickets.values { ticket.resolve(.denied) }
            tickets.removeAll()
            prompts.removeAll()
            if status == .listening { status = .off }
        }

        /// The socket's path while listening (tests).
        var socketPath: String? { server?.path }

        /// Runs on the accepting thread for each client. The connection finds its database
        /// with each request, so it outlives a lock and works again after the next unlock.
        private func makeHandler(
            process: BrowserPeer.AskingProcess, connected: @escaping BrowserConnected
        ) -> BrowserFrameHandler? {
            guard let channel = BrowserChannel(bridge: self, process: process, connected: connected) else { return nil }
            return { channel.handle($0) }
        }

        /// The database that answers now.
        fileprivate func binding() -> BrowserBinding? {
            guard let session = targetSession(), let vault = session.browserVault,
                let gate = session.editor?.browserGate
            else { return nil }
            return BrowserBinding(sessionID: session.id, vault: vault, gate: gate)
        }

        /// The user clicked the extension while nothing is unlocked.
        fileprivate func unlockRequested() {
            guard server != nil, targetSession() == nil else { return }
            onNeedsAttention?()
        }

        /// What browsers are told without asking, as `kpz_browser::state_message`.
        nonisolated static func stateMessage(open: Bool) -> Data {
            Data(#"{"action":"database-\#(open ? "unlocked" : "locked")"}"#.utf8)
        }

        // MARK: Target database

        /// The tab the user used last, when unlocked, else the first unlocked one.
        func targetSession() -> DatabaseSession? {
            let all = sessions()
            if let id = activeSessionID,
                let session = all.first(where: { $0.id == id && $0.state == .unlocked })
            {
                return session
            }
            return all.first { $0.state == .unlocked }
        }

        /// A database tab came to the front.
        public func noteActive(_ sessionID: UUID) {
            activeSessionID = sessionID
        }

        /// Reads the pairings of the target database (settings window shown, after a change).
        public func refreshAssociations() {
            installedBrowsers = installer.installedBrowsers
            guard let session = targetSession(), let vault = session.browserVault else {
                associations = []
                targetName = nil
                listedSessionID = nil
                return
            }
            listedSessionID = session.id
            targetName = session.displayName
            associations = (try? vault.browserAssociations()) ?? []
        }

        /// Removes the pairing `name` from the database the list was read from, which need
        /// not be the target any more; the database is then saved like after an edit. The
        /// browser's next request is refused.
        public func revoke(_ name: String) {
            defer { refreshAssociations() }
            guard let session = sessions().first(where: { $0.id == listedSessionID }),
                let vault = session.browserVault
            else { return }
            let now = Int64(Date.now.timeIntervalSince1970)
            if (try? vault.revokeBrowserAssociation(name: name, nowUnix: now)) == true {
                session.editor?.changed()
            }
        }

        // MARK: Questions

        /// The oldest question for the tab `sessionID`.
        public func prompt(for sessionID: UUID?) -> BrowserPrompt? {
            guard let sessionID else { return nil }
            return prompts.first { $0.sessionID == sessionID }
        }

        /// The user answered. `name` is the pairing's name (pairing only).
        public func answer(
            _ prompt: BrowserPrompt, allow: Bool, name: String = "", untilLocked: Bool = false
        ) {
            guard let ticket = tickets[prompt.id] else { return }
            ticket.resolve(!allow ? .denied : untilLocked ? .allowedUntilLocked : .allowed(name: name))
            remove(prompt.id)
        }

        /// A fill grant cannot authorize a passkey, even for the same site.
        func approvePasskey(_ prompt: BrowserPrompt, account: Int, verified: Bool) {
            guard case .passkey(let request) = prompt.kind,
                request.accounts.indices.contains(account),
                request.verification != .required || verified,
                let ticket = tickets[prompt.id]
            else { return }
            ticket.resolve(.passkey(BrowserPasskeyChoice(index: UInt32(account), verified: verified)))
            remove(prompt.id)
        }

        private func remove(_ id: UUID) {
            tickets[id] = nil
            prompts.removeAll { $0.id == id }
        }

        fileprivate func enqueue(_ prompt: BrowserPrompt, _ ticket: PromptTicket, client: BrowserClient? = nil) {
            guard server != nil else {
                ticket.resolve(.denied)
                return
            }
            // One open question per connection: a connection that asks again while its
            // question is unanswered is misbehaving; both are refused and it is dropped.
            if let id = prompt.clientID, let old = prompts.first(where: { $0.clientID == id }) {
                tickets[old.id]?.resolve(.denied)
                remove(old.id)
                client?.drop()
                ticket.resolve(.denied)
                return
            }
            // And a few over all connections; the rest are refused, not queued.
            guard prompts.count < Self.maxOpenPrompts else {
                ticket.resolve(.denied)
                return
            }
            let first = prompts.isEmpty
            tickets[prompt.id] = ticket
            prompts.append(prompt)
            // Comes forward once, for the first open question; later ones wait behind it.
            if first { onNeedsAttention?() }
        }

        fileprivate func dismiss(_ id: UUID) { remove(id) }

        /// Called on a connection's thread; returns when the user has answered.
        nonisolated func ask(
            _ sessionID: UUID, _ kind: BrowserPrompt.Kind, client: BrowserClient? = nil
        ) -> BrowserAnswer {
            if let client, !client.gate.open { return .denied }
            let ticket = PromptTicket(refusal: .denied)
            let prompt = BrowserPrompt(
                sessionID: sessionID, kind: kind,
                process: client?.process ?? BrowserPeer.unknownName,
                processDetail: client?.processDetail, clientID: client?.id)
            Task { @MainActor [weak self] in
                guard let self else { return ticket.resolve(.denied) }
                self.enqueue(prompt, ticket, client: client)
            }
            var timeout = promptTimeout
            if case .passkey(let request) = kind {
                timeout = min(timeout, TimeInterval(request.timeoutMs) / 1000)
            }
            let stopped: @Sendable () -> Bool = { client?.gate.open == false || client?.dropped == true }
            let answer = ticket.wait(timeout: timeout, stop: stopped)
            Task { @MainActor [weak self] in self?.dismiss(prompt.id) }
            return stopped() ? .denied : answer
        }

        fileprivate func browserEditor(_ id: UUID, client: BrowserClient) -> DatabaseEditor? {
            guard let session = sessions().first(where: { $0.id == id }),
                let editor = session.editor, editor.browserGate === client.gate,
                session.browserVault === editor.vault else { return nil }
            return editor
        }

        /// The browser waits off the main thread. A switch of tabs cannot
        /// redirect this save to another database, even with the same name.
        nonisolated func savePasskey(
            _ save: any BrowserPasskeySaveProtocol, sessionID: UUID, client: BrowserClient
        ) -> Vault? {
            let ticket = BrowserTicket<Vault?>(refusal: nil)
            let stopped: @Sendable () -> Bool = { !client.gate.open || client.dropped }
            Task { @MainActor [weak self] in
                guard let self, let server = self.server, !stopped(),
                    let editor = self.browserEditor(sessionID, client: client),
                    await editor.saveBrowserPasskey(save, while: { self.server === server && !stopped() }),
                    self.server === server, !stopped(), self.browserEditor(sessionID, client: client) === editor
                else { return ticket.resolve(nil) }
                ticket.resolve(editor.vault)
            }
            let saved = ticket.wait(timeout: TimeInterval(save.remainingMs()) / 1000, stop: stopped)
            return stopped() ? nil : saved
        }

        fileprivate func saveNeeded(_ sessionID: UUID) {
            guard let session = sessions().first(where: { $0.id == sessionID }) else { return }
            session.editor?.changed()
            if session.id == targetSession()?.id { refreshAssociations() }
        }

        fileprivate func lockRequested(_ sessionID: UUID) {
            // Saves unsaved changes first, then locks (a lock never drops an edit).
            sessions().first { $0.id == sessionID }?.lockSoon()
        }

        // MARK: Manifest install

        /// Writes the browser's manifest into the folder the user picked. Replaces a
        /// manifest of the same name (KeePassXC uses the same host name).
        public func install(_ browser: NativeMessagingBrowser, into folder: URL) {
            guard let proxyURL else {
                installMessage = .failed(browser, .noProxy)
                return
            }
            do {
                try installer.install(browser, into: folder, proxy: proxyURL)
                installMessage = .installed(browser)
            } catch let error as NativeMessagingError {
                installMessage = .failed(browser, error)
            } catch {
                installMessage = .failed(browser, .writeFailed)
            }
            installedBrowsers = installer.installedBrowsers
        }

        /// Writes the manifests again through the remembered folders (the app was moved).
        public func refreshManifests() {
            guard let proxyURL else { return }
            installer.refreshAll(proxy: proxyURL)
        }
    }

    /// An unlocked database as a connection sees it.
    private struct BrowserBinding: Sendable {
        let sessionID: UUID
        let vault: Vault
        let gate: BrowserGate
    }

    /// One browser connection: which database it talks to, and its protocol state. Used by
    /// the connection's own thread only, one request after the other.
    private final class BrowserChannel: @unchecked Sendable {
        private weak var bridge: BrowserBridge?
        private let process: BrowserPeer.AskingProcess
        private let connected: BrowserConnected
        private let connection: BrowserConnection
        /// The database that answered last, with the client its questions are counted under.
        private var bound: BrowserClient?

        init?(bridge: BrowserBridge, process: BrowserPeer.AskingProcess, connected: @escaping BrowserConnected) {
            guard let made = try? BrowserConnection(vault: nil, host: LockedHost(bridge: bridge))
            else { return nil }
            self.bridge = bridge
            self.process = process
            self.connected = connected
            connection = made
        }

        func handle(_ request: Data) -> Data? {
            guard let bridge else { return nil }
            if bound?.gate.open != true { bind(bridge) }
            if let client = bound {
                if client.dropped { return nil }
                if client.gate.enter() {
                    defer { client.gate.leave() }
                    let reply = Data(connection.handle(request: request))
                    return client.dropped ? nil : reply
                }
                // Closed since `bind` looked.
                unbind(bridge)
            }
            // Without a vault: a key exchange works, the rest is "database not opened".
            return Data(connection.handle(request: request))
        }

        /// The database this connection had is closed: take the one that is open now. While
        /// a lock, tab close or quit is saving there is none: nothing may reach the vault
        /// then (an edit after the last save decision would be dropped).
        private func bind(_ bridge: BrowserBridge) {
            guard let new = onMainThread({ bridge.binding() }), new.gate.open else {
                unbind(bridge)
                return
            }
            let client = BrowserClient(
                process: process.name, processDetail: process.detail, gate: new.gate, connected: connected)
            connection.attach(
                vault: new.vault, host: BridgeHost(bridge: bridge, sessionID: new.sessionID, client: client))
            bound = client
        }

        private func unbind(_ bridge: BrowserBridge) {
            guard bound != nil else { return }
            bound = nil
            connection.attach(vault: nil, host: LockedHost(bridge: bridge))
        }
    }

    /// The host of a connection while no database is unlocked: there is nothing to allow.
    private final class LockedHost: BrowserHost, @unchecked Sendable {
        private weak var bridge: BrowserBridge?

        init(bridge: BrowserBridge) { self.bridge = bridge }

        func approvePairing(fingerprint _: String) throws -> String? { nil }
        func choosePasskey(request _: BrowserPasskeyRequest) throws -> BrowserPasskeyChoice? { nil }
        func savePasskey(save _: BrowserPasskeySave) throws -> Vault? { nil }
        func consent(kind _: BrowserConsentKind, site _: String, association _: String) throws
            -> BrowserConsent
        { .deny }
        func saveNeeded() {}
        func lockRequested() {}
        func unlockRequested() {
            Task { @MainActor [weak bridge] in bridge?.unlockRequested() }
        }
    }

    /// The `BrowserHost` of one connection. Methods run on that connection's thread.
    private final class BridgeHost: BrowserHost, @unchecked Sendable {
        private weak var bridge: BrowserBridge?
        private let sessionID: UUID
        private let client: BrowserClient

        init(bridge: BrowserBridge, sessionID: UUID, client: BrowserClient) {
            self.bridge = bridge
            self.sessionID = sessionID
            self.client = client
        }

        func approvePairing(fingerprint: String) throws -> String? {
            guard let bridge else { return nil }
            switch bridge.ask(sessionID, .pairing(fingerprint: fingerprint), client: client) {
            case .allowed(let name): return name
            case .denied, .allowedUntilLocked, .passkey: return nil
            }
        }

        func consent(
            kind: BrowserConsentKind, site: String, association: String
        ) throws -> BrowserConsent {
            guard let bridge else { return .deny }
            let mapped: BrowserRequestKind =
                switch kind {
                case .fill: .fill
                case .save: .save
                case .totp: .totp
                }
            switch bridge.ask(
                sessionID, .consent(mapped, site: site, association: association), client: client)
            {
            case .denied, .passkey: return .deny
            case .allowed: return .once
            case .allowedUntilLocked: return .untilLocked
            }
        }

        func choosePasskey(request: BrowserPasskeyRequest) throws -> BrowserPasskeyChoice? {
            guard let bridge else { return nil }
            if request.createFor != nil {
                let ready = onMainThread {
                    bridge.browserEditor(self.sessionID, client: self.client)?.canSaveBrowserPasskey()
                }
                guard ready == true else { return nil }
            }
            guard case .passkey(let choice) = bridge.ask(sessionID, .passkey(request), client: client)
            else { return nil }
            return choice
        }

        func savePasskey(save: BrowserPasskeySave) throws -> Vault? {
            bridge?.savePasskey(save, sessionID: sessionID, client: client)
        }

        func saveNeeded() {
            let id = sessionID
            Task { @MainActor [weak bridge] in bridge?.saveNeeded(id) }
        }

        func lockRequested() {
            let id = sessionID
            Task { @MainActor [weak bridge] in bridge?.lockRequested(id) }
        }

        func unlockRequested() {
            Task { @MainActor [weak bridge] in bridge?.unlockRequested() }
        }
    }

    /// Runs `body` on the main actor and waits; from the main thread itself it runs directly.
    private func onMainThread<T: Sendable>(_ body: @MainActor @Sendable () -> T) -> T {
        if Thread.isMainThread { return MainActor.assumeIsolated(body) }
        return DispatchQueue.main.sync { MainActor.assumeIsolated(body) }
    }
#endif
