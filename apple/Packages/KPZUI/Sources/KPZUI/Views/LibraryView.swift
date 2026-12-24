// The three columns of an unlocked database (UX.md, Main layout), with the editing that is
// not the entry editor's (M5): groups in the sidebar (new, rename inline, delete, drag and
// drop), the save state and banners, the database sheets and confirmations.

import KPZCore
import KPZPlatform
import SwiftUI
import UniformTypeIdentifiers

/// Sidebar, entry table, detail.
public struct LibraryView: View {
    @Bindable var library: LibraryModel
    /// Editing and saving; nil for a library without a vault (previews, snapshots).
    let editor: DatabaseEditor?
    @Bindable var ui: SessionUIState
    /// Called by the toolbar's Lock button.
    var onLock: (() -> Void)?
    let searchFocused: FocusState<Bool>.Binding?
    /// The selected entry beside the list or below it.
    let detailPosition: DetailPosition
    @FocusState private var localSearch: Bool

    public init(
        library: LibraryModel, editor: DatabaseEditor? = nil, ui: SessionUIState = SessionUIState(),
        detailPosition: DetailPosition = .right, searchFocused: FocusState<Bool>.Binding? = nil,
        onLock: (() -> Void)? = nil
    ) {
        self.detailPosition = detailPosition
        self.library = library
        self.editor = editor
        self.ui = ui
        self.onLock = onLock
        self.searchFocused = searchFocused
    }

    private var actions: SessionActions? {
        editor.map { SessionActions(library: library, editor: $0, ui: ui) }
    }

