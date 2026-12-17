// Small Swift conveniences over the generated bindings (Generated/KPZCore.swift, from
// tools/build-xcframework.sh). Kept thin: the actor that owns a vault comes with the app
// (M4). Every call into the core is synchronous and may run a KDF: call it off the main
// thread. `open`, `save`, `verifySaved` and `merge` take an optional `CancelToken`; cancel
// it from another thread to end the KDF with `VaultError.Cancelled`. `SecretBytes` and
// `SecretString` in the bindings are `Data` and `String`; the core holds them in buffers
// it wipes. `generatePassword` gives `Data` and `estimateStrength` takes it, so a password
// need not become a Swift `String` until it is shown.

import Foundation

extension Date {
    /// Whole Unix seconds, as the core takes them.
    public var unixSeconds: Int64 {
        Int64(timeIntervalSince1970.rounded(.down))
    }

    /// A time the core returned (Unix seconds).
    public init(unixSeconds: Int64) {
        self.init(timeIntervalSince1970: TimeInterval(unixSeconds))
    }
}

extension Credentials {
    /// A password (as UTF-8, exactly as typed) and optionally a key file's contents.
    public static func password(_ password: String, keyFile: Data? = nil) -> Credentials {
        Credentials(password: Data(password.utf8), keyFile: keyFile)
    }

    /// A key file alone.
    public static func keyFile(_ contents: Data) -> Credentials {
        Credentials(password: nil, keyFile: contents)
    }
}

extension Vault {
    /// A new, empty database created at `now`.
    public static func create(
        settings: NewVaultSettings, credentials: Credentials, now: Date = .now
    ) throws -> Vault {
        try create(settings: settings, credentials: credentials, nowUnix: now.unixSeconds)
    }

    /// Every entry outside the recycle bin, or those matching `query`.
    public func entries(matching query: String = "", options: SearchOptions = SearchOptions())
        throws -> [EntrySummary]
    {
        try entries(query: query, options: options)
    }

    @discardableResult
    public func apply(_ command: Command, now: Date = .now) throws -> ApplyResult {
        try apply(command: command, nowUnix: now.unixSeconds)
    }

    public func totp(id: String, at time: Date = .now) throws -> OtpCode? {
        try totp(id: id, nowUnix: time.unixSeconds)
    }

    public func merge(
        otherBytes: Data, otherCredentials: Credentials? = nil, now: Date = .now,
        cancel: CancelToken? = nil
    ) throws -> MergeReport {
        try merge(
            otherBytes: otherBytes, otherCredentials: otherCredentials, nowUnix: now.unixSeconds,
            cancel: cancel)
    }

    /// `save` with the default options (no KDBX 3.1 upgrade, fresh KDF seed).
    public func save(cancel: CancelToken? = nil) throws -> Data {
        try save(options: SaveOptions(), cancel: cancel)
    }

    /// A revealed field as text. The string is a copy Swift cannot wipe: keep it briefly.
    public func revealString(id: String, field: String) throws -> String {
        String(decoding: try reveal(id: id, field: field), as: UTF8.self)
    }
}

extension EntrySummary: Identifiable {}
extension EntryDetail: Identifiable {}
extension GroupInfo: Identifiable {}
