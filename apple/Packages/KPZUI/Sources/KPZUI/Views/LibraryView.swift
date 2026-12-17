// The three columns of an unlocked database (UX.md, Main layout).

import SwiftUI

/// Sidebar, entry table, detail.
public struct LibraryView: View {
    @Bindable var library: LibraryModel

    public init(library: LibraryModel) {
        self.library = library
    }

    public var body: some View {
        NavigationSplitView {
            SidebarView(library: library)
        } content: {
            EntryTableView(library: library)
        } detail: {
            EntryDetailView(detail: library.detail)
        }
    }
}

/// Group tree, smart lists, tags.
public struct SidebarView: View {
    @Bindable var library: LibraryModel

    public init(library: LibraryModel) {
        self.library = library
    }

    public var body: some View {
        // TODO(wave1): OutlineGroup of groups, smart lists, tags; selection binding.
        List(selection: $library.selection) {
            Section("Groups") {
                ForEach(library.groups) { group in
                    Text(group.name).tag(SidebarItem.group(group.id))
                }
            }
        }
    }
}

/// The sortable entry table.
public struct EntryTableView: View {
    @Bindable var library: LibraryModel

    public init(library: LibraryModel) {
        self.library = library
    }

    public var body: some View {
        // TODO(wave1): columns per UX.md, sortOrder, search field, context menu.
        Table(library.visibleEntries, selection: $library.selectedEntryID) {
            TableColumn("Title", value: \.title)
            TableColumn("User Name", value: \.userName)
        }
    }
}

/// The selected entry's fields.
public struct EntryDetailView: View {
    var detail: EntryDetailModel?

    public init(detail: EntryDetailModel?) {
        self.detail = detail
    }

    public var body: some View {
        // TODO(wave1): field rows, reveal, copy, one-time code countdown.
        if let detail {
            Text(detail.title)
        } else {
            Text("No Selection")
                .foregroundStyle(.secondary)
        }
    }
}
