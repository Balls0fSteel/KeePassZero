// The services this build can reach: who is signed in, the last versions seen, and reading
// and saving by address. The app and its AutoFill extension each make one.

import CryptoKit
import Foundation
import KPZPlatform
import Synchronization

public enum CloudService: String, Codable, Sendable, CaseIterable, Identifiable {
    case oneDrive = "onedrive"
    case dropbox
    case googleDrive = "googledrive"

    public var id: String { rawValue }

    public var name: String {
        switch self {
        case .oneDrive: "OneDrive"
        case .dropbox: "Dropbox"
        case .googleDrive: "Google Drive"
        }
    }

    /// The user chooses each file for the app on the service's own page, and the app sees no
    /// others: its top lists only those, without folders.
    public var picks: Bool { self == .googleDrive }
}

/// Someone signed in to a service. `label` is for the screen only.
public struct CloudAccount: Codable, Sendable, Hashable, Identifiable {
    public var service: CloudService
    /// The service's own ID for the account.
    public var number: String
    public var label: String

    public var id: String { service.rawValue + "/" + number }
}

/// A file or folder in a listing. `place`: the folder it is in, where the service says so.
public struct CloudItem: Sendable, Hashable, Identifiable {
    public var id: String
    public var name: String
    public var isFolder: Bool
    public var size: Int
    public var changed: Date?
    public var place: String?
}

public final class CloudStorage: CloudFiles {
    /// Those with a client ID in this build, in the order to show them.
    public let services: [CloudService]

    private let rules: [CloudService: SignInRules]
    private let web: any Web
    private let store: any AccountStore
    private let cache: FileCache
    private let access: AccessTokens
    private let pause: @Sendable (Duration) async throws -> Void
    private let states = Mutex<[URL: CloudFileState]>([:])
    private let limit = Int(FileReader().maximumSize)

    /// Nil when the build names no service. A client ID is not secret, but names whoever
    /// registered the app, so it comes from the untracked `Local.xcconfig`.
    public convenience init?(bundle: Bundle = .main) {
        func value(_ key: String) -> String? {
            let text = bundle.object(forInfoDictionaryKey: key) as? String
            return text?.isEmpty == false ? text : nil
        }
        let app = bundle.bundleIdentifier ?? ""
        var rules: [CloudService: SignInRules] = [:]
        rules[.oneDrive] = value("KPZOneDriveClientID").map { .oneDrive(clientID: $0, bundleID: app) }
        rules[.dropbox] = value("KPZDropboxAppKey").map { .dropbox(appKey: $0, bundleID: app) }
        rules[.googleDrive] = value("KPZGoogleClientID").map { .googleDrive(clientID: $0) }
        guard !rules.isEmpty else { return nil }
        self.init(
            rules: rules, web: SystemWeb(), store: KeychainAccountStore(),
            folder: .applicationSupportDirectory.appending(path: "CloudFiles", directoryHint: .isDirectory))
    }

    init(
        rules: [CloudService: SignInRules], web: any Web, store: any AccountStore, folder: URL,
        pause: @escaping @Sendable (Duration) async throws -> Void = { try await Task.sleep(for: $0) }
    ) {
        self.rules = rules
        self.services = CloudService.allCases.filter { rules[$0] != nil }
        self.web = web
        self.store = store
        self.cache = FileCache(folder: folder)
        self.access = AccessTokens(store: store, web: web)
        self.pause = pause
    }

    // MARK: Accounts

    public func accounts() async -> [CloudAccount] {
        await access.accounts().map(\.account).filter { rules[$0.service] != nil }
    }

    /// `picking`: to choose a file on the page as well, where the service `picks`.
    /// `account`: who is asked for.
    public func startSignIn(
        to service: CloudService, picking: Bool = false, as account: CloudAccount? = nil
    ) throws -> CloudSignIn {
        guard let rules = rules[service] else { throw CloudProblem.unexpected }
        let label = service.picks ? account?.label : nil
        return try rules.start(
            service, picking: picking, who: label?.contains("@") == true ? label : nil)
    }

    /// What the sign-in window came back with. Nil: the user turned back. `picked`: the
    /// address of the file the user chose there, if any.
    public func finish(_ asked: CloudSignIn, answer: URL) async throws -> (
        account: CloudAccount, picked: URL?
    )? {
        guard let rules = rules[asked.service] else { throw CloudProblem.unexpected }
        let fields = fields(of: answer)
        guard let tokens = try await rules.finish(asked, answer: fields, web: web) else { return nil }
        guard let refresh = tokens.refresh else { throw CloudProblem.signIn }
        let person = try await connect(asked.service, root: nil, own: nil) { _ in tokens.access }.person()
        let account = CloudAccount(service: asked.service, number: person.id, label: person.label)
        try await access.add(
            KeptAccount(account: account, refresh: refresh, root: person.root), tokens: tokens)
        let picked = fields["picked_file_ids"]?.split(separator: ",").first.map(String.init)
        return (account, picked.flatMap { address(of: $0, in: account) })
    }

