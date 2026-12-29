// The entries of the chosen list (UX.md, Main layout): two-line rows beside the details, or the
// table with its sortable columns. Both are a SwiftUI `Table`, so that keys, drag and drop, the
// context menu and quick row insertion are the same.

import SwiftUI

extension EntryRow {
    /// `modified` as a non-optional key for sorting (entries without a date sort first).
    var modifiedSortKey: Date { modified ?? .distantPast }
}

/// The entry list.
public struct EntryTableView: View {
    @Bindable var library: LibraryModel
    /// Editing (drag to a group, context menu); nil for a read-only library.
    let actions: SessionActions?
    /// Two-line rows without column headers.
    let isList: Bool
    /// The width decides which columns there is room for.
    @State private var width: CGFloat = 1000

    /// A row with two lines. AppKit is told so while rows are inserted.
    static let listRowHeight: CGFloat = 50

    public init(library: LibraryModel, actions: SessionActions? = nil, isList: Bool = false) {
        self.library = library
        self.actions = actions
        self.isList = isList
    }

    public var body: some View {
        ScrollViewReader { proxy in
            Group {
                if isList { list } else { table }
            }
            .contextMenu(forSelectionType: EntryRow.ID.self) { ids in
                if let id = ids.first { menu(for: id) }
            } primaryAction: { ids in
                // Double-click or Return opens the editor.
                guard actions != nil, let id = ids.first else { return }
                library.selectedEntryID = id
                library.editingEntryID = id
            }
            #if os(macOS)
                .quickRowInsertion(rowHeight: isList ? Self.listRowHeight : nil) { library.visibleEntries }
            #endif
            .onAppear {
                // Not for one of the first rows, which are in sight: a table that has just come
                // would hide the ones above it.
                if let id = library.selectedEntryID, !library.visibleEntries.prefix(5).contains(where: { $0.id == id }) {
                    proxy.scrollTo(id)
                }
            }
            .onChange(of: library.selectedEntryID) { _, id in
                if let id, library.canNavigateMatches { proxy.scrollTo(id) }
            }
            .task(id: library.entryToShow) {
                guard let id = library.entryToShow else { return }
                // The table takes the new row in first.
                try? await Task.sleep(for: .milliseconds(100))
                guard !Task.isCancelled else { return }
                if !library.visibleEntries.prefix(5).contains(where: { $0.id == id }) { proxy.scrollTo(id) }
                library.entryToShow = nil
            }
        }
        .accessibilityLabel(Text(L("Entries")))
        .overlay { emptyMessage }
    }

    private var list: some View {
        Table(of: EntryRow.self, selection: $library.selectedEntryID) {
            TableColumn(L("Title")) { row in
                EntryRowLabel(row: row, library: library, tileSize: 30)
                    .frame(height: Self.listRowHeight - 8)  // the table's own margins
            }
        } rows: {
            rows
        }
        #if os(macOS)
            .tableColumnHeaders(.hidden)
            .alternatingRowBackgrounds(.disabled)
        #endif
    }

    private var table: some View {
        Table(of: EntryRow.self, selection: $library.selectedEntryID, sortOrder: $library.sortOrder) {
            TableColumn(L("Title"), value: \.title) { row in
                HStack(spacing: 7) {
                    EntryIcon(row: row, library: library, size: 16)
                    Group {
                        if row.title.isEmpty { Text(L("Untitled")) } else { Text(verbatim: row.title) }
                    }
                    .fontWeight(.medium)
                    Spacer(minLength: 0)
                    // At the end of the column, and the title keeps most of the room.
                    EntryMarks(row: row)
                }
                .lineLimit(1)
            }
            .width(min: 170, ideal: 230)
            TableColumn(L("User Name"), value: \.userName)
                .width(min: 90, ideal: 150)
            if width >= 430 {
                TableColumn(L("Website"), value: \.url) { row in Text(verbatim: shortAddress(row.url)) }
                    .width(min: 80, ideal: 140)
            }
            if width >= 540 {
                TableColumn(L("Modified"), value: \.modifiedSortKey) { row in
                    if let date = row.modified {
                        Text(date, format: .dateTime.year().month(.abbreviated).day())
                            .foregroundStyle(.secondary)
                    } else {
                        Text("")
                    }
                }
                .width(min: 84, ideal: 96)
            }
        } rows: {
            rows
        }
        #if os(macOS)
            // Stripes would run through the message.
            .alternatingRowBackgrounds(library.visibleEntries.isEmpty ? .disabled : .enabled)
        #endif
        .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { width = $0 }
    }

    private var rows: some TableRowContent<EntryRow> {
        ForEach(library.visibleEntries) { row in
            // Dragged onto a sidebar group, the entry moves there.
            TableRow(row)
                .itemProvider {
                    guard actions != nil else { return nil }
                    return ItemReference.entry(row.id).itemProvider(scope: library.dragScope)
                }
        }
    }

    @ViewBuilder private func menu(for id: EntryRow.ID) -> some View {
        if let actions {
            let row = library.visibleEntries.first { $0.id == id }
            // Through the details, which hold the clipboard rules and the message.
            Button(L("Copy User Name")) { detail(id)?.copyUserName() }
                .disabled(row?.userName.isEmpty != false)
            Button(L("Copy Password")) { detail(id)?.copyPassword() }
                .disabled(!actions.hasPassword(id))
            if row?.hasOneTimeCode == true {
                Button(L("Copy One-Time Code")) { detail(id)?.copyOneTimeCode() }
            }
            Divider()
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
            Divider()
            Button(L("Delete")) {
                library.selectedEntryID = id
                actions.deleteSelectedEntry()
            }
        }
    }

    private func detail(_ id: EntryRow.ID) -> EntryDetailModel? {
        library.selectedEntryID = id
        return library.detail
    }

    @ViewBuilder private var emptyMessage: some View {
        if library.visibleEntries.isEmpty {
            if !library.searchText.isEmpty {
                ContentUnavailableView.search(text: library.searchText)
            } else if let actions, library.selection != .smart(.recycleBin), library.hasNoEntries {
                ContentUnavailableView {
                    Label(L("No Entries Yet"), systemImage: "key")
                } description: {
                    Text(L("Add your first login, or import passwords from another app."))
                } actions: {
                    Button(L("New Entry")) { actions.newEntry() }.buttonStyle(.borderedProminent)
                    Button(L("Import…")) { actions.ui.sheet = .importEntries }
                }
            } else {
                ContentUnavailableView(
                    L("No Entries"), systemImage: "tray",
                    description: Text(L("This list has no entries.")))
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
