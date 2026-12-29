// The selected entry's fields (UX.md, Main layout, Detail): concealed until revealed,
// copied with the clipboard rules, one-time code with its countdown.

import Foundation
import KPZCore
import KPZPlatform
import Observation

/// One field row in the detail column.
public struct FieldRow: Identifiable, Sendable, Equatable, Hashable {
    /// The field's key in the entry ("Title", "UserName", "Password", "URL", "Notes" or a
    /// custom name).
    public var id: String
    /// The label shown.
    public var label: String
    /// The value when it may be shown; nil while concealed.
    public var value: String?
    /// Protected in the file, or sensitive by name: concealed until revealed.
    public var isConcealed: Bool

    public init(id: String, label: String, value: String?, isConcealed: Bool) {
        self.id = id
        self.label = label
        self.value = value
        self.isConcealed = isConcealed
    }

    /// The value can be selected as text. Never for a concealed field, even revealed: the
    /// plain text copy would bypass the clipboard rules (D12), so its copy button and the
    /// Copy command are the only ways to copy it.
    public var isSelectable: Bool { !isConcealed }
}

/// The last copy, for the "copied, clears in 30 s" notice.
public struct CopyNotice: Sendable, Equatable, Identifiable {
    public var id: UUID
    /// What was copied ("Password", "User Name", "One-Time Code", ...).
    public var label: String
    /// When the clipboard is cleared; nil when clearing is off.
    public var clearsAt: Date?

    public init(id: UUID = UUID(), label: String, clearsAt: Date?) {
        self.id = id
        self.label = label
        self.clearsAt = clearsAt
    }
}

/// Detail of one entry.
@MainActor
@Observable
public final class EntryDetailModel {
    public let entryID: String
    /// Tells this model's view from the one before it. Not `ObjectIdentifier`: a new model
    /// can get the address of the one just dropped.
    let viewID = UUID()
    public var title: String
    public private(set) var fields: [FieldRow]
    /// Fields currently revealed.
    public private(set) var revealed: Set<FieldRow.ID> = []
    /// The entry's tags.
    public private(set) var tags: [String]
    /// Without the tag that marks a favorite: the star says that.
    var shownTags: [String] { tags.filter { !EntryRow.isFavoriteTag($0) } }
    var isFavorite: Bool { tags.contains(where: EntryRow.isFavoriteTag) }
    /// Group names from the root down to the entry's group.
    public private(set) var groupPath: [String] = []
    public private(set) var attachments: [AttachmentInfo] = []
    /// The entry's icon, as in `EntryRow`.
    public private(set) var iconID = 0
    public private(set) var customIconID: String?
    @ObservationIgnored private(set) var icons: CustomIconImages?
    public private(set) var inRecycleBin = false
    public private(set) var created: Date?
    public private(set) var modified: Date?
    public private(set) var expires: Date?
    /// `expires` was over when the entry was read.
    public private(set) var isExpired = false
    /// True when the entry has one-time-code settings.
    public private(set) var hasOneTimeCode: Bool = false
    /// The entry's passkey, if it has one.
    public private(set) var passkey: PasskeySummary?
    /// The current one-time code, when the entry has one.
    public private(set) var oneTimeCode: String?
    /// Seconds until the code changes.
    public private(set) var secondsLeft: Int?
    /// The code's period in seconds (30 for most); nil for counter-based codes.
    public private(set) var oneTimeCodePeriod: Int?
    /// The last copy, for a notice; cleared when the clipboard is.
    public private(set) var lastCopy: CopyNotice?

    /// Dropped by `discard()`: a detail kept after its entry was deselected, or after a
    /// lock, can neither read nor copy anything.
    @ObservationIgnored private var vault: Vault?
    @ObservationIgnored private var services: SessionServices?
    @ObservationIgnored private var codeTimer: Task<Void, Never>?
    @ObservationIgnored private var noticeTimer: Task<Void, Never>?

    /// A detail over fixed rows (previews, snapshots). Reveal only toggles; copies do
    /// nothing.
    public init(
        entryID: String, title: String, fields: [FieldRow] = [], tags: [String] = [],
        passkey: PasskeySummary? = nil, attachments: [AttachmentInfo] = [], created: Date? = nil,
        modified: Date? = nil, expires: Date? = nil, isExpired: Bool = false, iconID: Int = 0
    ) {
        self.entryID = entryID
        self.title = title
        self.fields = fields
        self.tags = tags
        self.passkey = passkey
        self.attachments = attachments
        self.created = created
        self.modified = modified
        self.expires = expires
        self.isExpired = isExpired
        self.iconID = iconID
        self.vault = nil
        self.services = nil
    }

