// The unlocked database's browsing state: sidebar (groups, smart lists, tags), search, sort,
// the visible entries and the selection (UX.md, Main layout).

import Foundation
import KPZCore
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
    public var hasPasskey: Bool
    /// The group the entry is in.
    public var groupID: String
    /// That group's name (the Group column).
    public var groupName: String
    /// In the recycle bin (shown only in the Recycle Bin smart list).
    public var inRecycleBin: Bool
    /// A standard icon (`StandardIcon`).
    public var iconID: Int
    /// An icon of the database, shown instead of the standard one.
    public var customIconID: String?

    public init(
        id: String, title: String, userName: String = "", url: String = "",
        modified: Date? = nil, expires: Date? = nil, tags: [String] = [],
        hasOneTimeCode: Bool = false, hasPasskey: Bool = false, groupID: String = "", groupName: String = "",
        inRecycleBin: Bool = false, iconID: Int = 0, customIconID: String? = nil
    ) {
        self.id = id
        self.title = title
        self.userName = userName
        self.url = url
        self.modified = modified
        self.expires = expires
        self.tags = tags
        self.hasOneTimeCode = hasOneTimeCode
        self.hasPasskey = hasPasskey
        self.groupID = groupID
        self.groupName = groupName
        self.inRecycleBin = inRecycleBin
        self.iconID = iconID
        self.customIconID = customIconID
    }
}

extension EntryRow {
    /// The tag that marks a favorite: KDBX has no field for one. Imports set the same tag.
    static let favoriteTag = "Favorite"

    /// The usual spellings other apps and people write.
    static func isFavoriteTag(_ tag: String) -> Bool {
        ["favorite", "favorites", "favourite", "favourites"].contains(tag.lowercased())
    }

    public var isFavorite: Bool { tags.contains(where: Self.isFavoriteTag) }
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
    case allEntries, favorites, oneTimeCodes, passkeys, expiring, recycleBin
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
    /// Two tabs can be copies with identical entry and group IDs. A drag belongs
    /// only to the unlocked library where it began.
    private(set) var dragScope = UUID()

    /// The sidebar tree: the root group and its sub-groups (recycle bin left out).
    public var groups: [GroupNode]
    public var expandedGroups: Set<String> = []

    /// Only stable identifiers cross a lock. Never persist search terms or tag names.
    struct Position: Codable {
        var group: String?
        var smart: String?
        var entry: String?
        var expanded: Set<String>
    }

    var position: Position {
        var result = Position(entry: selectedEntryID, expanded: expandedGroups)
        switch selection {
        case .group(let id): result.group = id
        case .smart(let list): result.smart = list.rawValue
        case .tag, nil: result.entry = nil
        }
        return result
    }

    func restore(_ position: Position) {
        var available = Set<String>()
        func visit(_ nodes: [GroupNode]) {
            for node in nodes {
                available.insert(node.id)
                if let children = node.children { visit(children) }
            }
        }
        visit(groups)
        expandedGroups = position.expanded.intersection(available)
        if let group = position.group {
            guard available.contains(group) else { return }
            selection = .group(group)
        } else if let raw = position.smart, let list = SmartList(rawValue: raw) {
            selection = .smart(list)
        }
        if let id = position.entry, visibleEntries.contains(where: { $0.id == id }) {
            selectedEntryID = id
        }
    }

    /// Opens the tree at the first unlock of a database: all of a small one, else the top level.
    private func expandAtFirst() {
        func nodes(_ list: [GroupNode]) -> [GroupNode] { list + list.flatMap { nodes($0.children ?? []) } }
        let all = nodes(groups)
        expandedGroups = Set((all.count <= 20 ? all : groups).filter { $0.children != nil }.map(\.id))
    }

    /// Every tag used outside the recycle bin, sorted, without the one that marks a favorite.
    public var tags: [String]
    /// How many entries carry each tag.
    public private(set) var tagCounts: [String: Int]
    /// How many entries a group or a smart list shows.
    private(set) var counts = LibraryCounts()
    public var selection: SidebarItem? = .smart(.allEntries) {
        didSet {
            guard selection != oldValue else { return }
            if searchText.isEmpty { recompute() } else { scheduleSearch() }
        }
    }
    /// The library search field. Searching covers the whole database (UX.md, Search), or
    /// the recycle bin while it is selected.
    public var searchText: String = "" {
        didSet { if searchText != oldValue { scheduleSearch() } }
    }
    /// Table sort order (Table's `sortOrder` binding).
    public var sortOrder: [KeyPathComparator<EntryRow>] = [KeyPathComparator(\EntryRow.title)] {
        didSet { recompute() }
    }
    /// The rows the table shows for the current selection, search and sort.
    public private(set) var visibleEntries: [EntryRow]
    /// The selected entry.
    public var selectedEntryID: EntryRow.ID? {
        didSet { if selectedEntryID != oldValue { updateDetail() } }
    }
    /// The detail of the selected entry.
    public private(set) var detail: EntryDetailModel?
    /// True while a search runs in the core.
    public private(set) var isSearching = false

