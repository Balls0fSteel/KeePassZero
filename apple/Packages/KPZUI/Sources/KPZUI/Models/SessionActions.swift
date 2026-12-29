// The editing actions of one unlocked tab that are not the entry editor's: groups (new,
// rename, move, delete), entries (new, move, delete), the recycle bin, undo and redo
// (M5; UX.md, Editing). The sidebar, the table, the toolbar and the menus all go through
// here, so the rules live in one place and the tests check them without views.

import Foundation
import KPZCore
import Observation

/// A sheet over a database tab.
public enum SessionSheet: String, Identifiable, Sendable {
    case databaseSettings, changeMasterKey, health, importEntries
    public var id: String { rawValue }
}

/// A destructive action waiting for the user's yes (UX.md: emptying the bin and deleting
/// without a bin ask first).
public enum PendingConfirmation: Equatable, Identifiable, Sendable {
    /// Moves the group and everything in it to the recycle bin (or removes it without one).
    case deleteGroup(id: String, name: String, permanent: Bool)
    case emptyRecycleBin
    /// An entry that would be removed for good (no recycle bin, or already in it).
    case deleteEntry(id: String, title: String)
    /// Writes every password to a file that is not encrypted.
    case exportCSV
    /// Merges the chosen file into the open database, which Undo cannot take back.
    case mergeFile(URL)

    public var id: String {
        switch self {
        case .deleteGroup(let id, _, _): "group-\(id)"
        case .emptyRecycleBin: "bin"
        case .deleteEntry(let id, _): "entry-\(id)"
        case .exportCSV: "export"
        case .mergeFile: "merge"
        }
    }
}

/// An entry or a group waiting for its new group ("Move to…").
public enum MovingItem: Identifiable, Hashable, Sendable {
    case entry(String)
    case group(String)
    public var id: Self { self }
}

/// What to say after "Merge Another File…" when nothing was merged.
public enum MergeResult: Sendable {
    case nothingNew, failed
}

/// Per-tab view state the menus also reach: the open sheet, the group being renamed, a
/// pending confirmation, a failed action.
@MainActor
@Observable
public final class SessionUIState {
    public var sheet: SessionSheet?
    /// The group whose name is being edited in the sidebar.
    public var renamingGroupID: String?
    public var confirmation: PendingConfirmation?
    /// What the "Move to…" sheet moves.
    public var moving: MovingItem?
    /// An action the core refused (shown as a short alert; no details, rule 4).
    public var actionFailed = false
    /// The export could not be written.
    public var exportFailed = false
    /// The panel that chooses a file to merge is open.
    public var choosingMerge = false
    /// The chosen file is being read and merged.
    public fileprivate(set) var isMerging = false
    /// How a merge ended, when the banner with its changes does not say it.
    public var mergeResult: MergeResult?

    /// A sheet, question or message is over the tab: the commands for what is behind it wait.
    public var isCovered: Bool {
        sheet != nil || confirmation != nil || moving != nil || mergeResult != nil || actionFailed
            || exportFailed
    }

    public init() {}
}

/// The editing actions of one tab. Cheap to make: it only holds references.
@MainActor
public struct SessionActions {
    public let library: LibraryModel
    /// Nil for a library without a vault (previews): every action is then unavailable.
    public let editor: DatabaseEditor?
    public let ui: SessionUIState

    public init(library: LibraryModel, editor: DatabaseEditor?, ui: SessionUIState) {
        self.library = library
        self.editor = editor
        self.ui = ui
    }

    public var canEdit: Bool { editor != nil }

    /// The root group (the top of the sidebar tree).
    public var rootGroupID: String? { library.groups.first?.id }

    /// Where a new entry or group goes: the selected group, else the root.
    public var targetGroupID: String? {
        if case .group(let id) = library.selection { return id }
        return rootGroupID
    }

    private var info: VaultInfo? { try? editor?.vault.info() }

    // MARK: Groups

    /// Adds a group in the selected group (or the root), selects it and starts renaming it.
    @discardableResult
    public func newGroup() -> String? {
        guard let parent = targetGroupID else { return nil }
        let name = String(localized: L("New Group"))
        guard let id = run(.addGroup(parentId: parent, name: name))?.createdId else { return nil }
        library.expandedGroups.insert(parent)
        library.selection = .group(id)
        ui.renamingGroupID = id
        return id
    }