    /// The detail of entry `entryID` from an unlocked vault; nil when it cannot be read.
    init?(vault: Vault, entryID: String, services: SessionServices, icons: CustomIconImages? = nil) {
        guard let detail = try? vault.entry(id: entryID) else { return nil }
        self.entryID = entryID
        self.vault = vault
        self.services = services
        self.title = detail.title ?? ""
        self.fields = Self.rows(detail.fields)
        self.tags = detail.tags
        self.groupPath = detail.groupPath
        self.attachments = detail.attachments
        self.iconID = Int(detail.iconId ?? 0)
        self.customIconID = detail.customIconId
        self.icons = icons
        self.inRecycleBin = detail.inRecycleBin
        self.created = detail.created.map(Date.init(unixSeconds:))
        self.modified = detail.modified.map(Date.init(unixSeconds:))
        self.expires = detail.expiresAt.map(Date.init(unixSeconds:))
        self.isExpired = expires.map { $0 <= services.now() } ?? false
        self.hasOneTimeCode = detail.hasOtp
        self.passkey = PasskeySummary(detail)
        if hasOneTimeCode { refreshOneTimeCode() }
    }

    /// Standard keys and the labels shown for them, in display order.
    static let standardLabels: [(key: String, label: String)] = [
        ("UserName", String(localized: "User Name", bundle: .module)),
        ("Password", String(localized: "Password", bundle: .module)),
        ("URL", String(localized: "Website", bundle: .module)),
    ]

    /// Rows for the detail column: user name, password, URL, then custom fields in file
    /// order, then notes. The title is the header, not a row; one-time-code settings show as
    /// the code and a passkey as one line. Empty fields are left out. The history has neither
    /// header nor code: there the title, the code's key and the passkey are rows too.
    static func rows(_ fields: [FieldInfo], history: Bool = false) -> [FieldRow] {
        func row(_ field: FieldInfo, label: String) -> FieldRow {
            let concealed = field.protected || field.sensitive
            return FieldRow(
                id: field.name, label: label, value: concealed ? nil : field.value,
                isConcealed: concealed)
        }
        let byName = Dictionary(fields.map { ($0.name, $0) }, uniquingKeysWith: { a, _ in a })
        var out: [FieldRow] = []
        if history, let title = byName["Title"], title.hasValue {
            out.append(row(title, label: String(localized: "Title", bundle: .module)))
        }
        for (key, label) in standardLabels {
            if let field = byName[key], field.hasValue { out.append(row(field, label: label)) }
        }
        if history {
            for field in fields where hasOneTimeCodeField([field.name]) && field.hasValue {
                out.append(row(field, label: String(localized: "One-Time Code", bundle: .module)))
            }
            let passkey = [
                (PasskeySummary.site, String(localized: "Passkey", bundle: .module)),
                (PasskeySummary.user, String(localized: "Passkey User Name", bundle: .module)),
                (PasskeySummary.credential, String(localized: "Passkey ID", bundle: .module)),
            ]
            for (key, label) in passkey {
                if let field = byName[key], field.hasValue { out.append(row(field, label: label)) }
            }
        }
        let standard: Set<String> = ["Title", "UserName", "Password", "URL", "Notes"]
        for field in fields
        where !standard.contains(field.name) && field.hasValue
            && !ManagedField.isCode(field.name) && !ManagedField.isPasskey(field.name)
        {
            out.append(row(field, label: field.name))
        }
        if let notes = byName["Notes"], notes.hasValue {
            out.append(row(notes, label: String(localized: "Notes", bundle: .module)))
        }
        return out
    }

    // MARK: Reveal

    /// Shows or hides a concealed field's value. Showing reads it with references resolved,
    /// as Copy does (the edit form keeps the reference itself); hiding forgets it.
    public func reveal(_ field: FieldRow.ID) {
        if revealed.contains(field) {
            hide(field)
            return
        }
        guard let index = fields.firstIndex(where: { $0.id == field }) else { return }
        if let vault {
            guard fields[index].isConcealed,
                let value = try? vault.resolve(id: entryID, field: field)
            else { return }
            fields[index].value = String(decoding: value, as: UTF8.self)
        }
        revealed.insert(field)
    }

