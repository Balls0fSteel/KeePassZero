// The AutoFill extension's model (M6): choose a database from the shared recent list,
// unlock it (Touch ID quick unlock first, D20; password second), then pick an entry ranked
// by how well its URLs match the site or app asking, and hand back a password or a
// one-time code. The vault is opened read-only for fills and locked when the sheet goes.
// The extension target only hosts this model and its view (`AutoFillView`).

import Foundation
import KPZCore
import KPZPlatform
import Observation

/// What the system asked the extension for.
public enum AutoFillMode: Sendable, Equatable {
    case password
    case oneTimeCode
}

/// A site or app the request is for, as the system names it.
public struct AutoFillService: Sendable, Equatable {
    /// A domain (`example.com`) or a URL (`https://login.example.com/path`).
    public var identifier: String
    /// True when `identifier` is a URL, false when it is a domain.
    public var isURL: Bool

    public init(identifier: String, isURL: Bool) {
        self.identifier = identifier
        self.isURL = isURL
    }

    /// The URL the core's matcher takes (`Vault.matchUrl`): a domain becomes
    /// `https://<domain>/`.
    var matchURL: String? {
        let trimmed = identifier.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return nil }
        if isURL || trimmed.contains("://") { return trimmed }
        return "https://\(trimmed)/"
    }
}

/// What the user picked, for the extension to hand to the system. Holds secrets: keep it
/// only until it is handed over; it prints redacted.
public enum AutoFillResult: Sendable, Equatable, CustomStringConvertible,
    CustomDebugStringConvertible
{
    case password(user: String, password: String)
    case oneTimeCode(String)

    public var description: String { "AutoFillResult(redacted)" }
    public var debugDescription: String { description }
}

/// One entry row in the extension's list. No secrets (title, user name, URL as the list
/// in the app shows them).
public struct AutoFillEntry: Sendable, Equatable, Identifiable {
    public var id: String
    public var title: String
    public var userName: String
    public var url: String
    /// How well the entry matches the request; nil for no match.
    public var match: MatchLevel?

    public init(id: String, title: String, userName: String, url: String, match: MatchLevel?) {
        self.id = id
        self.title = title
        self.userName = userName
        self.url = url
        self.match = match
    }
}

/// Ranking of entries against the request (pure, for tests).
enum AutoFillRanking {
    /// Smaller is better.
    static func rank(_ level: MatchLevel) -> Int {
        switch level {
        case .exact: 0
        case .host: 1
        case .domain: 2
        }
    }

    /// The best level per entry over all `matches` lists (one per service identifier).
    static func bestLevels(_ matches: [[UrlMatch]]) -> [String: MatchLevel] {
        var best: [String: MatchLevel] = [:]
        for list in matches {
            for match in list {
                if let known = best[match.entryId], rank(known) <= rank(match.level) { continue }
                best[match.entryId] = match.level
            }
        }
        return best
    }

    /// Splits `entries` into the suggested ones (matching, best first, then by title) and
    /// the others (by title).
    static func split(_ entries: [AutoFillEntry]) -> (
        suggested: [AutoFillEntry], others: [AutoFillEntry]
    ) {
        func byTitle(_ a: AutoFillEntry, _ b: AutoFillEntry) -> Bool {
            let order = a.title.localizedStandardCompare(b.title)
            return order == .orderedSame ? a.id < b.id : order == .orderedAscending
        }
        let suggested = entries.filter { $0.match != nil }.sorted { a, b in
            let ra = rank(a.match!), rb = rank(b.match!)
            return ra == rb ? byTitle(a, b) : ra < rb
        }
        let others = entries.filter { $0.match == nil }.sorted(by: byTitle)
        return (suggested, others)
    }
}

/// The extension's memory budget for running a key derivation (password unlock).
public enum AutoFillLimits {
    /// The most Argon2 memory a password unlock in the extension runs. Measured on the
    /// development Mac (docs/work/m6-autofill.md): an unlock costs about the Argon2 memory
    /// plus a few MiB. The core's default for new databases (64 MiB) fits.
    public static let argon2MemoryBudget: UInt64 = 128 * 1024 * 1024

    /// The budget now: `argon2MemoryBudget`, or half of what is left before the process's
    /// memory limit when the system sets one and that is smaller.
    static func currentArgon2Budget() -> UInt64 {
        guard let remaining = ProcessMemory.limitRemaining() else { return argon2MemoryBudget }
        return min(argon2MemoryBudget, remaining / 2)
    }
}

