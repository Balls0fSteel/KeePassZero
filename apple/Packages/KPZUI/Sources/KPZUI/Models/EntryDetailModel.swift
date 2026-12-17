// The selected entry's fields (UX.md, Main layout, Detail): concealed until revealed,
// copied with the clipboard rules, one-time code with its countdown.

import Foundation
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
}

/// Detail of one entry.
@MainActor
@Observable
public final class EntryDetailModel {
    public let entryID: String
    public var title: String
    public private(set) var fields: [FieldRow]
    /// Fields currently revealed.
    public private(set) var revealed: Set<FieldRow.ID> = []
    /// The current one-time code, when the entry has one.
    public private(set) var oneTimeCode: String?
    /// Seconds until the code changes.
    public private(set) var secondsLeft: Int?

    public init(entryID: String, title: String, fields: [FieldRow] = []) {
        self.entryID = entryID
        self.title = title
        self.fields = fields
    }

    /// Shows or hides a concealed field's value (fetched with `vault.reveal` on demand).
    public func reveal(_ field: FieldRow.ID) {
        // TODO(wave1): fetch the value; forget it again when hidden.
        if revealed.contains(field) { revealed.remove(field) } else { revealed.insert(field) }
    }

    /// Copies a field's value with the clipboard rules (concealed, cleared after the delay).
    public func copy(_ field: FieldRow.ID) {
        // TODO(wave1): vault.resolve, ClipboardService.copy(secret:clearAfter:).
    }

    /// Copies the current one-time code.
    public func copyOneTimeCode() {
        // TODO(wave1)
    }
}
