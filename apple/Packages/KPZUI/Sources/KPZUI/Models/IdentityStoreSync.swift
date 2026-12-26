// The opt-in identity store (M6, part D): site names and user names of entries, and passkey
// ids, handed to the system's credential identity store so AutoFill can suggest a login
// before the database is unlocked. Never a password, a one-time-code seed, a title, a URL
// path beyond what the entry's own URL says, a note or a file path (SECURITY_DESIGN.md,
// AutoFill).
//
// Persistence. The system store has no "replace the identities of one database" call: every
// replace swaps the whole set the app handed over. So the app keeps, per database id, the
// list of identity records from that database's last unlock or save, in the same defaults
// as the settings (the shared container's when there is one, else the standard ones, so the
// data stays in the app's own container). Each update changes one database's part, then
// pushes the union of all parts. A locked database keeps its part: its identities stay
// offered (that is the point). The parts are personal data (site and user names), so they
// are never logged. Turning the setting off removes everything from the system store and
// deletes the parts; removing a database from the recent list (by hand or trimmed off its
// end), or turning the recent list off, drops its part, and a database not in the recent
// list (still open in a tab) never gets one back: AutoFill reaches databases only through
// that list.

import AuthenticationServices
import Foundation
import KPZCore
import KPZPlatform
import OSLog

/// What kind of credential an identity offers.
enum IdentityKind: String, Codable, Sendable {
    case password, oneTimeCode, passkey
}

/// One identity of one database, as remembered and as handed to the system. Holds the
/// service (site), the user name and ids only.
struct IdentityRecord: Codable, Hashable, Sendable {
    var entryId: String
    var kind: IdentityKind
    var service: String
    var userName: String
    var credentialId: Data?
    var userHandle: Data?

    init(
        entryId: String, kind: IdentityKind, service: String, userName: String,
        credentialId: Data? = nil, userHandle: Data? = nil
    ) {
        self.entryId = entryId
        self.kind = kind
        self.service = service
        self.userName = userName
        self.credentialId = credentialId
        self.userHandle = userHandle
    }

    init(_ identity: CredentialIdentity) {
        entryId = identity.entryId
        service = identity.service
        userName = identity.userName
        credentialId = identity.credentialId
        userHandle = identity.userHandle
        kind =
            switch identity.kind {
            case .password: .password
            case .oneTimeCode: .oneTimeCode
            case .passkey: .passkey
            }
    }
}

/// An identity with the database it belongs to.
struct StoredIdentity: Hashable, Sendable {
    var database: UUID
    var record: IdentityRecord

    var recordIdentifier: String {
        CredentialRecordID(database: database, entry: record.entryId).string
    }
}

/// The system's identity store, or a fake.
protocol IdentityStoring: Sendable {
    /// True when the user turned our AutoFill extension on.
    func isEnabled() async -> Bool
    /// Replaces everything this app handed over before.
    func replaceAll(_ identities: [StoredIdentity]) async throws
    func removeAll() async throws
}

/// `ASCredentialIdentityStore.shared`.
struct SystemIdentityStore: IdentityStoring {
    func isEnabled() async -> Bool {
        await ASCredentialIdentityStore.shared.state().isEnabled
    }

    func replaceAll(_ identities: [StoredIdentity]) async throws {
        try await ASCredentialIdentityStore.shared.replaceCredentialIdentities(
            identities.compactMap(IdentityMapping.identity))
    }

    func removeAll() async throws {
        try await ASCredentialIdentityStore.shared.removeAllCredentialIdentities()
    }
}

enum IdentityMapping {
    /// The service identifier for a site as the entry names it: a bare host is a domain,
    /// anything with a scheme is a URL, a host with a path gets https.
    static func serviceIdentifier(_ service: String) -> ASCredentialServiceIdentifier? {
        let text = service.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !text.isEmpty else { return nil }
        if text.contains("://") { return ASCredentialServiceIdentifier(identifier: text, type: .URL) }
        if text.contains("/") || text.contains("?") || text.contains("#") {
            return ASCredentialServiceIdentifier(identifier: "https://" + text, type: .URL)
        }
        return ASCredentialServiceIdentifier(identifier: text, type: .domain)
    }