/// How the extension reads a database the app shared (`RecentDatabase.shared`).
protocol AutoFillFileAccess: Sendable {
    func read(_ reference: SharedFileReference) async throws -> FileSnapshot
}

/// The real access: the shared bookmarks, resolved relative to the app group's owner file.
struct SharedBookmarkFileAccess: AutoFillFileAccess {
    var bookmarks: BookmarkStore
    var reader: FileReader
    var owner: URL?

    func read(_ reference: SharedFileReference) async throws -> FileSnapshot {
        let reader = reader
        return try await bookmarks.withSharedAccess(to: reference, owner: owner) { url in
            try await reader.read(url)
        }
    }
}

/// The extension's state: one database at a time, one vault at most.
@MainActor
@Observable
public final class AutoFillModel {
    public enum Phase: Sendable, Equatable {
        /// The list of databases.
        case choosing
        /// The unlock form of `selected`.
        case locked
        /// A key derivation or Touch ID prompt runs.
        case unlocking
        /// The entry list.
        case unlocked
    }

    public private(set) var phase: Phase = .choosing
    /// Databases the app shared (the recent list); those without shared bookmarks are left
    /// out.
    public private(set) var databases: [RecentDatabase]
    /// The database being unlocked or shown.
    public private(set) var selected: RecentDatabase?
    /// The unlock form (password, error, Touch ID button).
    public let unlockForm = UnlockModel()
    /// What the request asks for.
    public private(set) var mode: AutoFillMode = .password
    /// The sites or apps the request is for.
    public private(set) var services: [AutoFillService] = []
    /// Filters the entry list (title, user name, URL, notes, tags).
    public var searchText: String = "" {
        didSet { if searchText != oldValue { reloadEntries() } }
    }
    /// Entries matching the request, best first.
    public private(set) var suggested: [AutoFillEntry] = []
    /// The other entries that can fill this request.
    public private(set) var others: [AutoFillEntry] = []
    /// Set when filling failed after the pick (the field could not be read).
    public private(set) var fillError: String?

    /// Hands the pick to the system (set by the extension).
    @ObservationIgnored public var onComplete: (@MainActor (AutoFillResult) -> Void)?
    /// The user cancelled (set by the extension).
    @ObservationIgnored public var onCancel: (@MainActor () -> Void)?

    @ObservationIgnored private let settings: AppSettings
    @ObservationIgnored private let quickUnlockStore: any QuickUnlockStore
    @ObservationIgnored private let quickUnlockClient: any QuickUnlockClient
    @ObservationIgnored private let files: any AutoFillFileAccess
    @ObservationIgnored private let now: @Sendable () -> Date
    @ObservationIgnored private let argon2Budget: @Sendable () -> UInt64
    @ObservationIgnored private var vault: Vault?
    @ObservationIgnored private var cancelToken: CancelToken?
    @ObservationIgnored private var attempt = 0
    /// Matches for the current request, computed once per unlock.
    @ObservationIgnored private var matchLevels: [String: MatchLevel] = [:]

    /// The extension's model over the app group's shared settings and recent list.
    public convenience init(container: SharedContainer, quickUnlock: any QuickUnlockStore) {
        let settings = AppSettings(defaults: container.defaults)
        let recents = RecentDatabases(defaults: container.defaults)
        self.init(
            settings: settings, databases: recents.items, quickUnlockStore: quickUnlock,
            quickUnlockClient: CoreQuickUnlockClient(),
            files: SharedBookmarkFileAccess(
                bookmarks: BookmarkStore(), reader: FileReader(),
                owner: container.bookmarkOwnerFile()),
            now: { .now }, argon2Budget: { AutoFillLimits.currentArgon2Budget() })
    }

    init(
        settings: AppSettings, databases: [RecentDatabase], quickUnlockStore: any QuickUnlockStore,
        quickUnlockClient: any QuickUnlockClient, files: any AutoFillFileAccess,
        now: @escaping @Sendable () -> Date,
        argon2Budget: @escaping @Sendable () -> UInt64 = { AutoFillLimits.argon2MemoryBudget }
    ) {
        self.settings = settings
        self.databases = settings.recentListEnabled ? databases.filter { $0.shared != nil } : []
        self.quickUnlockStore = quickUnlockStore
        self.quickUnlockClient = quickUnlockClient
        self.files = files
        self.now = now
        self.argon2Budget = argon2Budget
        unlockForm.cancelHandler = { [weak self] in self?.cancelUnlock() }
    }

    /// True while a vault is open in this process.
    public var isUnlocked: Bool { phase == .unlocked && vault != nil }

    // MARK: Request