    public var body: some View {
        columns
        .toolbar {
            if let actions {
                ToolbarItem(placement: .primaryAction) {
                    Button {
                        actions.newEntry()
                    } label: {
                        Label(L("New Entry"), systemImage: "plus")
                    }
                    .help(Text(L("Add an entry to the selected group")))
                }
            }
            if let editor {
                ToolbarItem(placement: .primaryAction) {
                    SaveStateButton(editor: editor)
                }
            }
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
        .sheet(item: $ui.sheet) { sheet in
            if let editor {
                switch sheet {
                case .databaseSettings: DatabaseSettingsSheet(editor: editor)
                case .changeMasterKey: ChangeMasterKeySheet(editor: editor)
                case .health: HealthSheet(editor: editor) { library.reveal(entry: $0) }
                case .importEntries: ImportSheet(editor: editor)
                }
            }
        }
        .alert(
            confirmationTitle, isPresented: confirmationShown, presenting: ui.confirmation
        ) { pending in
            Button(role: .destructive) {
                actions?.confirm(pending)
            } label: {
                Text(Self.confirmButton(pending))
            }
            Button(L("Cancel"), role: .cancel) { ui.confirmation = nil }
        } message: { pending in
            Text(Self.confirmMessage(pending))
        }
        .alert(Text(L("The change could not be made.")), isPresented: $ui.actionFailed) {
            Button(L("OK")) {}
        }
        .alert(Text(CSVExportWarning.failure), isPresented: $ui.exportFailed) {
            Button(L("OK")) {}
        }
    }

    @ViewBuilder private var columns: some View {
        switch detailPosition {
        case .right:
            NavigationSplitView {
                sidebar
            } content: {
                entryList
                    .navigationSplitViewColumnWidth(min: 340, ideal: 520)
            } detail: {
                VStack(spacing: 0) {
                    searchField
                        .padding(10)
                    Divider()
                    entryPane
                }
                .navigationSplitViewColumnWidth(min: 280, ideal: 360)
                .frame(minWidth: 280, minHeight: 0, maxHeight: .infinity)
            }
        case .below:
            NavigationSplitView {
                sidebar
            } detail: {
                VStack(spacing: 0) {
                    searchField
                        .frame(maxWidth: 360)
                        .frame(maxWidth: .infinity, alignment: .trailing)
                        .padding(10)
                    Divider()
                    stackedPanes
                }
                .frame(minWidth: 440, minHeight: 0, maxHeight: .infinity)
            }
        }
    }

    @ViewBuilder private var stackedPanes: some View {
        #if os(macOS)
            VSplitView {
                entryList
                    .frame(minHeight: 110, idealHeight: 260, maxHeight: .infinity)
                    .background(SplitPositionMemory(name: "KPZDetailBelow"))
                entryPane
                    .frame(minHeight: 140, idealHeight: 260, maxHeight: .infinity)
            }
        #else
            VStack(spacing: 0) {
                entryList
                Divider()
                entryPane
            }
        #endif
    }

    private var sidebar: some View {
        SidebarView(library: library, actions: actions)
            .navigationSplitViewColumnWidth(min: 160, ideal: 210, max: 320)
    }

    private var entryList: some View {
        VStack(spacing: 0) {
            if let editor { EditorStatusBanners(editor: editor) }
            EntryTableView(library: library, actions: actions)
        }
    }

    private var entryPane: some View {
        EntryPane(library: library, editor: editor)
            .frame(maxWidth: .infinity, maxHeight: .infinity)
    }

    /// Inside a pane, never in the toolbar: there the split view's tracking separator
    /// draws through it, and the field can start left of the divider.
    private var searchField: some View {
        HStack {
            Image(systemName: "magnifyingglass").foregroundStyle(.secondary)
            TextField(L("Search"), text: $library.searchText)
                .textFieldStyle(.plain)
                .focused(searchFocused ?? $localSearch)
                #if os(macOS)
                    .onExitCommand { library.searchText = "" }
                #endif
            if !library.searchText.isEmpty {
                Button { library.searchText = "" } label: {
                    Image(systemName: "xmark.circle.fill")
                }
                .buttonStyle(.plain)
                .accessibilityLabel(Text(L("Clear search")))
            }
        }
        .padding(.horizontal, 10).padding(.vertical, 6)
        .background(.quaternary, in: Capsule())
    }

    private var confirmationShown: Binding<Bool> {
        Binding(
            get: { ui.confirmation != nil },
            set: { if !$0 { ui.confirmation = nil } })
    }

    private var confirmationTitle: Text {
        switch ui.confirmation {
        case .deleteGroup(_, let name, _): Text(L("Delete the group “\(name)”?"))
        case .emptyRecycleBin: Text(L("Empty the recycle bin?"))
        case .deleteEntry(_, let title): Text(L("Delete “\(title)” for good?"))
        case .exportCSV: Text(CSVExportWarning.title)
        case nil: Text(verbatim: "")
        }
    }

    static func confirmButton(_ pending: PendingConfirmation) -> LocalizedStringResource {
        switch pending {
        case .deleteGroup: L("Delete Group")
        case .emptyRecycleBin: L("Empty Recycle Bin")
        case .deleteEntry: L("Delete Entry")
        case .exportCSV: CSVExportWarning.button
        }
    }

    static func confirmMessage(_ pending: PendingConfirmation) -> LocalizedStringResource {
        switch pending {
        case .deleteGroup(_, _, let permanent):
            permanent
                ? L("The group and everything in it are removed. This database has no recycle bin; Undo can still bring them back until the database locks.")
                : L("The group and everything in it move to the recycle bin.")
        case .emptyRecycleBin:
            L("Everything in the recycle bin is removed. Undo can still bring it back until the database locks.")
        case .deleteEntry:
            L("The entry is removed, not moved to a recycle bin. Undo can still bring it back until the database locks.")
        case .exportCSV: CSVExportWarning.message
        }
    }
}

/// The menu items that place the entry details: View menu and Database Options.
struct DetailPositionPicker: View {
    @Bindable var settings: AppSettings

    var body: some View {
        Picker(L("Layout"), selection: $settings.detailPosition) {
            Label(L("Details on the Right"), systemImage: "rectangle.split.3x1").tag(DetailPosition.right)
            Label(L("Details Below the List"), systemImage: "rectangle.split.1x2").tag(DetailPosition.below)
        }
        .pickerStyle(.inline)
    }
}

#if os(macOS)
    /// Lets AppKit remember the divider of the split view around it under `name` (a
    /// position only, in the app's own defaults).
    struct SplitPositionMemory: NSViewRepresentable {
        let name: String

        func makeNSView(context: Context) -> NSView { Finder(name: name) }
        func updateNSView(_ view: NSView, context: Context) {}

        private final class Finder: NSView {
            let name: String

            init(name: String) {
                self.name = name
                super.init(frame: .zero)
            }

            @available(*, unavailable) required init?(coder: NSCoder) { nil }