    #if os(macOS)
        let entryWindows = EntryWindows()
    #endif
    /// An edit request. The Mac opens the window and clears this immediately.
    public var editingEntryID: EntryRow.ID?
    /// A request for a new entry in this group. The Mac opens the window and clears this
    /// immediately; the entry is added when it is saved.
    public var newEntryGroupID: String?
    /// An entry to select as soon as the table shows it (a new entry appears only after
    /// the library reloads).
    @ObservationIgnored var pendingEntrySelection: EntryRow.ID?
    /// That entry once it is selected: the table scrolls to it and clears this.
    var entryToShow: EntryRow.ID?
    /// Every entry, recycle bin included (snapshots, no secrets).
    @ObservationIgnored private var allRows: [EntryRow]
    /// Ids matching `searchText`; nil while the search field is empty.
    @ObservationIgnored private var searchMatches: Set<String>?
    @ObservationIgnored private var searchTask: Task<Void, Never>?
    @ObservationIgnored private var searchGeneration = 0
    /// Dropped by `discard()` (lock): a library kept by a view after that reads nothing.
    @ObservationIgnored private var vault: Vault?
    @ObservationIgnored private var services: SessionServices?
    /// The database's own icons, shared by the list and the entry page.
    @ObservationIgnored let iconImages: CustomIconImages

    /// A library over fixed rows (previews, snapshots, tests). Search, smart lists and sort
    /// work on the rows; there is no entry detail.
    public init(groups: [GroupNode] = [], tags: [String] = [], entries: [EntryRow] = []) {
        self.groups = groups
        self.allRows = entries
        let counts = LibraryFilter.tagCounts(entries)
        self.tagCounts = counts
        self.tags = tags.isEmpty ? Self.sortedTags(counts) : tags
        self.visibleEntries = []
        self.vault = nil
        self.services = nil
        self.iconImages = CustomIconImages(vault: nil)
        self.counts = LibraryCounts(entries, now: .now)
        expandAtFirst()
        recompute()
    }

    /// The library of an unlocked vault.
    init(vault: Vault, snapshot: LibrarySnapshot, services: SessionServices) {
        self.vault = vault
        self.services = services
        self.iconImages = CustomIconImages(vault: vault)
        self.groups = snapshot.groups
        self.allRows = snapshot.rows
        let counts = LibraryFilter.tagCounts(snapshot.rows)
        self.tagCounts = counts
        self.tags = Self.sortedTags(counts)
        self.visibleEntries = []
        self.counts = LibraryCounts(snapshot.rows, now: services.now())
        expandAtFirst()
        recompute()
    }

    private static func sortedTags(_ counts: [String: Int]) -> [String] {
        counts.keys.filter { !EntryRow.isFavoriteTag($0) }.sorted { $0.localizedStandardCompare($1) == .orderedAscending }
    }

    /// Selects the entry with `id` (and shows its detail).
    public func select(entry id: EntryRow.ID?) {
        selectedEntryID = id
    }

    /// A list with entries always shows one of them (the Mac): keys and copy commands work at
    /// once.
    func selectFirstIfNone() {
        guard selectedEntryID == nil, pendingEntrySelection == nil else { return }
        selectedEntryID = visibleEntries.first?.id
    }

    /// The entry to select once `id` is gone: the next one, else the one before.
    func neighbour(of id: EntryRow.ID) -> EntryRow.ID? {
        guard let index = visibleEntries.firstIndex(where: { $0.id == id }) else { return nil }
        if index + 1 < visibleEntries.count { return visibleEntries[index + 1].id }
        return index > 0 ? visibleEntries[index - 1].id : nil
    }

    /// Nothing to show in any list but the recycle bin.
    var hasNoEntries: Bool { counts.lists[.allEntries] == nil }

    /// Every entry outside the recycle bin, whatever the sidebar and the search show.
    var entriesInUse: [EntryRow] { allRows.filter { !$0.inRecycleBin } }

    /// Selects `id` even when the current list or search hides it, now or as soon as the
    /// library reloads (a new entry, made in `group`).
    public func reveal(entry id: EntryRow.ID, in group: String? = nil) {
        pendingEntrySelection = id
        searchText = ""
        if visibleEntries.contains(where: { $0.id == id }) {
            pendingEntrySelection = nil
            selectedEntryID = id
        } else if let group, selection == .group(group) {
            // It appears here with the reload.
        } else {
            selection = .smart(.allEntries)
        }
    }