    /// Starts a request. With a single database it goes straight to its unlock form.
    public func begin(mode: AutoFillMode, services: [AutoFillService]) {
        self.mode = mode
        self.services = services
        fillError = nil
        if isUnlocked {
            computeMatches()
            reloadEntries()
        } else if databases.count == 1, let only = databases.first {
            select(only)
        }
    }

    /// Shows the unlock form of `database`.
    public func select(_ database: RecentDatabase) {
        lock()
        selected = database
        phase = .locked
        refreshQuickUnlockButton()
    }

    /// Back to the database list (locks what is open).
    public func showDatabases() {
        lock()
        selected = nil
        phase = .choosing
    }

    /// The user cancelled the request.
    public func cancel() {
        lock()
        onCancel?()
    }

    // MARK: Unlock

    /// Unlocks the selected database with the form's password.
    public func unlock() async {
        let password = unlockForm.password
        unlockForm.password = ""
        guard phase == .locked, let database = selected, let shared = database.shared else {
            return
        }
        let (token, generation) = begin()
        await withTaskCancellationHandler {
            do {
                let snapshot = try await files.read(shared)
                try checkCurrent(generation)
                if let refusal = refusal(for: snapshot.data, quick: false) {
                    fail(refusal, generation: generation)
                    return
                }
                var keyData: Data?
                if let keyFile = database.sharedKeyFile {
                    keyData = try await files.read(keyFile).data
                    try checkCurrent(generation)
                }
                let credentials = Credentials(
                    password: password.isEmpty && keyData != nil ? nil : Data(password.utf8),
                    keyFile: keyData)
                let bytes = snapshot.data
                let vault = try await offMain {
                    try Vault.open(bytes: bytes, credentials: credentials, cancel: token)
                }
                adopt(vault, generation: generation)
            } catch {
                fail(error, generation: generation)
            }
        } onCancel: {
            token.cancel()
        }
    }

    /// Unlocks the selected database with Touch ID (D20). The material's expiry counts
    /// from the last full unlock in the app; the extension never renews or stores it.
    public func quickUnlock() async {
        guard phase == .locked, unlockForm.canQuickUnlock, let database = selected,
            let shared = database.shared
        else { return }
        let (token, generation) = begin()
        let client = quickUnlockClient
        await withTaskCancellationHandler {
            do {
                let reason = String(localized: "fill from “\(database.displayName)”", bundle: .module)
                let blob = try await quickUnlockStore.load(for: database.id, reason: reason)
                try checkCurrent(generation)
                guard let envelope = QuickUnlockEnvelope(blob),
                    !envelope.isExpired(at: now(), days: settings.quickUnlockDays)
                else {
                    fail(.quickUnlockExpired, generation: generation)
                    return
                }
                let snapshot = try await files.read(shared)
                try checkCurrent(generation)
                if let refusal = refusal(for: snapshot.data, quick: true) {
                    fail(refusal, generation: generation)
                    return
                }
                let bytes = snapshot.data
                let material = envelope.material
                let vault = try await offMain {
                    try client.open(bytes: bytes, material: material, cancel: token)
                }
                adopt(vault, generation: generation)
            } catch VaultError.WrongKey {
                fail(.quickUnlockFailed, generation: generation)
            } catch PlatformError.notFound {
                fail(.quickUnlockFailed, generation: generation)
            } catch PlatformError.unavailable {
                fail(.quickUnlockFailed, generation: generation)
            } catch {
                fail(error, generation: generation)
            }
        } onCancel: {
            token.cancel()
        }
    }

    /// Cancels a running unlock.
    public func cancelUnlock() {
        guard phase == .unlocking else { return }
        endAttempt()
        phase = .locked
        unlockForm.isBusy = false
        unlockForm.show(nil)
    }

    /// Drops the vault and every value read from it. The extension calls it when its sheet
    /// goes away (`viewWillDisappear`) and after each fill.
    public func lock() {
        if phase == .unlocking { cancelUnlock() }
        endAttempt()
        vault?.lock()
        vault = nil
        matchLevels = [:]
        suggested = []
        others = []
        searchText = ""
        fillError = nil
        if phase == .unlocked { phase = .locked }
        unlockForm.reset()
        refreshQuickUnlockButton()
    }

    // MARK: Fill

    /// The value to fill for `entry`: user name and password (references resolved), or the
    /// current one-time code. Locks afterwards and passes the result to `onComplete`.
    public func choose(_ entry: AutoFillEntry) {
        guard let result = fill(entryID: entry.id) else {
            fillError = String(localized: "This entry has nothing to fill.", bundle: .module)
            return
        }
        lock()
        onComplete?(result)
    }

