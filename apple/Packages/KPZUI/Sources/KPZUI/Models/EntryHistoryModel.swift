// An entry's earlier versions (UX.md, Editing, History view): newest first, each with its
// fields (concealed until revealed), Restore and Delete.

import Foundation
import KPZCore
import Observation

/// One history version in the list.
public struct HistoryRow: Identifiable, Sendable, Equatable, Hashable {
    /// The version's index in the entry's stored history (`Vault.entryHistory`).
    public var id: UInt32
    public var modified: Date?
    /// The version's title; empty when it had none (or it is protected).
    public var title: String

    public init(id: UInt32, modified: Date?, title: String) {
        self.id = id
        self.modified = modified
        self.title = title
    }
}

/// The history of one entry.
@MainActor
@Observable
public final class EntryHistoryModel: Identifiable {
    public let entryID: String
    /// Versions, newest first.
    public private(set) var versions: [HistoryRow] = []
    /// The version whose fields are shown.
    public var selection: HistoryRow.ID? {
        didSet { if selection != oldValue { loadSelected() } }
    }
    /// The selected version's fields (same rows as the detail column).
    public private(set) var fields: [FieldRow] = []
    /// The selected version's tags and attachment names.
    public private(set) var tags: [String] = []
    public private(set) var attachments: [String] = []
    public private(set) var revealed: Set<FieldRow.ID> = []
    /// The last restore or delete was refused.
    public private(set) var failed = false

    @ObservationIgnored private var editor: DatabaseEditor?
    /// Fixed fields per version (previews, snapshots).
    @ObservationIgnored private var previewFields: [UInt32: [FieldRow]] = [:]

    /// The history of entry `entryID`; nil when it cannot be read.
    init?(editor: DatabaseEditor, entryID: String) {
        self.entryID = entryID
        self.editor = editor
        guard reload() else { return nil }
    }

    /// A history over fixed versions (previews, snapshots). Restore and delete do nothing.
    public init(entryID: String, versions: [HistoryRow], fields: [UInt32: [FieldRow]] = [:]) {
        self.entryID = entryID
        self.editor = nil
        self.versions = versions
        self.previewFields = fields
        self.selection = versions.first?.id
        loadSelected()
    }

    /// Reads the versions again; keeps the selection when it still exists.
    @discardableResult
    private func reload() -> Bool {
        guard let vault = editor?.vault, let history = try? vault.entryHistory(id: entryID) else {
            return false
        }
        versions = history.reversed().map {
            HistoryRow(
                id: $0.index, modified: $0.entry.modified.map(Date.init(unixSeconds:)),
                title: $0.entry.title ?? "")
        }
        let keep = selection.flatMap { id in versions.contains { $0.id == id } ? id : nil }
        let target = keep ?? versions.first?.id
        if target == selection { loadSelected() } else { selection = target }
        return true
    }

    private func loadSelected() {
        revealed = []
        guard let index = selection else {
            fields = []
            tags = []
            attachments = []
            return
        }
        if editor == nil {
            fields = previewFields[index] ?? []
            return
        }
        guard let vault = editor?.vault,
            let version = try? vault.entryHistory(id: entryID).first(where: { $0.index == index })
        else {
            fields = []
            return
        }
        fields = EntryDetailModel.rows(version.entry.fields)
        tags = version.entry.tags
        attachments = version.entry.attachments.map(\.name)
    }

    // MARK: Reveal

    /// Shows or hides a concealed value of the selected version.
    public func reveal(_ field: FieldRow.ID) {
        if revealed.contains(field) {
            hide(field)
            return
        }
        guard let index = fields.firstIndex(where: { $0.id == field }) else { return }
        if let vault = editor?.vault, let version = selection {
            guard fields[index].isConcealed,
                let data = try? vault.revealHistory(id: entryID, index: version, field: field)
            else { return }
            fields[index].value = String(decoding: data, as: UTF8.self)
        }
        revealed.insert(field)
    }

    public func hide(_ field: FieldRow.ID) {
        revealed.remove(field)
        if editor != nil, let index = fields.firstIndex(where: { $0.id == field }),
            fields[index].isConcealed
        {
            fields[index].value = nil
        }
    }

    // MARK: Restore and delete

    /// Makes the selected version the current one (the current one goes to history).
    @discardableResult
    public func restoreSelected() -> Bool {
        guard let editor, let index = selection else { return false }
        do {
            try editor.apply(.restoreHistory(entryId: entryID, index: index))
        } catch {
            failed = true
            return false
        }
        failed = false
        selection = nil
        reload()
        return true
    }

    /// Removes the selected version.
    @discardableResult
    public func deleteSelected() -> Bool {
        guard let editor, let index = selection else { return false }
        do {
            try editor.apply(.deleteHistory(entryId: entryID, index: index))
        } catch {
            failed = true
            return false
        }
        failed = false
        // Indices after the deleted one shift down: select the next older version.
        let position = versions.firstIndex { $0.id == index } ?? 0
        selection = nil
        reload()
        if !versions.isEmpty { selection = versions[min(position, versions.count - 1)].id }
        return true
    }

    /// Forgets every value read (sheet closed, lock).
    public func discard() {
        for field in revealed { hide(field) }
        revealed = []
        fields = []
        tags = []
        attachments = []
        versions = []
        previewFields = [:]
        editor = nil
    }
}
