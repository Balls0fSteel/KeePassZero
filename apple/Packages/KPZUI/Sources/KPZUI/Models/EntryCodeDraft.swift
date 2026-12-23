// The one-time code and the passkey of an entry, as the editor and the detail show them. The
// file keeps both in several fields; people see and change them as one thing.

import Foundation
import KPZCore

/// A one-time code being added or changed in the editor. Holds its key: a secret that lives
/// as long as the draft.
public struct OneTimeCodeDraft: Sendable, Equatable, CustomStringConvertible,
    CustomDebugStringConvertible
{
    /// What a code looks like.
    public enum Style: Sendable, Hashable {
        case digits(UInt32)
        /// Steam Guard: letters and digits (5 of them, in practice).
        case steam(UInt32)
    }

    public enum Problem: Sendable, Equatable {
        /// Neither a setup key nor a setup link.
        case unreadable
        /// A kind of code KeePassZero does not make.
        case unsupported
        /// The code of the entry has no key any more.
        case noKey
        /// Not 1 to 3600 seconds.
        case period
    }

    /// The setup key as typed. A pasted link is taken apart by `enter`.
    public private(set) var key = ""
    public var algorithm = OneTimeCodeAlgorithm.sha1
    public var style = Style.digits(6)
    /// Seconds a code lasts.
    public var period = 30
    /// Who the code is for, from its link; kept, not shown.
    var issuer: String?
    var account: String?
    /// The key the entry had: valid as it is, however short.
    private var storedKey: String?
    /// The entry has a code this app cannot show; it stays until replaced or removed.
    public private(set) var isUnreadable = false

    /// Takes the place of a code the entry has, so it cannot be left empty.
    private var replaces = false

    public init(replaces: Bool = false) { self.replaces = replaces }

    init(_ settings: OneTimeCodeSettings) {
        take(settings)
        storedKey = settings.key
    }

    static var unreadable: OneTimeCodeDraft {
        var draft = OneTimeCodeDraft()
        draft.isUnreadable = true
        return draft
    }

    /// The code of `entry` in `vault`; nil when it has none.
    static func load(_ entry: EntryDetail, vault: Vault) throws -> OneTimeCodeDraft? {
        guard entry.hasOtp else { return nil }
        do {
            return try vault.oneTimeCodeSettings(id: entry.id).map(OneTimeCodeDraft.init) ?? .unreadable
        } catch VaultError.InvalidArgument, VaultError.Unsupported {
            return .unreadable
        }
    }

    /// Takes what was typed, pasted or scanned. A whole link also sets the options.
    public mutating func enter(_ text: String) {
        if text.contains(":"), let settings = try? readOneTimeCode(text: text) {
            take(settings)
        } else {
            key = text
        }
    }

    private mutating func take(_ settings: OneTimeCodeSettings) {
        key = settings.key
        algorithm = settings.algorithm
        style = settings.steam ? .steam(settings.digits) : .digits(settings.digits)
        period = Int(settings.period)
        issuer = settings.issuer
        account = settings.account
    }

    /// A new code nothing was entered for yet: saving leaves it out.
    var isBlank: Bool {
        !isUnreadable && !replaces && storedKey == nil && key.allSatisfy(\.isWhitespace)
    }

    public var problem: Problem? {
        if isUnreadable || isBlank { return nil }
        if key.allSatisfy(\.isWhitespace) { return .noKey }
        if key != storedKey {
            do {
                _ = try readOneTimeCode(text: key)
            } catch VaultError.Unsupported {
                return .unsupported
            } catch {
                return .unreadable
            }
        }
        if !(1...3600).contains(period) { return .period }
        return link == nil ? .unreadable : nil
    }

    private var settings: OneTimeCodeSettings? {
        guard !isUnreadable, let period = UInt32(exactly: period) else { return nil }
        let base32 = key == storedKey ? key : (try? readOneTimeCode(text: key))?.key
        guard let base32 else { return nil }
        let (digits, steam) =
            switch style {
            case .digits(let count): (count, false)
            case .steam(let count): (count, true)
            }
        return OneTimeCodeSettings(
            key: base32, issuer: issuer, account: account, algorithm: algorithm, digits: digits,
            period: period, steam: steam)
    }

    /// The setup link that stores this code; nil while something is wrong with it.
    var link: String? { settings.flatMap { try? oneTimeCodeLink(settings: $0) } }

    /// The code for `time`, to compare with another device before saving.
    public func code(at time: Date) -> OtpCode? {
        settings.flatMap { try? oneTimeCodePreview(settings: $0, nowUnix: time.unixSeconds) }
    }

    /// The edit that turns `old` into `new`; nil when they give the same code.
    static func edit(from old: OneTimeCodeDraft?, to new: OneTimeCodeDraft?) -> EntryEdit? {
        guard let new, !new.isBlank else { return old == nil ? nil : .removeOneTimeCode }
        guard new != old, let link = new.link, link != old?.link else { return nil }
        return .setOneTimeCode(uri: link)
    }

    public var description: String { "OneTimeCodeDraft(<redacted>)" }
    public var debugDescription: String { description }
}

/// The passkey an entry holds: where it signs in and as whom. Never its key.
public struct PasskeySummary: Sendable, Equatable {
    /// The site's domain.
    public var site: String
    /// Empty when the entry names none, or keeps it protected.
    public var userName: String
    /// Tells this passkey from another one for the same account.
    var credentialID: String

    public init(site: String, userName: String, credentialID: String = "") {
        self.site = site
        self.userName = userName
        self.credentialID = credentialID
    }

    static let site = "KPEX_PASSKEY_RELYING_PARTY"
    static let user = "KPEX_PASSKEY_USERNAME"
    static let credential = "KPEX_PASSKEY_CREDENTIAL_ID"

    init?(_ entry: EntryDetail) {
        guard entry.hasPasskey else { return nil }
        func value(_ name: String) -> String { entry.fields.first { $0.name == name }?.value ?? "" }
        self.init(
            site: value(Self.site), userName: value(Self.user), credentialID: value(Self.credential))
    }

    /// "ann at example.com".
    var text: String {
        userName.isEmpty ? site : String(localized: "\(userName) at \(site)", bundle: .module)
    }
}

/// Fields that stand for a one-time code or a passkey instead of being fields of their own.
enum ManagedField {
    /// Every form of one-time-code settings that KeePass apps write.
    static func isCode(_ name: String) -> Bool {
        name == "otp" || name == "TOTP Seed" || name == "TOTP Settings"
            || name.hasPrefix("TimeOtp-") || name.hasPrefix("HmacOtp-")
    }

    static func isPasskey(_ name: String) -> Bool { name.hasPrefix("KPEX_PASSKEY_") }
}
