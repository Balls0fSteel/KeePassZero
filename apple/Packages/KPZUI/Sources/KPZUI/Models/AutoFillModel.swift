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
    /// A passkey sign-in (`PasskeyAssertionRequest`); passwords for the site are offered
    /// beside the passkeys.
    case passkey
    /// A new passkey to make and save (`PasskeyRegistrationRequest`).
    case passkeyRegistration
    /// A login the user typed elsewhere, to save (`PasswordSaveRequest`).
    case passwordSaving

    /// The request writes to the database instead of filling from it.
    var writes: Bool { self == .passkeyRegistration || self == .passwordSaving }
}

/// A passkey sign-in as the system asks for it. Not secret (the client-data hash is a
/// digest of public request data), but it names a site: never logged.
public struct PasskeyAssertionRequest: Sendable, Equatable {
    /// The relying party's id (a domain).
    public var relyingParty: String
    /// SHA-256 of the client data; signed together with the authenticator data.
    public var clientDataHash: Data
    /// Credential ids the site accepts; empty accepts any passkey of the relying party.
    public var allowedCredentials: [Data]

    public init(relyingParty: String, clientDataHash: Data, allowedCredentials: [Data] = []) {
        self.relyingParty = relyingParty
        self.clientDataHash = clientDataHash
        self.allowedCredentials = allowedCredentials
    }
}

/// A passkey registration as the system asks for it.
public struct PasskeyRegistrationRequest: Sendable, Equatable {
    public var relyingParty: String
    public var userName: String
    /// The site's id for the account (1 to 64 bytes).
    public var userHandle: Data
    public var clientDataHash: Data
    /// COSE algorithm ids the site accepts, in its order of preference.
    public var supportedAlgorithms: [Int]
    /// Credential ids the site already knows for this account: making another one in a
    /// database that holds one of them is refused.
    public var excludedCredentials: [Data]

    /// COSE ES256 (ECDSA P-256 with SHA-256), the only algorithm the core makes.
    public static let es256 = -7

    public init(
        relyingParty: String, userName: String, userHandle: Data, clientDataHash: Data,
        supportedAlgorithms: [Int], excludedCredentials: [Data] = []
    ) {
        self.relyingParty = relyingParty
        self.userName = userName
        self.userHandle = userHandle
        self.clientDataHash = clientDataHash
        self.supportedAlgorithms = supportedAlgorithms
        self.excludedCredentials = excludedCredentials
    }

    /// An empty list means the site left it out; WebAuthn then defaults to ES256 and RS256.
    var acceptsES256: Bool {
        supportedAlgorithms.isEmpty || supportedAlgorithms.contains(Self.es256)
    }
}

/// The identity of a newly saved passkey, for the system's identity store (opt-in). No
/// secret.
public struct PasskeyIdentityRecord: Sendable, Equatable {
    public var record: CredentialRecordID
    public var relyingParty: String
    public var userName: String
    public var credentialID: Data
    public var userHandle: Data
}

/// Why a request was refused or a passkey not saved, in words the user can act on. No
/// case carries a path, a name or a secret.
public enum AutoFillFailure: Sendable, Equatable {
    /// The site accepts no passkey algorithm the core makes (ES256).
    case unsupportedAlgorithm
    /// The database already holds a passkey the site listed as excluded.
    case excludedCredential
    /// A KDBX 3.1 file: the app asks before writing it as 4.1.
    case needsUpgrade
    /// The core could not make or read the passkey.
    case passkeyFailed
    /// The passkey was made but the file could not be written; the file is unchanged.
    case saveFailed(SaveFailure)
    /// Saving would run this database's key derivation (a Touch ID unlock skipped it), and
    /// it needs more memory than the extension may use, or an unusual amount of work.
    case kdfTooCostly
    /// The user closed the sheet while the passkey was being saved: nothing is handed to
    /// the site. Never shown.
    case cancelled

    /// True when the refusal is about the chosen database: another one may still serve the
    /// request (the sheet keeps "Other Database").
    public var isPerDatabase: Bool {
        switch self {
        case .excludedCredential, .needsUpgrade, .saveFailed(.needsUpgrade), .kdfTooCostly: true
        default: false
        }
    }

    /// The words while a login is being saved, where `message` speaks of a passkey.
    public var loginMessage: String {
        switch self {
        case .kdfTooCostly:
            String(localized: "Saving to this database needs more memory than AutoFill may use. Choose another database, or add the login in VaultBadger.", bundle: .module)
        case .cancelled, .unsupportedAlgorithm, .excludedCredential, .passkeyFailed:
            String(localized: "The login was not saved.", bundle: .module)
        case .needsUpgrade, .saveFailed(.needsUpgrade):
            message
        case .saveFailed(.readOnly), .saveFailed(.noWriteAccess):
            String(localized: "AutoFill cannot write to this database. Open the database file again in VaultBadger, then try again. The login was not saved.", bundle: .module)
        case .saveFailed(.fileMissing):
            String(localized: "The database file was moved or deleted. Open the database again in VaultBadger, then try again. The login was not saved.", bundle: .module)
        case .saveFailed(.otherCredentials):
            String(localized: "The database was changed elsewhere with a different password or key file. Unlock it in VaultBadger with the new password or key file, then try again. The login was not saved.", bundle: .module)
        case .saveFailed(.cannotMerge), .saveFailed(.keptWithOtherKey):
            String(localized: "The database was changed elsewhere and cannot be merged here. Open it in VaultBadger, then try again. The login was not saved.", bundle: .module)
        case .saveFailed(.cloud(let problem)):
            problem.message + " " + String(localized: "The login was not saved.", bundle: .module)
        case .saveFailed(.writeFailed), .saveFailed(.diskFull), .saveFailed(.hardwareKey):
            String(localized: "The login could not be saved. The database file is unchanged.", bundle: .module)
        }
    }