    /// Forgets the account here in any case, and ends the access at the service when there is
    /// a connection. Files of it that are still listed ask to sign in again.
    public func signOut(_ account: CloudAccount) async throws {
        guard let rules = rules[account.service],
            let (gone, last) = try await access.remove(account.id)
        else { return }
        let web = web
        let service = connect(account.service, root: gone.root, own: nil) { fresh in
            if !fresh, let last { return last }
            return try await rules.refresh(gone.refresh, web: web).access
        }
        try? await service.signOut()
    }

    // MARK: Browsing

    /// Folders first, then files, by name. `folder` nil is the top.
    public func list(_ folder: String?, in account: CloudAccount) async throws -> [CloudItem] {
        try await service(account.id).list(folder).sorted {
            $0.isFolder != $1.isFolder
                ? $0.isFolder : $0.name.localizedStandardCompare($1.name) == .orderedAscending
        }
    }

    /// The databases of the whole account, newest first, as far as the service's search
    /// knows them.
    public func databases(in account: CloudAccount) async throws -> [CloudItem] {
        try await service(account.id).databases().filter(\.isDatabase)
            .sorted { ($0.changed ?? .distantPast) > ($1.changed ?? .distantPast) }
    }

    public func address(of file: String, in account: CloudAccount) -> URL? {
        CloudAddress.make(service: account.service.rawValue, account: account.number, file: file)
    }

    /// The name of the file at `url`, with its extension.
    public func name(of url: URL) async throws -> String {
        let (account, file) = try parts(url)
        return try await service(account).about(file).item.name
    }

    /// The service of an address and the ID of its account.
    public static func owner(of url: URL) -> (service: CloudService, account: String)? {
        guard let parts = CloudAddress.parts(url), let service = CloudService(rawValue: parts.service)
        else { return nil }
        return (service, parts.service + "/" + parts.account)
    }

    // MARK: Files

    public func read(_ url: URL) async throws -> FileSnapshot {
        do {
            return Self.snapshot(try await newest(url))
        } catch let problem as CloudProblem where problem == .offline || problem == .signIn {
            guard let seen = cache.load(url) else { throw problem }
            states.withLock { $0[url] = problem == .signIn ? .signIn : .offline }
            return Self.snapshot(seen)
        }
    }

    public func save(
        _ data: Data, to url: URL, expected: FileIdentity,
        verify: @escaping @Sendable (Data) async throws -> Void, backups: BackupPolicy?
    ) async throws -> FileIdentity {
        guard let current = cache.load(url), current.digest == expected.contentDigest else {
            throw PlatformError.fileChanged(Self.snapshot(try await newest(url)))
        }
        guard data.count <= limit else { throw CloudProblem.tooLarge }
        do { try await verify(data) } catch { throw PlatformError.verifyFailed }
        if let backups, backups.keep > 0 { try Self.back(up: current.data, with: backups) }
        let (account, file) = try parts(url)
        do {
            let now = try await service(account).replace(file, with: data, over: current.tag)
            let seen = FileCache.Seen(tag: now.tag, data: data)
            // Without this the next save or read only fetches it again.
            try? cache.save(seen, for: url)
            states.withLock { $0[url] = .fresh }
            return Self.snapshot(seen).identity
        } catch is ChangedMeanwhile {
            throw PlatformError.fileChanged(Self.snapshot(try await newest(url)))
        }
    }

    public func state(of url: URL) -> CloudFileState { states.withLock { $0[url] ?? .fresh } }

    /// The file is no longer listed: removes what was kept of it here.
    public func forget(_ url: URL) {
        cache.remove(url)
        states.withLock { $0[url] = nil }
    }

    /// Removes the copies of all files but these.
    public func keepOnly(_ urls: [URL]) { cache.keepOnly(urls) }

    // MARK: Internals

    private func newest(_ url: URL) async throws -> FileCache.Seen {
        let (account, file) = try parts(url)
        let seen = cache.load(url)
        let service = try await service(account)
        let about = try await service.about(file)
        if let seen, seen.tag == about.tag, seen.data.count == about.item.size {
            states.withLock { $0[url] = .fresh }
            return seen
        }
        let (now, data) = try await service.download(file, limit: limit, known: about)
        let fresh = FileCache.Seen(tag: now.tag, data: data)
        // Without a copy a save could not name what it replaces.
        do { try cache.save(fresh, for: url) } catch { throw PlatformError.readFailed }
        states.withLock { $0[url] = .fresh }
        return fresh
    }