    /// The result for `entryID` in the current mode, without the list (the system asks for
    /// a known record while a vault is open). Nil when locked or the entry has nothing.
    public func fill(entryID: String) -> AutoFillResult? {
        guard let vault, isUnlocked else { return nil }
        switch mode {
        case .password:
            guard let password = try? vault.resolve(id: entryID, field: "Password") else {
                return nil
            }
            let user = (try? vault.resolve(id: entryID, field: "UserName")) ?? Data()
            return .password(
                user: String(decoding: user, as: UTF8.self),
                password: String(decoding: password, as: UTF8.self))
        case .oneTimeCode:
            guard let code = try? vault.totp(id: entryID, at: now()) else { return nil }
            return .oneTimeCode(code.code)
        }
    }

    // MARK: Internals

    /// The reason not to run this file's key derivation here, or nil to go on. An unusual
    /// cost is refused for both kinds of unlock; Argon2 memory above the budget only for a
    /// password (quick unlock normally skips the KDF with the stored transformed key).
    private func refusal(for bytes: Data, quick: Bool) -> UnlockFailure? {
        guard let cost = try? kdfCost(bytes: bytes) else { return nil }
        if cost.unusual { return .unlockInApp }
        if !quick, cost.family != .aesKdf, cost.memoryBytes > argon2Budget() {
            return .unlockInApp
        }
        return nil
    }

    private func begin() -> (CancelToken, Int) {
        endAttempt()
        let token = CancelToken()
        cancelToken = token
        phase = .unlocking
        unlockForm.isBusy = true
        unlockForm.show(nil)
        fillError = nil
        return (token, attempt)
    }

    private func endAttempt() {
        attempt += 1
        cancelToken?.cancel()
        cancelToken = nil
    }

    private func isCurrent(_ generation: Int) -> Bool {
        generation == attempt && phase == .unlocking && !Task.isCancelled
    }

    private func checkCurrent(_ generation: Int) throws {
        guard isCurrent(generation) else { throw CancellationError() }
    }

    private func adopt(_ vault: Vault, generation: Int) {
        guard isCurrent(generation) else {
            vault.lock()
            return
        }
        cancelToken = nil
        self.vault = vault
        phase = .unlocked
        unlockForm.reset()
        computeMatches()
        reloadEntries()
    }

    private func fail(_ failure: UnlockFailure, generation: Int) {
        guard generation == attempt, phase == .unlocking else { return }
        endAttempt()
        phase = .locked
        unlockForm.isBusy = false
        unlockForm.show(failure)
        refreshQuickUnlockButton()
    }

    private func fail(_ error: any Error, generation: Int) {
        guard generation == attempt, phase == .unlocking else { return }
        let failure: UnlockFailure? =
            if let error = error as? PlatformError, error == .accessDenied {
                .openInAppFirst
            } else {
                UnlockFailure.from(error)
            }
        endAttempt()
        phase = .locked
        unlockForm.isBusy = false
        unlockForm.show(failure)
        refreshQuickUnlockButton()
    }

    /// Touch ID is offered when quick unlock is on for the database, material is stored and
    /// not expired, and this process can reach it.
    private func refreshQuickUnlockButton() {
        guard let selected, quickUnlockStore.isAvailable, quickUnlockClient.isSupported,
            let storedAt = settings.quickUnlockFullUnlockDate(for: selected.id)
        else {
            unlockForm.canQuickUnlock = false
            return
        }
        unlockForm.canQuickUnlock = !quickUnlockIsExpired(
            storedAt: storedAt, now: now(), days: settings.quickUnlockDays)
    }

    private func computeMatches() {
        guard let vault else {
            matchLevels = [:]
            return
        }
        let lists = services.compactMap(\.matchURL).map {
            (try? vault.matchUrl(url: $0, options: MatchOptions())) ?? []
        }
        matchLevels = AutoFillRanking.bestLevels(lists)
    }

    private func reloadEntries() {
        guard let vault else {
            suggested = []
            others = []
            return
        }
        let options = SearchOptions(hasOtp: mode == .oneTimeCode)
        let summaries = (try? vault.entries(matching: searchText, options: options)) ?? []
        let rows = summaries.filter { mode == .oneTimeCode ? $0.hasOtp : $0.hasPassword }.map {
            AutoFillEntry(
                id: $0.id, title: $0.title ?? "", userName: $0.userName ?? "", url: $0.url ?? "",
                match: matchLevels[$0.id])
        }
        (suggested, others) = AutoFillRanking.split(rows)
    }
}
