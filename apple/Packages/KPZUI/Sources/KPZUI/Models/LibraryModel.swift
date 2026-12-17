// The unlocked database's browsing state: sidebar (groups, smart lists, tags), search, sort,
// the visible entries and the selection (UX.md, Main layout).

import Foundation
import Observation

/// One row of the entry table. No secret values (D7 snapshots).
public struct EntryRow: Identifiable, Sendable, Equatable, Hashable {
    /// Entry UUID as the core gives it.
    public var id: String
    public var title: String
    public var userName: String
    public var url: String
    public var modified: Date?
    public var expires: Date?
    public var tags: [String]
    public var hasOneTimeCode: Bool

    public init(
        id: String, title: String, userName: String = "", url: String = "",
        modified: Date? = nil, expires: Date? = nil, tags: [String] = [],
        hasOneTimeCode: Bool = false
    ) {
        self.id = id
        self.title = title
        self.userName = userName
        self.url = url
        self.modified = modified
        self.expires = expires
        self.tags = tags
        self.hasOneTimeCode = hasOneTimeCode
    }
}

/// A group in the sidebar tree.
public struct GroupNode: Identifiable, Sendable, Equatable, Hashable {
    /// Group UUID as the core gives it.
    public var id: String
    public var name: String
    /// Sub-groups; nil for a leaf (so `List(children:)` shows no disclosure triangle).
    public var children: [GroupNode]?

    public init(id: String, name: String, children: [GroupNode]? = nil) {
        self.id = id
        self.name = name
        self.children = children
    }
}

/// The fixed lists below the group tree.
public enum SmartList: String, CaseIterable, Sendable, Hashable {
    case allEntries, oneTimeCodes, expiring, recycleBin
}

/// What is selected in the sidebar.
public enum SidebarItem: Sendable, Hashable {
    case group(String)
    case smart(SmartList)
    case tag(String)
}

/// Browsing state of one unlocked database.
@MainActor
@Observable
public final class LibraryModel {
    /// Root groups (the database's root group's children, or the root itself).
    public var groups: [GroupNode]
    /// Every tag used in the database, sorted.
    public var tags: [String]
    public var selection: SidebarItem? = .smart(.allEntries)
    /// The toolbar search field.
    public var searchText: String = ""
    /// Table sort order (Table's `sortOrder` binding).
    public var sortOrder: [KeyPathComparator<EntryRow>] = [KeyPathComparator(\EntryRow.title)]
    /// The rows the table shows for the current selection, search and sort.
    public private(set) var visibleEntries: [EntryRow]
    /// The selected entry.
    public var selectedEntryID: EntryRow.ID?
    /// The detail of the selected entry.
    public private(set) var detail: EntryDetailModel?

    /// A library over fixed rows (previews, snapshots, tests).
    public init(groups: [GroupNode] = [], tags: [String] = [], entries: [EntryRow] = []) {
        self.groups = groups
        self.tags = tags
        self.visibleEntries = entries
        // TODO(wave1): built from a vault snapshot; recompute visibleEntries when
        // selection, searchText or sortOrder change; detail follows selectedEntryID.
    }
}