    /// Hides one field again.
    public func hide(_ field: FieldRow.ID) {
        revealed.remove(field)
        if vault != nil, let index = fields.firstIndex(where: { $0.id == field }),
            fields[index].isConcealed
        {
            fields[index].value = nil
        }
    }

    /// Hides every revealed field (selection change, lock, losing focus).
    public func concealAll() {
        for field in revealed { hide(field) }
    }

    // MARK: Attachments

    /// The bytes of attachment `name`, for a copy outside the database; nil when they cannot
    /// be read (damaged, or the database is locked).
    public func attachmentData(_ name: String) -> Data? {
        try? vault?.attachment(id: entryID, name: name)
    }

    // MARK: Copy

    /// Copies a field's value (references resolved) with the clipboard rules: concealed,
    /// this device only, cleared after `AppSettings.clipboardClearAfter`. False when there is
    /// nothing to copy; the clipboard then stays as it is.
    @discardableResult
    public func copy(_ field: FieldRow.ID) -> Bool {
        guard let vault, let services,
            let value = try? vault.resolve(id: entryID, field: field), !value.isEmpty
        else { return false }
        let label = fields.first { $0.id == field }?.label ?? field
        put(value, label: label, services: services)
        return true
    }

    /// Command-C.
    @discardableResult
    public func copyPassword() -> Bool { copy("Password") }
    /// Command-B.
    public func copyUserName() { copy("UserName") }
    /// Command-U.
    public func copyURL() { copy("URL") }

    /// Copies the current one-time code (Option-Command-C).
    public func copyOneTimeCode() {
        guard let vault, let services,
            let code = try? vault.totp(id: entryID, at: services.now())
        else { return }
        put(Data(code.code.utf8), label: String(localized: "One-Time Code", bundle: .module), services: services)
    }

    private func put(_ value: Data, label: String, services: SessionServices) {
        let clearAfter = services.settings.clipboardClearAfter
        services.clipboard.copy(secret: value, clearAfter: clearAfter)
        let clearsAt = clearAfter.map { services.now().addingTimeInterval(Self.seconds($0)) }
        lastCopy = CopyNotice(label: label, clearsAt: clearsAt)
        noticeTimer?.cancel()
        if let clearAfter {
            noticeTimer = Task { [weak self] in
                try? await Task.sleep(for: clearAfter)
                guard !Task.isCancelled else { return }
                self?.lastCopy = nil
            }
        } else {
            noticeTimer = Task { [weak self] in
                try? await Task.sleep(for: .seconds(4))
                guard !Task.isCancelled else { return }
                self?.lastCopy = nil
            }
        }
    }

    private static func seconds(_ duration: Duration) -> TimeInterval {
        let parts = duration.components
        return TimeInterval(parts.seconds) + TimeInterval(parts.attoseconds) / 1e18
    }

    // MARK: One-time code

    /// Reads the code for the current time.
    public func refreshOneTimeCode() {
        guard let vault, let services, hasOneTimeCode,
            let code = try? vault.totp(id: entryID, at: services.now())
        else {
            oneTimeCode = nil
            secondsLeft = nil
            return
        }
        oneTimeCode = code.code
        oneTimeCodePeriod = code.period > 0 ? Int(code.period) : nil
        secondsLeft = code.period > 0 ? Int(code.remaining) : nil
    }

    /// Refreshes the code every second while the detail is visible (onAppear).
    public func startOneTimeCodeUpdates() {
        guard hasOneTimeCode, codeTimer == nil else { return }
        codeTimer = Task { [weak self] in
            while !Task.isCancelled {
                guard let self else { return }
                self.refreshOneTimeCode()
                try? await Task.sleep(for: .seconds(1))
            }
        }
    }

    /// Stops the refresh (onDisappear) and forgets the code.
    public func stopOneTimeCodeUpdates() {
        codeTimer?.cancel()
        codeTimer = nil
    }

    /// Drops the vault, every value read from it (revealed or not), the code and the
    /// timers (selection change, lock).
    func discard() {
        stopOneTimeCodeUpdates()
        noticeTimer?.cancel()
        noticeTimer = nil
        concealAll()
        vault = nil
        services = nil
        title = ""
        fields = []
        revealed = []
        tags = []
        groupPath = []
        attachments = []
        iconID = 0
        customIconID = nil
        icons = nil
        inRecycleBin = false
        isExpired = false
        created = nil
        modified = nil
        expires = nil
        hasOneTimeCode = false
        passkey = nil
        oneTimeCode = nil
        secondsLeft = nil
        oneTimeCodePeriod = nil
        lastCopy = nil
    }
}
