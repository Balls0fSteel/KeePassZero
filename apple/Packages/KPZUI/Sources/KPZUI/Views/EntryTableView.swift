// The sortable entry table (UX.md, Main layout, Entry table).

import SwiftUI

extension EntryRow {
    /// `modified` as a non-optional key for sorting (entries without a date sort first).
    var modifiedSortKey: Date { modified ?? .distantPast }
}

/// The sortable entry table.
public struct EntryTableView: View {
    @Bindable var library: LibraryModel
    /// Editing (drag to a group, context menu); nil for a read-only library.
    let actions: SessionActions?

    public init(library: LibraryModel, actions: SessionActions? = nil) {
        self.library = library
        self.actions = actions
    }

    public var body: some View {
        ScrollViewReader { proxy in
            table
                #if os(macOS)
                    .quickRowInsertion { library.visibleEntries }
                #endif
                .onAppear {
                    if let id = library.selectedEntryID { proxy.scrollTo(id) }
                }
                .onChange(of: library.selectedEntryID) { _, id in
                    if let id, library.canNavigateMatches { proxy.scrollTo(id) }
                }
        }
    }

    private var table: some View {
        Table(of: EntryRow.self, selection: $library.selectedEntryID, sortOrder: $library.sortOrder) {
            TableColumn(L("Title"), value: \.title) { row in
                HStack(spacing: 6) {
                    EntryIcon(row: row, library: library, size: 14)
                        .foregroundStyle(.secondary)
                    Text(row.title)
                    if row.isFavorite {
                        Image(systemName: "star.fill")
                            .foregroundStyle(.secondary)
                            .accessibilityLabel(Text(L("Favorite")))
                    }
                    if row.hasOneTimeCode {
                        Image(systemName: "timer")
                            .foregroundStyle(.secondary)
                            .accessibilityLabel(Text(L("Has a one-time code")))
                    }
                }
            }
            TableColumn(L("User Name"), value: \.userName)
            TableColumn(L("URL"), value: \.url)
            TableColumn(L("Modified"), value: \.modifiedSortKey) { row in
                if let date = row.modified {
                    Text(date, format: .dateTime.year().month(.abbreviated).day())
                } else {
                    Text("")
                }
            }
        } rows: {
            ForEach(library.visibleEntries) { row in
                // Dragged onto a sidebar group, the entry moves there.
                TableRow(row)
                    .itemProvider {
                        guard actions != nil else { return nil }
                        return ItemReference.entry(row.id).itemProvider(scope: library.dragScope)
                    }
            }
        }
        .contextMenu(forSelectionType: EntryRow.ID.self) { ids in
            if let actions, let id = ids.first {
                Button(editLabel) {
                    library.selectedEntryID = id
                    library.editingEntryID = id
                }
                if actions.isInRecycleBin(id) {
                    Button(L("Restore…")) { actions.ui.moving = .entry(id) }
                } else {
                    Button(actions.isFavorite(id) ? L("Remove from Favorites") : L("Add to Favorites")) {
                        actions.toggleFavorite(id)
                    }
                    Button(L("Duplicate")) { actions.duplicateEntry(id) }
                    Button(L("Move to…")) { actions.ui.moving = .entry(id) }
                }
                Button(L("Delete")) {
                    library.selectedEntryID = id
                    actions.deleteSelectedEntry()
                }
            }
        } primaryAction: { ids in
            // Double-click or Return opens the editor.
            guard actions != nil, let id = ids.first else { return }
            library.selectedEntryID = id
            library.editingEntryID = id
        }
        .accessibilityLabel(Text(L("Entries")))
        .overlay {
            if library.visibleEntries.isEmpty {
                if library.searchText.isEmpty {
                    ContentUnavailableView(
                        L("No Entries"), systemImage: "tray",
                        description: Text(L("This list has no entries.")))
                } else {
                    ContentUnavailableView.search(text: library.searchText)
                }
            }
        }
    }

    private var editLabel: LocalizedStringResource {
        #if os(macOS)
            L("Edit in New Window")
        #else
            L("Edit")
        #endif
    }
}