            override func viewDidMoveToWindow() {
                super.viewDidMoveToWindow()
                guard window != nil else { return }
                // After the first layout: restoring before it would be overwritten.
                Task { @MainActor [weak self] in
                    var parent = self?.superview
                    while let view = parent, !(view is NSSplitView) { parent = view.superview }
                    guard let split = parent as? NSSplitView, !split.isVertical,
                        split.autosaveName == nil, let name = self?.name
                    else { return }
                    split.autosaveName = name
                }
            }
        }
    }
#endif

/// The Database Settings sheet, its model made once when the sheet opens.
struct DatabaseSettingsSheet: View {
    let editor: DatabaseEditor
    @State private var model: DatabaseSettingsModel?
    @State private var failed = false
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        Group {
            if let model {
                DatabaseSettingsView(model: model)
            } else if failed {
                VStack(spacing: 16) {
                    Text(L("The settings could not be read."))
                    Button(L("Close")) { dismiss() }
                        .keyboardShortcut(.cancelAction)
                }
                .padding(40)
            } else {
                ProgressView()
                    .padding(40)
            }
        }
        .task {
            do { model = try DatabaseSettingsModel(editor: editor) } catch { failed = true }
        }
    }
}

/// The Change Master Key sheet with one model for as long as it is shown.
private struct ChangeMasterKeySheet: View {
    @State private var model: ChangeMasterKeyModel

    init(editor: DatabaseEditor) {
        _model = State(initialValue: ChangeMasterKeyModel(editor: editor))
    }

    var body: some View { ChangeMasterKeyView(model: model) }
}

/// The import sheet with one model for as long as it is shown.
private struct ImportSheet: View {
    @State private var model: ImportModel

    init(editor: DatabaseEditor) { _model = State(initialValue: ImportModel(editor: editor)) }

    var body: some View { ImportView(model: model) }
}

extension SmartList {
    fileprivate var title: LocalizedStringResource {
        switch self {
        case .allEntries: L("All Entries")
        case .oneTimeCodes: L("One-Time Codes")
        case .passkeys: L("Passkeys")
        case .expiring: L("Expiring")
        case .recycleBin: L("Recycle Bin")
        }
    }

    fileprivate var symbol: String {
        switch self {
        case .allEntries: "tray.full"
        case .oneTimeCodes: "timer"
        case .passkeys: "person.badge.key"
        case .expiring: "calendar.badge.exclamationmark"
        case .recycleBin: "trash"
        }
    }
}

/// Group tree, smart lists, tags.
public struct SidebarView: View {
    @Bindable var library: LibraryModel
    /// Editing; nil for a read-only library.
    let actions: SessionActions?

    public init(library: LibraryModel, actions: SessionActions? = nil) {
        self.library = library
        self.actions = actions
    }