    /// Renames a group; an empty name leaves it as it was.
    @discardableResult
    public func renameGroup(_ id: String, to name: String) -> Bool {
        if ui.renamingGroupID == id { ui.renamingGroupID = nil }
        let trimmed = name.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return false }
        guard GroupNode.find(id, in: library.groups)?.name != trimmed else { return true }
        return run(.renameGroup(groupId: id, name: trimmed)) != nil
    }

    /// The root cannot be deleted; every other group can.
    public func canDeleteGroup(_ id: String) -> Bool {
        canEdit && id != rootGroupID && GroupNode.find(id, in: library.groups) != nil
    }

    /// Asks before deleting a group.
    public func requestDeleteGroup(_ id: String) {
        guard canDeleteGroup(id), let node = GroupNode.find(id, in: library.groups) else { return }
        ui.confirmation = .deleteGroup(
            id: id, name: node.name, permanent: !(info?.recycleBinEnabled ?? true))
    }

    /// Deletes a group (to the recycle bin when there is one). A selection inside it moves
    /// to All Entries.
    @discardableResult
    public func deleteGroup(_ id: String) -> Bool {
        guard canDeleteGroup(id) else { return false }
        let subtree = GroupNode.find(id, in: library.groups).map(\.allIDs) ?? [id]
        guard run(.deleteGroup(groupId: id)) != nil else { return false }
        if case .group(let selected) = library.selection, subtree.contains(selected) {
            library.selection = .smart(.allEntries)
        }
        return true
    }

    /// A group can go into `parent` unless that is itself or inside it, or it is the root.
    public func canMoveGroup(_ id: String, to parent: String) -> Bool {
        guard canEdit, id != rootGroupID, id != parent,
            let node = GroupNode.find(id, in: library.groups)
        else { return false }
        return !node.allIDs.contains(parent)
    }

    @discardableResult
    public func moveGroup(_ id: String, to parent: String) -> Bool {
        guard canMoveGroup(id, to: parent) else { return false }
        return run(.moveGroup(groupId: id, toParentId: parent)) != nil
    }

    // MARK: Entries

    /// Opens the editor for a new entry in the selected group (or the root). Cancelled, it
    /// leaves nothing behind.
    public func newEntry() {
        guard canEdit, let group = targetGroupID else { return }
        library.newEntryGroupID = group
    }

    /// Shows a new entry that was saved in `group`: selected as soon as the table has it.
    func showNewEntry(_ id: String, in group: String) {
        // It must be visible: its group (or All Entries), no search.
        switch library.selection {
        case .smart(.allEntries), .group(group): break
        default: library.selection = .group(group)
        }
        library.searchText = ""
        library.pendingEntrySelection = id
    }

    /// Copies an entry into its own group and selects the copy.
    @discardableResult
    public func duplicateEntry(_ id: String) -> String? {
        guard let copy = run(.duplicateEntry(entryId: id))?.createdId else { return nil }
        library.pendingEntrySelection = copy
        return copy
    }

    public func isFavorite(_ id: String) -> Bool {
        (try? editor?.vault.entry(id: id).tags.contains(where: EntryRow.isFavoriteTag)) ?? false
    }

    /// Adds the favorite tag, or takes every spelling of it away; other tags stay.
    @discardableResult
    public func toggleFavorite(_ id: String) -> Bool {
        guard canEdit, let entry = try? editor?.vault.entry(id: id) else { return false }
        var tags = entry.tags.filter { !EntryRow.isFavoriteTag($0) }
        if tags.count == entry.tags.count { tags.append(EntryRow.favoriteTag) }
        let text = tags.isEmpty ? nil : tags.joined(separator: ";")
        return run(.editEntry(entryId: id, changes: [.setTags(tags: text)])) != nil
    }

    @discardableResult
    public func moveEntry(_ id: String, to group: String) -> Bool {
        guard canEdit else { return false }
        return run(.moveEntry(entryId: id, toGroupId: group)) != nil
    }

    /// The selected entry, when there is one to delete.
    public var canDeleteSelectedEntry: Bool { canEdit && !ui.isCovered && library.selectedEntryID != nil }

    /// Command-Delete: to the recycle bin at once (undoable); asks first when the entry
    /// would be removed for good.
    public func deleteSelectedEntry() {
        guard canEdit, let id = library.selectedEntryID else { return }
        let row = library.visibleEntries.first { $0.id == id }
        let permanent = row?.inRecycleBin == true || !(info?.recycleBinEnabled ?? true)
        if permanent {
            ui.confirmation = .deleteEntry(id: id, title: row?.title ?? "")
        } else {
            deleteEntry(id)
        }
    }

    @discardableResult
    public func deleteEntry(_ id: String) -> Bool {
        #if os(macOS)
            let next = library.neighbour(of: id)
        #else
            let next: String? = nil  // The phone goes back to the list.
        #endif
        guard run(.deleteEntry(entryId: id)) != nil else { return false }
        if library.editingEntryID == id { library.editingEntryID = nil }
        if library.selectedEntryID == id { library.selectedEntryID = next }
        return true
    }

    public func hasPassword(_ id: String) -> Bool {
        (try? editor?.vault.entry(id: id).fields.contains { $0.name == "Password" && $0.hasValue }) ?? false
    }

    /// The entry is in the recycle bin: it can be restored, that is moved out of it.
    public func isInRecycleBin(_ id: String) -> Bool {
        (try? editor?.vault.entry(id: id).inRecycleBin) ?? false
    }

    /// The group an entry or a group is in now.
    func parentID(of item: MovingItem) -> String? {
        switch item {
        case .entry(let id): try? editor?.vault.entry(id: id).groupId
        case .group(let id): GroupNode.parent(of: id, in: library.groups)
        }
    }

    /// `item` can go into `group`: not where it is already, and a group not into itself.
    public func canMove(_ item: MovingItem, to group: String) -> Bool {
        guard canEdit, parentID(of: item) != group else { return false }
        if case .group(let id) = item { return canMoveGroup(id, to: group) }
        return true
    }

    @discardableResult
    public func move(_ item: MovingItem, to group: String) -> Bool {
        guard canMove(item, to: group) else { return false }
        switch item {
        case .entry(let id): return moveEntry(id, to: group)
        case .group(let id): return moveGroup(id, to: group)
        }
    }

    // MARK: Recycle bin

    /// The database has a recycle bin group (it may be empty).
    public var hasRecycleBin: Bool { info?.recycleBinId != nil }

    public func requestEmptyRecycleBin() {
        guard canEdit, hasRecycleBin else { return }
        ui.confirmation = .emptyRecycleBin
    }

    @discardableResult
    public func emptyRecycleBin() -> Bool {
        run(.emptyRecycleBin) != nil
    }

    /// Carries out a confirmed action.
    public func confirm(_ pending: PendingConfirmation) {
        ui.confirmation = nil
        switch pending {
        case .deleteGroup(let id, _, _): deleteGroup(id)
        case .emptyRecycleBin: emptyRecycleBin()
        case .deleteEntry(let id, _): deleteEntry(id)
        case .mergeFile(let url): Task { await mergeFile(url) }
        case .exportCSV:
            #if os(macOS)
                Task { await exportCSV() }
            #endif
        }
    }

    // MARK: Export

    #if os(macOS)
        /// Asks where to save the CSV file and writes it.
        private func exportCSV() async {
            guard let url = await CSVSavePanel.run() else { return }
            await exportCSV(to: url)
        }
    #endif

    /// Writes the CSV file; a failure sets `ui.exportFailed`.
    func exportCSV(to url: URL) async {
        guard let editor else { return }
        do {
            let csv = try await editor.exportCSV()
            try await offMain { try PrivateFile.write(csv, to: url) }
        } catch {
            ui.exportFailed = true
        }
    }

    // MARK: Merge

    public var canMerge: Bool {
        !ui.isCovered && editor.map { !$0.isSaving && !$0.isClosing && !$0.recoveryOnly && !ui.isMerging } == true
    }

    /// Adds what another copy of this database has; it is then saved like any other change.
    func mergeFile(_ url: URL) async {
        guard let editor, !ui.isMerging else { return }
        ui.isMerging = true
        defer { ui.isMerging = false }
        do {
            if try await !editor.mergeFile(url) { ui.mergeResult = .nothingNew }
        } catch {
            ui.mergeResult = .failed
        }
    }

    // MARK: Undo

    public var canUndo: Bool { editor?.canUndo ?? false }
    public var canRedo: Bool { editor?.canRedo ?? false }

    public func undo() {
        guard let editor, editor.canUndo else { return }
        do { try editor.undo() } catch { ui.actionFailed = true }
    }

    public func redo() {
        guard let editor, editor.canRedo else { return }
        do { try editor.redo() } catch { ui.actionFailed = true }
    }

    // MARK: Saving

    public var canSave: Bool { editor?.hasUnsavedChanges == true && editor?.isSaving == false }

    public func save() {
        guard let editor else { return }
        Task { await editor.save() }
    }

    // MARK: Internals

    /// Applies `command`; a refusal sets `ui.actionFailed` and returns nil.
    private func run(_ command: Command) -> ApplyResult? {
        guard let editor else { return nil }
        do {
            return try editor.apply(command)
        } catch {
            ui.actionFailed = true
            return nil
        }
    }
}

extension GroupNode {
    /// The node with `id` in `tree`, searched depth first.
    static func find(_ id: String, in tree: [GroupNode]) -> GroupNode? {
        for node in tree {
            if node.id == id { return node }
            if let found = find(id, in: node.children ?? []) { return found }
        }
        return nil
    }

    /// The id of the group that holds the group `id`.
    static func parent(of id: String, in tree: [GroupNode]) -> String? {
        for node in tree {
            let children = node.children ?? []
            if children.contains(where: { $0.id == id }) { return node.id }
            if let found = parent(of: id, in: children) { return found }
        }
        return nil
    }

    /// This group's id and those of every group inside it.
    var allIDs: Set<String> {
        var ids: Set<String> = [id]
        for child in children ?? [] { ids.formUnion(child.allIDs) }
        return ids
    }
}