    /// The system identity for `stored`; nil when it has no site (nothing to match).
    static func identity(_ stored: StoredIdentity) -> (any ASCredentialIdentity)? {
        let record = stored.record
        guard let service = serviceIdentifier(record.service) else { return nil }
        let id = stored.recordIdentifier
        switch record.kind {
        case .password:
            return ASPasswordCredentialIdentity(
                serviceIdentifier: service, user: record.userName, recordIdentifier: id)
        case .oneTimeCode:
            return ASOneTimeCodeCredentialIdentity(
                serviceIdentifier: service, label: record.userName, recordIdentifier: id)
        case .passkey:
            guard let credentialId = record.credentialId, let userHandle = record.userHandle
            else { return nil }
            return ASPasskeyCredentialIdentity(
                relyingPartyIdentifier: service.identifier, userName: record.userName,
                credentialID: credentialId, userHandle: userHandle, recordIdentifier: id)
        }
    }
}

/// Keeps the system's identity store in step with the unlocked databases while the
/// setting is on.
@MainActor
final class IdentityStoreSync {
    /// The defaults key for the per-database parts (also `AppSettings.Key`).
    static let recordsKey = AppSettings.Key.identityStoreRecords.rawValue

    var store: any IdentityStoring
    /// True when the database is in the recent list (set by `AppModel`). Without it no
    /// database is (AutoFill could not open it).
    var isInRecentList: @MainActor (UUID) -> Bool = { _ in false }
    private let settings: AppSettings
    private(set) var parts: [UUID: [IdentityRecord]]
    private var tail: Task<Void, Never>?
    private let log = Logger(subsystem: "KeePassZero", category: "identity-store")

    init(settings: AppSettings, store: any IdentityStoring = SystemIdentityStore()) {
        self.settings = settings
        self.store = store
        var parts: [UUID: [IdentityRecord]] = [:]
        if let data = settings.storage.data(forKey: Self.recordsKey),
            let table = try? JSONDecoder().decode([String: [IdentityRecord]].self, from: data)
        {
            for (key, records) in table {
                if let id = UUID(uuidString: key) { parts[id] = records }
            }
        }
        self.parts = parts
    }

    /// Replaces `database`'s part with `identities` (after an unlock, a save or a merge)
    /// and pushes the union. Does nothing while the setting or the recent list is off, or
    /// when the database is not in the recent list.
    func update(database: UUID, identities: [CredentialIdentity]) {
        guard settings.identityStoreEnabled, settings.recentListEnabled,
            isInRecentList(database)
        else { return }
        parts[database] = identities.map(IdentityRecord.init)
        persist()
        schedule(.replace)
    }

    /// Drops `database`'s part (removed from the recent list).
    func forget(database: UUID) {
        guard parts.removeValue(forKey: database) != nil else { return }
        persist()
        if settings.identityStoreEnabled { schedule(.replace) }
    }

    /// Removes everything from the system store and deletes every part (setting turned
    /// off, recent list turned off).
    func removeAll() {
        parts = [:]
        persist()
        schedule(.removeAll)
    }

    /// True when anything is remembered.
    var hasParts: Bool { !parts.isEmpty }

    /// Waits for the pushes started so far (tests).
    func flush() async { await tail?.value }

    /// Every identity remembered, all databases.
    var union: [StoredIdentity] {
        parts.sorted { $0.key.uuidString < $1.key.uuidString }.flatMap { id, records in
            records.map { StoredIdentity(database: id, record: $0) }
        }
    }

    private enum Push { case replace, removeAll }