    /// A save that fails for want of a connection is tried again and again: the version it
    /// would replace is backed up once.
    private static func back(up data: Data, with policy: BackupPolicy) throws {
        if let last = try? policy.store.list(key: policy.key).first,
            (try? policy.store.restore(last, key: policy.key)) == data
        {
            return
        }
        try policy.store.add(data, key: policy.key, keep: policy.keep)
    }

    private static func snapshot(_ seen: FileCache.Seen) -> FileSnapshot {
        FileSnapshot(
            data: seen.data,
            identity: FileIdentity(
                size: Int64(seen.data.count), modificationDate: nil, contentDigest: seen.digest))
    }

    private func parts(_ url: URL) throws -> (account: String, file: String) {
        guard let parts = CloudAddress.parts(url) else { throw CloudProblem.fileMissing }
        return (parts.service + "/" + parts.account, parts.file)
    }

    private func service(_ account: String) async throws -> any Service {
        guard let kept = await access.accounts().first(where: { $0.account.id == account }),
            let rules = rules[kept.account.service]
        else { throw CloudProblem.signIn }
        let access = access
        return connect(kept.account.service, root: kept.root, own: kept.account.number) { fresh in
            try await access.token(for: account, rules: rules, fresh: fresh)
        }
    }

    private func connect(
        _ service: CloudService, root: String?, own: String?,
        token: @escaping @Sendable (Bool) async throws -> String
    ) -> any Service {
        let caller = Caller(web: web, token: token, pause: pause)
        return switch service {
        case .oneDrive: OneDrive(caller: caller, own: own)
        case .dropbox: Dropbox(caller: caller, root: root)
        case .googleDrive: GoogleDrive(caller: caller)
        }
    }
}

extension CloudItem {
    public var isDatabase: Bool { !isFolder && name.lowercased().hasSuffix(".kdbx") }
}

/// The short-lived tokens, in memory only, and the accounts behind them.
actor AccessTokens {
    private struct Access {
        var token: String
        var until: ContinuousClock.Instant
    }

    private let store: any AccountStore
    private let web: any Web
    private var access: [String: Access] = [:]
    private var refreshing: [String: Task<String, any Error>] = [:]
    /// As last read. While the phone is locked the keychain refuses, but a save that runs
    /// then can still end.
    private var known: [KeptAccount] = []

    init(store: any AccountStore, web: any Web) {
        self.store = store
        self.web = web
    }

    /// Read anew each time: the app and its extension change them independently.
    func accounts() -> [KeptAccount] {
        if let now = try? store.load() { known = now }
        return known
    }

    func add(_ account: KeptAccount, tokens: Tokens) throws {
        let others = try store.load().filter { $0.account.id != account.account.id }
        try store.save(others + [account])
        keep(tokens, for: account.account.id)
    }

    /// The account that was removed, and its token while that still works.
    func remove(_ id: String) throws -> (KeptAccount, String?)? {
        let all = try store.load()
        try store.save(all.filter { $0.account.id != id })
        known.removeAll { $0.account.id == id }
        refreshing.removeValue(forKey: id)?.cancel()
        let last = access.removeValue(forKey: id).flatMap { $0.until > .now ? $0.token : nil }
        return all.first { $0.account.id == id }.map { ($0, last) }
    }

    /// One refresh at a time for each account: using the lasting token may bring a new one.
    func token(for id: String, rules: SignInRules, fresh: Bool) async throws -> String {
        if !fresh, let have = access[id], have.until > .now { return have.token }
        let task: Task<String, any Error>
        if let running = refreshing[id] {
            task = running
        } else {
            guard let account = accounts().first(where: { $0.account.id == id }) else {
                throw CloudProblem.signIn
            }
            let web = web
            task = Task {
                let tokens = try await rules.refresh(account.refresh, web: web)
                return try self.refreshed(id, tokens)
            }
            refreshing[id] = task
        }
        defer { if refreshing[id] == task { refreshing[id] = nil } }
        return try await withTaskCancellationHandler {
            try await task.value
        } onCancel: {
            task.cancel()
        }
    }

    private func refreshed(_ id: String, _ tokens: Tokens) throws -> String {
        // Signed out meanwhile: nothing brings the account back.
        guard accounts().contains(where: { $0.account.id == id }) else { throw CloudProblem.signIn }
        if let new = tokens.refresh, var all = try? store.load(),
            let index = all.firstIndex(where: { $0.account.id == id })
        {
            all[index].refresh = new
            try? store.save(all)
        }
        keep(tokens, for: id)
        return tokens.access
    }

    private func keep(_ tokens: Tokens, for id: String) {
        // Not used in its last minute.
        access[id] = Access(token: tokens.access, until: .now + .seconds(tokens.seconds - 60))
    }
}