    public var message: String {
        switch self {
        case .unsupportedAlgorithm:
            String(localized: "This site asks for a kind of passkey VaultBadger cannot make. Use a password or another passkey manager for this site.", bundle: .module)
        case .excludedCredential:
            String(localized: "This database already holds a passkey for this account. Sign in with that passkey, or choose another database.", bundle: .module)
        case .kdfTooCostly:
            String(localized: "Saving to this database needs more memory than AutoFill may use. Choose another database, or use a password for this site.", bundle: .module)
        case .cancelled:
            String(localized: "The passkey was not saved.", bundle: .module)
        case .needsUpgrade, .saveFailed(.needsUpgrade):
            String(localized: "This database uses an older format. Save it once in VaultBadger, then try again.", bundle: .module)
        case .passkeyFailed:
            String(localized: "The passkey could not be made.", bundle: .module)
        case .saveFailed(.readOnly), .saveFailed(.noWriteAccess):
            String(localized: "AutoFill cannot write to this database. In VaultBadger, choose File > Open and pick the database file again (or unlock it in the Finder if it is locked there), then try again. The passkey was not saved.", bundle: .module)
        case .saveFailed(.fileMissing):
            String(localized: "The database file was moved or deleted. Open the database again in VaultBadger, then try again. The passkey was not saved.", bundle: .module)
        case .saveFailed(.otherCredentials):
            String(localized: "The database was changed elsewhere with a different password or key file. Unlock it in VaultBadger with the new password or key file, then try again. The passkey was not saved.", bundle: .module)
        case .saveFailed(.cannotMerge), .saveFailed(.keptWithOtherKey):
            String(localized: "The database was changed elsewhere and cannot be merged here. Open it in VaultBadger, then try again. The passkey was not saved.", bundle: .module)
        case .saveFailed(.cloud(let problem)):
            problem.message + " " + String(localized: "The passkey was not saved.", bundle: .module)
        case .saveFailed(.writeFailed), .saveFailed(.diskFull), .saveFailed(.hardwareKey):
            String(localized: "The passkey could not be saved. The database file is unchanged.", bundle: .module)
        }
    }
}

/// One passkey row in the extension's list. No secrets.
public struct AutoFillPasskey: Sendable, Equatable, Identifiable {
    /// The entry holding the passkey.
    public var id: String
    public var title: String
    public var userName: String
    public var relyingParty: String
    public var credentialID: Data
}

/// A group the registration page offers to keep the new passkey in.
public struct AutoFillGroup: Sendable, Equatable, Identifiable {
    public var id: String
    /// Names from the root group down, joined for display.
    public var path: String
}

/// Which passkeys a sign-in may use (pure, for tests).
enum PasskeyFilter {
    /// The passkeys of `relyingParty` (case ignored, as the core matches), limited to
    /// `allowed` credential ids when the site gave any.
    static func offered(_ passkeys: [PasskeyInfo], relyingParty: String, allowed: [Data])
        -> [PasskeyInfo]
    {
        let rp = relyingParty.lowercased()
        let allowedSet = Set(allowed)
        return passkeys.filter {
            $0.rpId.lowercased() == rp && (allowedSet.isEmpty || allowedSet.contains($0.credentialId))
        }
    }

    /// True when any passkey in `passkeys` has an id in `excluded`.
    static func holdsExcluded(_ passkeys: [PasskeyInfo], excluded: [Data]) -> Bool {
        let set = Set(excluded)
        return passkeys.contains { set.contains($0.credentialId) }
    }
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
    /// A signed passkey sign-in for `ASPasskeyAssertionCredential`.
    case passkeyAssertion(relyingParty: String, clientDataHash: Data, assertion: PasskeyAssertion)
    /// A passkey made and saved, for `ASPasskeyRegistrationCredential`; `identity` for the
    /// system's identity store (opt-in).
    case passkeyRegistration(
        relyingParty: String, clientDataHash: Data, registration: PasskeyRegistration,
        identity: PasskeyIdentityRecord)
    /// A login is in the file; `identity` for the system's identity store (opt-in), nil when
    /// the login names no site.
    case passwordSaved(identity: PasswordIdentityRecord?)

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
    /// A standard icon (`StandardIcon`).
    public var iconID = 0
    /// How well the entry matches the request; nil for no match.
    public var match: MatchLevel?

    public init(id: String, title: String, userName: String, url: String, iconID: Int = 0, match: MatchLevel?) {
        self.id = id
        self.iconID = iconID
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
        /// The entry list (or, for a registration, the page that saves the new passkey).
        case unlocked
        /// The request cannot be served (`failure` says why); Cancel reports the failure.
        case refused
    }