    /// Pushes run one after another; each takes its snapshot when it runs, so the last
    /// one always reflects the latest state. A failure is logged without content and
    /// never blocks anything.
    private func schedule(_ push: Push) {
        let previous = tail
        tail = Task { [weak self] in
            await previous?.value
            guard let self else { return }
            let store = self.store
            do {
                switch push {
                case .removeAll:
                    try await store.removeAll()
                case .replace:
                    guard await store.isEnabled() else { return }
                    try await store.replaceAll(self.union)
                }
            } catch {
                self.log.error(
                    "identity store update failed, code \((error as NSError).code, privacy: .public)"
                )
            }
        }
    }

    private func persist() {
        if parts.isEmpty {
            settings.storage.removeObject(forKey: Self.recordsKey)
            return
        }
        var table: [String: [IdentityRecord]] = [:]
        for (id, records) in parts { table[id.uuidString] = records }
        if let data = try? JSONEncoder().encode(table) {
            settings.storage.set(data, forKey: Self.recordsKey)
        }
    }
}

/// The AutoFill extension's write to the identity store: a passkey or login it just saved, so
/// the system offers it before the app next unlocks that database. Only while the app's
/// settings (shared defaults) have the identity store and the recent list on; checked
/// again when the system answers, since the user may have turned it off meanwhile. The
/// app replaces the whole set at its next update of that database.
public enum ExtensionIdentityStore {
    /// True when the settings in `defaults` let the extension add an identity.
    nonisolated static func mayAdd(defaults: UserDefaults) -> Bool {
        let recentList =
            defaults.object(forKey: AppSettings.Key.recentListEnabled.rawValue) as? Bool ?? true
        return recentList && defaults.bool(forKey: AppSettings.Key.identityStoreEnabled.rawValue)
    }

    /// The system identity for `record`: the relying party in lower case (the one form the
    /// app hands over too).
    nonisolated static func identity(_ record: PasskeyIdentityRecord) -> ASPasskeyCredentialIdentity {
        ASPasskeyCredentialIdentity(
            relyingPartyIdentifier: record.relyingParty.lowercased(), userName: record.userName,
            credentialID: record.credentialID, userHandle: record.userHandle,
            recordIdentifier: record.record.string)
    }

    /// Adds `record` when the settings allow it, now and when the system answers.
    public nonisolated static func add(_ record: PasskeyIdentityRecord, defaults: UserDefaults) {
        nonisolated(unsafe) let defaults = defaults
        add(record) { mayAdd(defaults: defaults) }
    }

    /// The same with the settings read by `allowed` (the iPhone keeps them elsewhere).
    public nonisolated static func add(
        _ record: PasskeyIdentityRecord, allowed: @escaping @Sendable () -> Bool
    ) {
        add(identity(record), allowed: allowed)
    }

    /// Adds a login that was just saved, under the same rules.
    public nonisolated static func add(
        _ record: PasswordIdentityRecord, allowed: @escaping @Sendable () -> Bool
    ) {
        add(identity(record), allowed: allowed)
    }

    /// The system identity of a saved login: its site, user name and record, no password.
    nonisolated static func identity(_ record: PasswordIdentityRecord) -> ASPasswordCredentialIdentity {
        ASPasswordCredentialIdentity(
            serviceIdentifier: ASCredentialServiceIdentifier(
                identifier: record.site.identifier, type: record.site.isURL ? .URL : .domain),
            user: record.userName, recordIdentifier: record.record.string)
    }

    private nonisolated static func add(
        _ identity: any ASCredentialIdentity, allowed: @escaping @Sendable () -> Bool
    ) {
        guard allowed() else { return }
        nonisolated(unsafe) let identity = identity
        ASCredentialIdentityStore.shared.getState { state in
            guard state.isEnabled, allowed() else { return }
            ASCredentialIdentityStore.shared.saveCredentialIdentities([identity]) { _, _ in }
        }
    }
}