    var canNavigateMatches: Bool {
        !isSearching && !searchText.isEmpty && searchMatches != nil
            && !visibleEntries.isEmpty && editingEntryID == nil
    }

    /// Walk matches in table order, wrapping at either end. Never use a previous
    /// query's rows while the replacement search is running.
    func navigateMatches(backwards: Bool) {
        guard canNavigateMatches else { return }
        guard let index = visibleEntries.firstIndex(where: { $0.id == selectedEntryID }) else {
            selectedEntryID = backwards ? visibleEntries.last?.id : visibleEntries.first?.id
            return
        }
        let count = visibleEntries.count
        let offset = backwards ? count - 1 : 1
        selectedEntryID = visibleEntries[(index + offset) % count].id
    }

    /// Runs the search for the current `searchText` now and waits for it. The search field
    /// starts the same work by itself; tests and "find next" await this.
    public func refreshSearch() async {
        scheduleSearch()
        await searchTask?.value
    }

    /// Starts a search for the current text; an older one still running is dropped.
    private func scheduleSearch() {
        searchTask?.cancel()
        searchGeneration += 1
        let generation = searchGeneration
        let query = searchText.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !query.isEmpty else {
            searchTask = nil
            searchMatches = nil
            isSearching = false
            recompute()
            return
        }
        isSearching = true
        if let vault {
            // The core searches; the row snapshots stay here.
            let options = SearchOptions(
                includeProtected: services?.settings.searchProtected ?? false,
                includeRecycleBin: selection == .smart(.recycleBin))
            searchTask = Task { [weak self] in
                guard !Task.isCancelled else { return }
                // The core search cannot be interrupted; a cancelled or stale result is
                // dropped, and a lock makes the vault refuse further reads.
                let ids = try? await offMain {
                    try vault.entries(query: query, options: options).map(\.id)
                }
                guard !Task.isCancelled else { return }
                self?.apply(Set(ids ?? []), generation: generation)
            }
        } else {
            let rows = allRows
            searchTask = Task { [weak self] in
                self?.apply(LibraryFilter.localMatches(rows, query: query), generation: generation)
            }
        }
    }

    /// Shows the result of search `generation` unless a newer search, or a lock, made it
    /// stale.
    private func apply(_ matches: Set<String>, generation: Int) {
        guard generation == searchGeneration else { return }
        searchMatches = matches
        isSearching = false
        recompute()
    }

    private func recompute() {
        let now = services?.now() ?? .now
        let rows: [EntryRow]
        if let matches = searchMatches, !searchText.isEmpty {
            rows = LibraryFilter.searchScope(allRows, for: selection).filter {
                matches.contains($0.id)
            }
        } else {
            rows = LibraryFilter.rows(allRows, for: selection, now: now)
        }
        visibleEntries = rows.sorted(using: sortOrder)
        if let pending = pendingEntrySelection, visibleEntries.contains(where: { $0.id == pending }) {
            pendingEntrySelection = nil
            selectedEntryID = pending
            entryToShow = pending
        }
        // The detail (and its copy and reveal actions) only for an entry still shown.
        if let selected = selectedEntryID, !visibleEntries.contains(where: { $0.id == selected }) {
            selectedEntryID = nil
        }
    }

    private func updateDetail() {
        detail?.discard()
        detail = nil
        guard let id = selectedEntryID, let vault, let services else { return }
        detail = EntryDetailModel(vault: vault, entryID: id, services: services, icons: iconImages)
    }

    /// Shows a fresh snapshot after the vault changed; selection, search and sidebar choice
    /// stay, the detail is read again.
    func reload(_ snapshot: LibrarySnapshot) {
        groups = snapshot.groups
        allRows = snapshot.rows
        let counts = LibraryFilter.tagCounts(snapshot.rows)
        tagCounts = counts
        self.counts = LibraryCounts(snapshot.rows, now: services?.now() ?? .now)
        tags = Self.sortedTags(counts)
        if searchText.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            recompute()
        } else {
            scheduleSearch()
        }
        updateDetail()
    }

    /// Drops every snapshot and revealed value (lock).
    func discard() {
        #if os(macOS)
            entryWindows.discardAll()
        #endif
        dragScope = UUID()
        searchTask?.cancel()
        searchGeneration += 1
        detail?.discard()
        detail = nil
        iconImages.discard()
        allRows = []
        searchMatches = nil
        visibleEntries = []
        groups = []
        expandedGroups = []
        tags = []
        tagCounts = [:]
        counts = LibraryCounts()
        selectedEntryID = nil
        pendingEntrySelection = nil
        entryToShow = nil
        editingEntryID = nil
        newEntryGroupID = nil
        vault = nil
        services = nil
    }
}
