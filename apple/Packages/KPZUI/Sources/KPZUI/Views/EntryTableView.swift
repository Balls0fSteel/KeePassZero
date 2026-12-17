// The sortable entry table (UX.md, Main layout, Entry table).

import SwiftUI

extension EntryRow {
    /// `modified` as a non-optional key for sorting (entries without a date sort first).
    var modifiedSortKey: Date { modified ?? .distantPast }
}

/// The sortable entry table.
public struct EntryTableView: View {
    @Bindable var library: LibraryModel

    public init(library: LibraryModel) {
        self.library = library
    }

    public var body: some View {
        Table(library.visibleEntries, selection: $library.selectedEntryID, sortOrder: $library.sortOrder) {
            TableColumn(L("Title"), value: \.title) { row in
                HStack(spacing: 6) {
                    Text(row.title)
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
                    Text(date, format: .dateTime.year().month().day().hour().minute())
                } else {
                    Text("")
                }
            }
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
}