    public private(set) var phase: Phase = .choosing
    /// Databases the app shared (the recent list); those without shared bookmarks are left
    /// out.
    public private(set) var databases: [RecentDatabase]
    /// The database being unlocked or shown.
    public private(set) var selected: RecentDatabase?
    /// The unlock form (password, error, Touch ID button).
    public let unlockForm = UnlockModel(choosesKeys: false)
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
    /// Passkeys for the sign-in (`mode == .passkey`), in the database's order.
    public private(set) var passkeys: [AutoFillPasskey] = []
    /// The database has passkeys for the relying party, but the site named the ones it
    /// accepts and none of ours is among them (removed there, or never registered): the
    /// sheet says so instead of leaving them out without a word.
    public private(set) var hasOnlyUnacceptedPasskeys = false
    /// The sign-in being answered (`mode == .passkey`).
    public private(set) var assertion: PasskeyAssertionRequest?
    /// The registration being answered (`mode == .passkeyRegistration`).
    public private(set) var registration: PasskeyRegistrationRequest?
    /// The login being saved (`mode == .passwordSaving`).
    public private(set) var newLogin: PasswordSaveRequest?
    /// Entries of that site the new password or passkey can go to, the likeliest first.
    public private(set) var updatable: [AutoFillEntry] = []
    /// The entry that gets the new password or passkey; nil makes a new entry.
    public var updateID: String?
    /// The login is in the open database, but not yet in the file (a failed save): where it
    /// goes can no longer be changed, and a retry saves that same change.
    public private(set) var loginApplied = false
    /// Groups a new passkey or login can go to (after unlock).
    public private(set) var groups: [AutoFillGroup] = []
    /// The group the new passkey goes to; the root group unless the user picks another.
    public var groupID: String?
    /// A registration is being saved.
    public private(set) var isSaving = false
    /// Why the request was refused or the passkey not saved; shown in the sheet. Once
    /// set, Cancel reports a failure to the system instead of a user cancel.
    public private(set) var failure: AutoFillFailure?
    /// The recent list is off in the app: the extension offers no database (the list says
    /// how to turn it on).
    public let recentListOff: Bool
    /// The entry a registration made (kept so a retried save does not make another; once
    /// it exists, the group can no longer be changed).
    public private(set) var createdEntryID: String?

    /// Hands the pick to the system (set by the extension).
    @ObservationIgnored public var onComplete: (@MainActor (AutoFillResult) -> Void)?
    /// The user cancelled (set by the extension).
    @ObservationIgnored public var onCancel: (@MainActor () -> Void)?
    /// The request ended in `failure` (set by the extension): the user closed the sheet
    /// after a refusal or a failed save.
    @ObservationIgnored public var onFail: (@MainActor (AutoFillFailure) -> Void)?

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
    /// The record the system picked from its identity store: after unlocking that
    /// database, its entry is filled without the list.
    @ObservationIgnored private var target: CredentialRecordID?
    /// The file as the unlock read it: a save must find it unchanged (or merge).
    @ObservationIgnored private var fileIdentity: FileIdentity?
    /// The KDF cost of the file as the unlock read it (a registration checks it before
    /// saving, since a save after a Touch ID unlock derives once).
    @ObservationIgnored private var unlockedKdfCost: KdfCost?
    /// The request was answered (completed, cancelled or failed): nothing more is done for
    /// it, so a save that finishes after Cancel hands nothing over.
    @ObservationIgnored private var ended = false
    /// Databases whose unlock form already offered Touch ID by itself in this request.
    @ObservationIgnored private var quickUnlockOffered: Set<UUID> = []
    /// Where a registration keeps the backup of the file it replaces.
    @ObservationIgnored private let backupStore: @Sendable () -> BackupStore?

