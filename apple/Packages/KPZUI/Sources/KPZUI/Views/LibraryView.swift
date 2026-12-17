// The three columns of an unlocked database (UX.md, Main layout).

import SwiftUI

/// Sidebar, entry table, detail.
public struct LibraryView: View {
    @Bindable var library: LibraryModel
    /// Called by the toolbar's Lock button.
    var onLock: (() -> Void)?

    public init(library: LibraryModel, onLock: (() -> Void)? = nil) {
        self.library = library
        self.onLock = onLock
    }

    public var body: some View {
        NavigationSplitView {
            SidebarView(library: library)
                .navigationSplitViewColumnWidth(min: 160, ideal: 210, max: 320)
        } content: {
            EntryTableView(library: library)
                .navigationSplitViewColumnWidth(min: 340, ideal: 520)
        } detail: {
            EntryDetailView(
                detail: library.detail,
                tags: library.visibleEntries.first { $0.id == library.selectedEntryID }?.tags
                    ?? [])
        }
        .searchable(text: $library.searchText, prompt: Text(L("Search")))
        .toolbar {
            ToolbarItem(placement: .primaryAction) {
                Button {
                    onLock?()
                } label: {
                    Label(L("Lock"), systemImage: "lock")
                }
                .help(Text(L("Lock this database")))
                .disabled(onLock == nil)
            }
        }
    }
}

extension SmartList {
    fileprivate var title: LocalizedStringResource {
        switch self {
        case .allEntries: L("All Entries")
        case .oneTimeCodes: L("One-Time Codes")
        case .expiring: L("Expiring")
        case .recycleBin: L("Recycle Bin")
        }
    }

    fileprivate var symbol: String {
        switch self {
        case .allEntries: "tray.full"
        case .oneTimeCodes: "timer"
        case .expiring: "calendar.badge.exclamationmark"
        case .recycleBin: "trash"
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
        List(selection: $library.selection) {
            if !library.groups.isEmpty {
                Section(L("Groups")) {
                    OutlineGroup(library.groups, children: \.children) { group in
                        Label(group.name, systemImage: "folder")
                            .tag(SidebarItem.group(group.id))
                    }
                }
            }
            Section(L("Smart Lists")) {
                ForEach(SmartList.allCases, id: \.self) { list in
                    Label(list.title, systemImage: list.symbol)
                        .tag(SidebarItem.smart(list))
                }
            }
            if !library.tags.isEmpty {
                Section(L("Tags")) {
                    ForEach(library.tags, id: \.self) { tag in
                        Label(tag, systemImage: "tag")
                            .tag(SidebarItem.tag(tag))
                    }
                }
            }
        }
        .listStyle(.sidebar)
        .accessibilityLabel(Text(L("Groups, smart lists and tags")))
    }
}