    public var body: some View {
        List(selection: $library.selection) {
            if !library.groups.isEmpty {
                Section(L("Groups")) {
                    GroupTree(nodes: library.groups, library: library, actions: actions)
                }
            }
            Section(L("Smart Lists")) {
                ForEach(SmartList.allCases, id: \.self) { list in
                    Label(list.title, systemImage: list.symbol)
                        .tag(SidebarItem.smart(list))
                        .contextMenu {
                            if list == .recycleBin, let actions {
                                Button(L("Empty Recycle Bin…")) { actions.requestEmptyRecycleBin() }
                                    .disabled(!actions.hasRecycleBin)
                            }
                        }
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

private struct GroupTree: View {
    let nodes: [GroupNode]
    let library: LibraryModel
    let actions: SessionActions?

    var body: some View {
        ForEach(nodes) { group in
            let row = GroupRow(group: group, actions: actions)
            if let children = group.children, !children.isEmpty {
                DisclosureGroup(isExpanded: Binding(
                    get: { library.expandedGroups.contains(group.id) },
                    set: { open in
                        if open { library.expandedGroups.insert(group.id) }
                        else { library.expandedGroups.remove(group.id) }
                    }
                )) {
                    GroupTree(nodes: children, library: library, actions: actions)
                } label: { row }
                .tag(SidebarItem.group(group.id))
            } else {
                row.tag(SidebarItem.group(group.id))
            }
        }
    }
}

/// One group in the sidebar: its name, or a field while it is renamed; a drag source and a
/// drop target for entries and groups; a context menu.
struct GroupRow: View {
    let group: GroupNode
    let actions: SessionActions?
    @State private var name = ""
    @FocusState private var focused: Bool
    @State private var dropTargeted = false

    private var isRenaming: Bool { actions?.ui.renamingGroupID == group.id }

    var body: some View {
        Group {
            if isRenaming, let actions {
                TextField(text: $name) { Text(L("Group name")) }
                    .labelsHidden()
                    .focused($focused)
                    .onAppear {
                        name = group.name
                        focused = true
                    }
                    .onSubmit { actions.renameGroup(group.id, to: name) }
                #if os(macOS)
                    .onExitCommand { actions.ui.renamingGroupID = nil }
                #endif
                    .onChange(of: focused) {
                        if !focused, isRenaming { actions.renameGroup(group.id, to: name) }
                    }
                    .accessibilityLabel(Text(L("Group name")))
            } else {
                Label(group.name, systemImage: "folder")
                    .padding(.vertical, 1)
                    .background(
                        RoundedRectangle(cornerRadius: 4)
                            .strokeBorder(Color.accentColor, lineWidth: dropTargeted ? 2 : 0))
            }
        }
        .onDrag {
            // The root stays where it is; a read-only library drags nothing.
            guard let actions, actions.rootGroupID != group.id else { return NSItemProvider() }
            return ItemReference.group(group.id).itemProvider(scope: actions.library.dragScope)
        }
        .onDrop(of: [ItemReference.type], isTargeted: $dropTargeted) { providers in
            guard let actions else { return false }
            return ItemReference.load(from: providers, into: actions.library) { reference in
                switch reference {
                case .entry(let id): actions.moveEntry(id, to: group.id)
                case .group(let id): actions.moveGroup(id, to: group.id)
                }
            }
        }
        .contextMenu {
            if let actions {
                Button(L("New Group")) {
                    actions.library.selection = .group(group.id)
                    actions.newGroup()
                }
                Button(L("New Entry")) {
                    actions.library.selection = .group(group.id)
                    actions.newEntry()
                }
                Divider()
                Button(L("Rename")) { actions.ui.renamingGroupID = group.id }
                Button(L("Delete…")) { actions.requestDeleteGroup(group.id) }
                    .disabled(!actions.canDeleteGroup(group.id))
            }
        }
        .accessibilityActions {
            if let actions {
                Button(L("Rename")) { actions.ui.renamingGroupID = group.id }
                if actions.canDeleteGroup(group.id) {
                    Button(L("Delete…")) { actions.requestDeleteGroup(group.id) }
                }
            }
        }
    }
}

// MARK: - Drag and drop

/// What is dragged inside the app: an entry or a group, by id. The payload stays in this
/// process (`.ownProcess`), so no id leaves through a drag to another app.
enum ItemReference: Equatable, Sendable {
    case entry(String)
    case group(String)

    static let type = UTType(exportedAs: "org.keepasszero.item-reference", conformingTo: .data)

    var string: String {
        switch self {
        case .entry(let id): "entry:\(id)"
        case .group(let id): "group:\(id)"
        }
    }

    init?(string: String) {
        let parts = string.split(separator: ":", maxSplits: 1).map(String.init)
        guard parts.count == 2, !parts[1].isEmpty else { return nil }
        switch parts[0] {
        case "entry": self = .entry(parts[1])
        case "group": self = .group(parts[1])
        default: return nil
        }
    }

    func payload(scope: UUID) -> Data {
        Data("\(scope.uuidString):\(string)".utf8)
    }

    init?(payload: Data, scope: UUID) {
        let prefix = scope.uuidString + ":"
        guard let text = String(data: payload, encoding: .utf8), text.hasPrefix(prefix) else { return nil }
        self.init(string: String(text.dropFirst(prefix.count)))
    }

    func itemProvider(scope: UUID) -> NSItemProvider {
        let provider = NSItemProvider()
        let data = payload(scope: scope)
        provider.registerDataRepresentation(
            forTypeIdentifier: Self.type.identifier, visibility: .ownProcess
        ) { completion in
            completion(data, nil)
            return nil
        }
        return provider
    }

    /// Reads the first reference among `providers` and hands it to `perform` on the main
    /// actor. False when none carries one.
    static func load(
        from providers: [NSItemProvider], into library: LibraryModel,
        perform: @escaping @MainActor (ItemReference) -> Void
    ) -> Bool {
        guard
            let provider = providers.first(where: {
                $0.hasItemConformingToTypeIdentifier(type.identifier)
            })
        else { return false }
        _ = provider.loadDataRepresentation(forTypeIdentifier: type.identifier) { data, _ in
            Task { @MainActor in
                guard let data, let reference = ItemReference(payload: data, scope: library.dragScope)
                else { return }
                perform(reference)
            }
        }
        return true
    }
}