    #if os(iOS)
    public convenience init(
        index: PhoneAutoFillIndex.Snapshot, quickUnlock: any QuickUnlockStore,
        cloud: (any CloudFiles)? = nil
    ) {
        let files = SharedBookmarkFileAccess(bookmarks: BookmarkStore(), reader: FileReader(), owner: nil)
        let settings = AppSettings(recentEnabled: index.enabled, unlockDays: index.days,
                                   unlockRecords: index.dates)
        self.init(settings: settings, databases: index.items, quickUnlockStore: quickUnlock,
                  quickUnlockClient: CoreQuickUnlockClient(),
                  files: cloud.map { CloudAutoFillAccess(base: files, cloud: $0) } ?? files,
                  now: { .now },
                  // In the extension's own container: the phone has no app group.
                  backupStore: { try? BackupStore.standard() })
    }
    #endif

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
            now: { .now }, argon2Budget: { AutoFillLimits.currentArgon2Budget() },
            backupStore: { AutoFillModel.backupStore(in: container) })
    }

    /// Backups made by the extension: in the app group's container (`Backups/<database
    /// id>/`), which the app can reach too, or in the extension's own container when there
    /// is no group.
    nonisolated static func backupStore(in container: SharedContainer) -> BackupStore? {
        if let directory = container.directory {
            return BackupStore(root: directory.appending(path: "Backups", directoryHint: .isDirectory))
        }
        return try? BackupStore.standard()
    }

    init(
        settings: AppSettings, databases: [RecentDatabase], quickUnlockStore: any QuickUnlockStore,
        quickUnlockClient: any QuickUnlockClient, files: any AutoFillFileAccess,
        now: @escaping @Sendable () -> Date,
        argon2Budget: @escaping @Sendable () -> UInt64 = { AutoFillLimits.argon2MemoryBudget },
        backupStore: @escaping @Sendable () -> BackupStore? = { nil }
    ) {
        self.backupStore = backupStore
        self.settings = settings
        self.databases = settings.recentListEnabled ? databases.filter { $0.shared != nil } : []
        self.recentListOff = !settings.recentListEnabled
        self.quickUnlockStore = quickUnlockStore
        self.quickUnlockClient = quickUnlockClient
        self.files = files
        self.now = now
        self.argon2Budget = argon2Budget
        unlockForm.cancelHandler = { [weak self] in self?.cancelUnlock() }
    }

    /// True while a vault is open in this process.
    public var isUnlocked: Bool { phase == .unlocked && vault != nil }

    /// What is asked, for the line under the title ("Sign in to example.com"); nil when the
    /// request names no site. Names a site: shown, never logged.
    public var requestSummary: String? {
        switch mode {
        case .passkeyRegistration:
            guard let site = registration?.relyingParty, !site.isEmpty else { return nil }
            return String(localized: "Save a passkey for \(site)", bundle: .module)
        case .passkey:
            guard let site = assertion?.relyingParty, !site.isEmpty else { return nil }
            return String(localized: "Sign in to \(site)", bundle: .module)
        case .password:
            guard let site = requestSite else { return nil }
            return String(localized: "Sign in to \(site)", bundle: .module)
        case .oneTimeCode:
            guard let site = requestSite else { return nil }
            return String(localized: "One-time code for \(site)", bundle: .module)
        case .passwordSaving:
            guard let title = newLogin?.title, !title.isEmpty else { return nil }
            return String(localized: "Save a login for \(title)", bundle: .module)
        }
    }

    /// The host of the first site or app the request names.
    private var requestSite: String? {
        guard let service = services.first, let match = service.matchURL else { return nil }
        return URL(string: match)?.host() ?? service.identifier
    }

    /// "Other Database" is offered: more than one database, past the list, and not after a
    /// refusal that no other database can change (an unsupported passkey algorithm).
    public var showsOtherDatabase: Bool {
        guard databases.count > 1 else { return false }
        switch phase {
        case .choosing: return false
        case .refused: return selected != nil && failure?.isPerDatabase == true
        case .locked, .unlocking, .unlocked: return true
        }
    }

    // MARK: Request

    /// Starts a password or one-time-code request. With a single database it goes straight
    /// to its unlock form. `target` is the record the system picked from its identity store:
    /// its database is selected and, once unlocked, its entry filled without the list.
    public func begin(
        mode: AutoFillMode, services: [AutoFillService], target: CredentialRecordID? = nil
    ) {
        self.mode = mode
        self.services = services
        self.target = target
        fillError = nil
        failure = nil
        ended = false
        quickUnlockOffered = []
        if isUnlocked, !mode.writes {
            computeMatches()
            reloadEntries()
        } else if let target, let database = databases.first(where: { $0.id == target.database }) {
            select(database)
        } else if databases.count == 1, let only = databases.first {
            select(only)
        }
    }

    /// Starts a passkey sign-in: after unlock, the passkeys of the relying party (only
    /// those in `allowedCredentials` when the site gave any), then the site's passwords.
    /// With `target`, that entry's passkey signs in right after the unlock.
    public func beginPasskeyAssertion(
        _ request: PasskeyAssertionRequest, target: CredentialRecordID? = nil
    ) {
        assertion = request
        registration = nil
        begin(
            mode: .passkey,
            services: [AutoFillService(identifier: request.relyingParty, isURL: false)],
            target: target)
    }

    /// Starts a passkey registration. Refused at once when the site accepts no ES256 key;
    /// otherwise the user picks and unlocks a database, then a group, and the passkey is
    /// made, saved, and only then handed to the system.
    public func beginPasskeyRegistration(_ request: PasskeyRegistrationRequest) {
        registration = request
        assertion = nil
        guard request.acceptsES256 else {
            mode = .passkeyRegistration
            ended = false
            refuse(.unsupportedAlgorithm)
            return
        }
        begin(
            mode: .passkeyRegistration,
            services: [AutoFillService(identifier: request.relyingParty, isURL: false)])
    }

    /// Starts saving a login: the user picks and unlocks a database, then a new entry or the
    /// one to update. The system hears of success only once the file holds the login.
    public func beginPasswordSaving(_ request: PasswordSaveRequest) {
        newLogin = request
        assertion = nil
        registration = nil
        begin(mode: .passwordSaving, services: request.site.map { [$0] } ?? [])
    }

    /// The app remembers that `database` is opened with a hardware key (the flag lives in
    /// the shared settings; the extension never touches the key itself).
    public func needsHardwareKey(_ database: RecentDatabase) -> Bool {
        settings.hardwareKeySlot(for: database.id) != nil
    }

    /// The selected database needs its hardware key: the form says so instead of asking
    /// for a password.
    public var selectedNeedsHardwareKey: Bool {
        selected.map(needsHardwareKey) ?? false
    }

    /// The databases the list offers: nothing can be saved into one that needs a
    /// hardware key, so those are left out when the request writes.
    public var choosableDatabases: [RecentDatabase] {
        mode.writes ? databases.filter { !needsHardwareKey($0) } : databases
    }

    /// Shows the unlock form of `database`.
    public func select(_ database: RecentDatabase) {
        lock()
        selected = database
        phase = .locked
        refreshQuickUnlockButton()
        if needsHardwareKey(database) {
            unlockForm.canQuickUnlock = false
            unlockForm.show(.needsHardwareKey)
        }
    }

    /// Back to the database list (locks what is open).
    public func showDatabases() {
        lock()
        selected = nil
        phase = .choosing
    }

    /// The user cancelled the request, or closed the sheet after a failure (then the
    /// system is told the request failed). Allowed while a new passkey is being saved:
    /// the vault is locked, the system hears the request failed, and the save, if it still
    /// reaches the file (the replace is atomic), hands nothing over.
    public func cancel() {
        guard !ended else { return }
        ended = true
        let failure: AutoFillFailure? = isSaving ? .cancelled : self.failure
        newLogin = nil
        lock()
        if let failure {
            onFail?(failure)
        } else {
            onCancel?()
        }
    }

    /// Ends the request with `failure`, shown in the sheet until the user closes it.
    private func refuse(_ failure: AutoFillFailure) {
        lock()
        self.failure = failure
        phase = .refused
    }

    // MARK: Unlock

    /// Unlocks the selected database with the form's password.
    public func unlock() async {
        let password = unlockForm.password
        unlockForm.password = ""
        guard phase == .locked, let database = selected, let shared = database.shared else {
            return
        }
        guard !needsHardwareKey(database) else {
            unlockForm.show(.needsHardwareKey)
            return
        }
        let (token, generation) = begin()
        await withTaskCancellationHandler {
            do {
                let snapshot = try await files.read(shared)
                try checkCurrent(generation)
                let cost = try? kdfCost(bytes: snapshot.data)
                if let refusal = refusal(for: cost, runsKdf: true) {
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
                adopt(vault, identity: snapshot.identity, cost: cost, generation: generation)
            } catch {
                fail(error, generation: generation)
            }
        } onCancel: {
            token.cancel()
        }
    }

    /// The unlock form appeared: Touch ID is offered by itself once per database in a
    /// request, when quick unlock is available (as the app does, UX.md).
    public func unlockFormAppeared() async {
        guard phase == .locked, unlockForm.canQuickUnlock, let id = selected?.id,
            !quickUnlockOffered.contains(id)
        else { return }
        quickUnlockOffered.insert(id)
        await quickUnlock()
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
                let reason =
                    switch mode {
                    case .passkeyRegistration:
                        String(localized: "save a passkey in “\(database.displayName)”", bundle: .module)
                    case .passwordSaving:
                        String(localized: "save a login in “\(database.displayName)”", bundle: .module)
                    default: String(localized: "fill from “\(database.displayName)”", bundle: .module)
                    }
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
                let bytes = snapshot.data
                let material = envelope.material
                // The material skips the KDF only while the file keeps the seed and
                // parameters it was made for; otherwise this unlock derives like a
                // password unlock and gets the same budget.
                let skips = client.skipsKdf(bytes: bytes, material: material)
                let cost = try? kdfCost(bytes: bytes)
                if let refusal = refusal(for: cost, runsKdf: !skips) {
                    fail(refusal, generation: generation)
                    return
                }
                let vault = try await offMain {
                    try client.open(bytes: bytes, material: material, cancel: token)
                }
                adopt(vault, identity: snapshot.identity, cost: cost, generation: generation)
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
        fileIdentity = nil
        unlockedKdfCost = nil
        createdEntryID = nil
        loginApplied = false
        updatable = []
        updateID = nil
        matchLevels = [:]
        suggested = []
        others = []
        passkeys = []
        hasOnlyUnacceptedPasskeys = false
        groups = []
        groupID = nil
        searchText = ""
        fillError = nil
        failure = nil
        if phase == .unlocked { phase = .locked }
        unlockForm.reset()
        refreshQuickUnlockButton()
    }

    // MARK: Fill

    /// The value to fill for `entry`: user name and password (references resolved), or the
    /// current one-time code. Locks afterwards and passes the result to `onComplete`. In a
    /// passkey sign-in the entry rows are the site's passwords.
    public func choose(_ entry: AutoFillEntry) {
        let result = mode == .passkey ? passwordResult(entry.id) : fill(entryID: entry.id)
        guard let result else {
            fillError =
                mode == .oneTimeCode
                ? String(localized: "This entry has no one-time code.", bundle: .module)
                : String(localized: "This entry has no password to fill.", bundle: .module)
            return
        }
        finish(with: result)
    }

    /// Picks the first row of the list (Return in the search field): the first passkey in
    /// a sign-in, else the best match, else the first other entry. False when the list is
    /// empty.
    @discardableResult
    public func chooseFirst() -> Bool {
        if let passkey = passkeys.first {
            choose(passkey)
        } else if let entry = suggested.first ?? others.first {
            choose(entry)
        } else {
            return false
        }
        return true
    }

    /// Signs in with `passkey` (passkey sign-in only). Locks afterwards and passes the
    /// result to `onComplete`.
    public func choose(_ passkey: AutoFillPasskey) {
        guard let result = passkeyResult(passkey.id) else {
            fillError = String(localized: "This passkey cannot be used.", bundle: .module)
            return
        }
        finish(with: result)
    }

    /// The result for `entryID` in the current mode, without the list (the system asks for
    /// a known record while a vault is open). Nil when locked or the entry has nothing.
    public func fill(entryID: String) -> AutoFillResult? {
        guard vault != nil, isUnlocked else { return nil }
        switch mode {
        case .password: return passwordResult(entryID)
        case .oneTimeCode:
            guard let code = try? vault?.totp(id: entryID, at: now()) else { return nil }
            return .oneTimeCode(code.code)
        case .passkey: return passkeyResult(entryID)
        case .passkeyRegistration, .passwordSaving: return nil
        }
    }

    private func finish(with result: AutoFillResult) {
        guard !ended else { return }
        ended = true
        newLogin = nil
        lock()
        onComplete?(result)
    }

    private func passwordResult(_ entryID: String) -> AutoFillResult? {
        guard let vault, isUnlocked,
            let password = try? vault.resolve(id: entryID, field: "Password")
        else { return nil }
        let user = (try? vault.resolve(id: entryID, field: "UserName")) ?? Data()
        return .password(
            user: String(decoding: user, as: UTF8.self),
            password: String(decoding: password, as: UTF8.self))
    }

    /// Signs the sign-in with the passkey of `entryID`, which must be one the request
    /// allows (relying party, allowed credentials).
    private func passkeyResult(_ entryID: String) -> AutoFillResult? {
        guard let vault, isUnlocked, let request = assertion,
            offeredPasskeys().contains(where: { $0.entryId == entryID }),
            let signed = try? vault.passkeyAssert(
                entryId: entryID, clientDataHash: request.clientDataHash,
                nowUnix: now().unixSeconds)
        else { return nil }
        return .passkeyAssertion(
            relyingParty: request.relyingParty, clientDataHash: request.clientDataHash,
            assertion: signed)
    }

    private func offeredPasskeys() -> [PasskeyInfo] {
        guard let vault, let request = assertion else { return [] }
        return PasskeyFilter.offered(
            sitePasskeys(vault), relyingParty: request.relyingParty, allowed: request.allowedCredentials)
    }

    /// Every passkey of the sign-in's relying party, accepted by the site or not.
    private func sitePasskeys(_ vault: Vault) -> [PasskeyInfo] {
        guard let request = assertion else { return [] }
        return (try? vault.passkeys(rpId: request.relyingParty)) ?? []
    }

    // MARK: Registration

    /// Makes the passkey in the chosen group, saves the database safely (D11) and, only
    /// once the file holds it, hands the registration to the system. On a failure the file
    /// is unchanged, `failure` says why, and nothing is handed over: the user can try again
    /// or close the sheet (the system is then told the request failed).
    public func registerPasskey() async {
        guard mode == .passkeyRegistration, isUnlocked, !isSaving, !ended,
            let request = registration, let vault, let database = selected,
            let shared = database.shared, let identity = fileIdentity
        else { return }
        // The first save after a Touch ID unlock derives once (the core checks the stored
        // key), so the budget a password unlock had applies here too.
        guard Self.mayRunKdf(unlockedKdfCost, budget: argon2Budget()) else {
            refuse(.kdfTooCostly)
            return
        }
        isSaving = true
        failure = nil
        defer { isSaving = false }

        let entryID: String
        if let created = createdEntryID {
            entryID = created
        } else {
            let group = updateID == nil ? groupID ?? groups.first?.id : nil
            guard updateID != nil || group != nil else {
                failure = .passkeyFailed
                return
            }
            do {
                let applied = try vault.apply(
                    .createPasskey(
                        groupId: group, entryId: updateID, rpId: request.relyingParty,
                        userName: request.userName, userHandle: request.userHandle),
                    now: now())
                guard let created = updateID ?? applied.createdId else { throw VaultError.NotFound }
                entryID = created
                createdEntryID = created
            } catch {
                failure = .passkeyFailed
                return
            }
        }
        let answer: PasskeyRegistration
        do {
            answer = try vault.passkeyRegistration(entryId: entryID)
        } catch {
            failure = .passkeyFailed
            return
        }

        let result = await write(vault, identity: identity, database: database, reference: shared)
        // Locked or cancelled meanwhile (the sheet went away): nothing is handed over.
        guard self.vault === vault, phase == .unlocked, !ended else { return }
        switch result {
        case .failure(let saveFailure):
            failure = .saveFailed(saveFailure)
        case .success(let newIdentity):
            fileIdentity = newIdentity
            let record = PasskeyIdentityRecord(
                record: CredentialRecordID(database: database.id, entry: entryID),
                // The identity store matches relying parties in one canonical form.
                relyingParty: request.relyingParty.lowercased(), userName: request.userName,
                credentialID: answer.credentialId, userHandle: request.userHandle)
            finish(
                with: .passkeyRegistration(
                    relyingParty: request.relyingParty, clientDataHash: request.clientDataHash,
                    registration: answer, identity: record))
        }
    }

    /// The safe save of what was changed in `vault`, with a backup of the file it replaces.
    private func write(
        _ vault: Vault, identity: FileIdentity, database: RecentDatabase,
        reference: SharedFileReference
    ) async -> Result<FileIdentity, SaveFailure> {
        let keep = settings.backupCount
        var backups: BackupPolicy?
        if keep > 0 {
            // Backups are on but cannot be kept: no replace (as in the app).
            guard let store = backupStore() else { return .failure(.writeFailed) }
            backups = BackupPolicy(store: store, key: database.id.uuidString, keep: keep)
        }
        let budget = argon2Budget()
        return await AutoFillSaver.save(
            vault: vault, identity: identity, reference: reference, files: files, backups: backups,
            now: now(), mayMerge: { Self.mayRunKdf(of: $0, budget: budget) })
    }

    // MARK: Saving a login

    /// Puts the login into the open database, saves the file safely (D11) and, only once the
    /// file holds it, tells the system. On a failure the file is unchanged, `failure` says
    /// why, and the user can try again or close the sheet.
    public func saveLogin() async {
        guard mode == .passwordSaving, isUnlocked, !isSaving, !ended, let login = newLogin,
            let vault, let database = selected, let shared = database.shared,
            let identity = fileIdentity
        else { return }
        guard Self.mayRunKdf(unlockedKdfCost, budget: argon2Budget()) else {
            refuse(.kdfTooCostly)
            return
        }
        isSaving = true
        failure = nil
        defer { isSaving = false }

        let entryID: String
        do {
            if loginApplied, let done = updateID ?? createdEntryID {
                entryID = done
            } else if let update = updateID {
                try vault.apply(.editEntry(entryId: update, changes: login.update), now: now())
                entryID = update
            } else {
                if createdEntryID == nil {
                    guard let group = groupID ?? groups.first?.id else { throw VaultError.NotFound }
                    createdEntryID = try vault.apply(.addEntry(groupId: group), now: now()).createdId
                }
                guard let created = createdEntryID else { throw VaultError.NotFound }
                try vault.apply(.editEntry(entryId: created, changes: login.newEntry), now: now())
                entryID = created
            }
            loginApplied = true
        } catch {
            failure = .saveFailed(.writeFailed)
            return
        }
        let result = await write(vault, identity: identity, database: database, reference: shared)
        // Locked or cancelled meanwhile (the sheet went away): the system was told already.
        guard self.vault === vault, phase == .unlocked, !ended else { return }
        switch result {
        case .failure(let saveFailure):
            failure = .saveFailed(saveFailure)
        case .success(let newIdentity):
            fileIdentity = newIdentity
            finish(with: .passwordSaved(identity: login.site.map {
                PasswordIdentityRecord(
                    record: CredentialRecordID(database: database.id, entry: entryID), site: $0,
                    userName: login.userName)
            }))
        }
    }

    /// After unlocking to save a login: nothing to do when an entry already has it, else the
    /// entries it may update (same site, same user name; the best match is proposed) and the
    /// groups.
    private func prepareSaving(_ vault: Vault, login: PasswordSaveRequest) {
        guard canWrite(vault) else { return }
        computeMatches()
        let summaries = (try? vault.entries(matching: "", options: SearchOptions(hasOtp: false))) ?? []
        let matching = summaries.filter {
            matchLevels[$0.id] != nil
                && ($0.userName ?? "").caseInsensitiveCompare(login.userName) == .orderedSame
        }.map {
            AutoFillEntry(
                id: $0.id, title: $0.title ?? "", userName: $0.userName ?? "", url: $0.url ?? "",
                match: matchLevels[$0.id])
        }
        // An entry with only a passkey can take the password, but never before one that has one.
        let hasPassword = Set(summaries.filter(\.hasPassword).map(\.id))
        let ranked = AutoFillRanking.split(matching).suggested
        updatable = ranked.filter { hasPassword.contains($0.id) }
            + ranked.filter { !hasPassword.contains($0.id) }
        let known = updatable.contains {
            (try? vault.resolve(id: $0.id, field: "Password")) == Data(login.password.utf8)
        }
        if known {
            finish(with: .passwordSaved(identity: nil))
            return
        }
        updateID = updatable.first?.id
        listGroups(vault)
    }

    /// Refuses the request when this database cannot be written from here.
    private func canWrite(_ vault: Vault) -> Bool {
        if (try? vault.info().needsUpgrade) == true {
            refuse(.needsUpgrade)
            return false
        }
        // A save may derive the key once.
        if !Self.mayRunKdf(unlockedKdfCost, budget: argon2Budget()) {
            refuse(.kdfTooCostly)
            return false
        }
        return true
    }

    private func listGroups(_ vault: Vault) {
        let all = (try? vault.groups()) ?? []
        groups = all.filter { !$0.isRecycleBin && !$0.inRecycleBin }.map {
            AutoFillGroup(id: $0.id, path: $0.path.joined(separator: " › "))
        }
        let root = try? vault.info().rootGroupId
        groupID = groups.first { $0.id == root }?.id ?? groups.first?.id
    }

    /// After unlocking for a registration: refuse what cannot be saved here, else list the
    /// groups.
    private func prepareRegistration(_ vault: Vault, request: PasskeyRegistrationRequest) {
        guard canWrite(vault) else { return }
        let existing = (try? vault.passkeys(rpId: request.relyingParty)) ?? []
        if PasskeyFilter.holdsExcluded(existing, excluded: request.excludedCredentials) {
            refuse(.excludedCredential)
            return
        }
        listLogins(vault, for: request)
        listGroups(vault)
    }

    /// The site's logins that can take the passkey: an entry holds one at most. The login with
    /// the same user name is proposed, so an account stays one entry; the others can be chosen
    /// (a site may show another name for the account).
    private func listLogins(_ vault: Vault, for request: PasskeyRegistrationRequest) {
        let matches = (try? vault.matchUrl(
            url: "https://\(request.relyingParty)", options: MatchOptions())) ?? []
        matchLevels = AutoFillRanking.bestLevels([matches])
        let summaries = (try? vault.entries(matching: "", options: SearchOptions(hasOtp: false))) ?? []
        let logins = summaries.filter { matchLevels[$0.id] != nil && $0.hasPassword && !$0.hasPasskey }
            .map {
                AutoFillEntry(
                    id: $0.id, title: $0.title ?? "", userName: $0.userName ?? "", url: $0.url ?? "",
                    match: matchLevels[$0.id])
            }
        let sameUser = { (entry: AutoFillEntry) in
            !request.userName.isEmpty
                && entry.userName.caseInsensitiveCompare(request.userName) == .orderedSame
        }
        let ranked = AutoFillRanking.split(logins).suggested
        updatable = ranked.filter(sameUser) + ranked.filter { !sameUser($0) }
        updateID = updatable.first(where: sameUser)?.id
    }

    /// False when a file's key derivation is not to be run in the extension (an unusual
    /// cost, or Argon2 memory above the budget): such a file is not merged here.
    nonisolated private static func mayRunKdf(of bytes: Data, budget: UInt64) -> Bool {
        mayRunKdf(try? kdfCost(bytes: bytes), budget: budget)
    }

    /// The same for a cost already read; an unknown cost (nil) is left to the core.
    nonisolated static func mayRunKdf(_ cost: KdfCost?, budget: UInt64) -> Bool {
        guard let cost else { return true }
        if cost.unusual { return false }
        return cost.family == .aesKdf || cost.memoryBytes <= budget
    }

    // MARK: Internals

    /// The reason not to unlock this file here, or nil to go on. An unusual cost is
    /// refused for both kinds of unlock; Argon2 memory above the budget only when the
    /// unlock runs the KDF (a password, or Touch ID material the file's KDF no longer
    /// matches).
    private func refusal(for cost: KdfCost?, runsKdf: Bool) -> UnlockFailure? {
        guard let cost else { return nil }
        if cost.unusual { return .unlockInApp }
        if runsKdf, cost.family != .aesKdf, cost.memoryBytes > argon2Budget() {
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

    private func adopt(
        _ vault: Vault, identity: FileIdentity, cost: KdfCost?, generation: Int
    ) {
        guard isCurrent(generation) else {
            vault.lock()
            return
        }
        cancelToken = nil
        self.vault = vault
        fileIdentity = identity
        unlockedKdfCost = cost
        phase = .unlocked
        unlockForm.reset()
        if mode == .passkeyRegistration, let registration {
            prepareRegistration(vault, request: registration)
            return
        }
        if mode == .passwordSaving, let newLogin {
            prepareSaving(vault, login: newLogin)
            return
        }
        computeMatches()
        reloadEntries()
        fillTarget()
    }

    /// The system picked a record from its identity store: fill it now, or say why not and
    /// leave the list.
    private func fillTarget() {
        guard let target, let selected, target.database == selected.id else { return }
        self.target = nil
        if let result = fill(entryID: target.entry) {
            finish(with: result)
        } else {
            fillError = String(localized: "The chosen login is no longer in this database.", bundle: .module)
        }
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
        guard let vault, !mode.writes else {
            suggested = []
            others = []
            passkeys = []
            hasOnlyUnacceptedPasskeys = false
            return
        }
        let options = SearchOptions(hasOtp: mode == .oneTimeCode)
        let summaries = (try? vault.entries(matching: searchText, options: options)) ?? []
        let rows = summaries.filter { mode == .oneTimeCode ? $0.hasOtp : $0.hasPassword }.map {
            AutoFillEntry(
                id: $0.id, title: $0.title ?? "", userName: $0.userName ?? "", url: $0.url ?? "",
                iconID: Int($0.iconId ?? 0), match: matchLevels[$0.id])
        }
        (suggested, others) = AutoFillRanking.split(rows)
        guard mode == .passkey else {
            passkeys = []
            hasOnlyUnacceptedPasskeys = false
            return
        }
        // A sign-in lists the site's passwords below its passkeys; the rest only on search.
        if searchText.isEmpty { others = [] }
        let titles = Dictionary(
            summaries.map { ($0.id, $0.title ?? "") }, uniquingKeysWith: { first, _ in first })
        let shown = Set(summaries.map(\.id))
        let offered = offeredPasskeys()
        hasOnlyUnacceptedPasskeys = offered.isEmpty && !sitePasskeys(vault).isEmpty
        passkeys = offered.filter { searchText.isEmpty || shown.contains($0.entryId) }
            .map {
                AutoFillPasskey(
                    id: $0.entryId, title: titles[$0.entryId] ?? "", userName: $0.userName,
                    relyingParty: $0.rpId, credentialID: $0.credentialId)
            }
    }
}
