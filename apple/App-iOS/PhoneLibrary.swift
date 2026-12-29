import KPZCore
import KPZPlatform
import KPZUI
import LocalAuthentication
import SwiftUI

struct PhoneLibrary: View {
    @Bindable var library: LibraryModel
    let session: DatabaseSession
    @Bindable var phone: PhoneModel
    @State private var newGroup = false
    @State private var groupName = ""
    @State private var recovering = false
    @Binding var activity: ContinuousClock.Instant
    let remembered: Bool
    @State private var groups = false
    @State private var quickFailure = false
    @State private var quickEnabled = false
    @State private var showingEntry = false
    @FocusState private var searching: Bool
    @State private var restored = false
    /// What the entry form does with a scanned one-time code; set while its scanner is open.
    @State private var codeScan: CodeScan?
    @State private var health: HealthModel?
    @State private var showingHealthEntry = false
    @State private var importing: ImportModel?
    @State private var warnExport = false
    @State private var exporting: ExportedFile?
    @State private var history: EntryHistoryModel?
    @AppStorage("phoneListOrder") private var order = EntryListSort.title
    @State private var sheet: PhoneSheet?
    /// What the list, the entry page and the groups sheet each ask or move.
    @State private var listUI = SessionUIState()
    @State private var entryUI = SessionUIState()
    @State private var groupsUI = SessionUIState()

    private enum PhoneSheet: String, Identifiable {
        case settings, masterKey
        var id: Self { self }
    }

    var body: some View {
        List {
            PhoneCloudNotice(session: session, phone: phone)
            if let editor = session.editor {
                if listUI.isMerging {
                    ProgressView("Merging…")
                } else {
                    PhoneSaveStatus(editor: editor, phone: phone)
                }
            }
            Section {
                rows
            } header: {
                listTitle
            }
        }
        .showsCopies(of: showingEntry || showingHealthEntry ? nil : library.detail)
        .sessionConfirmations(actions(listUI), ui: listUI)
        .choosesMergeFile(listUI)
        .searchable(text: $library.searchText, prompt: "Search entries")
        .searchFocused($searching)
        .background {  // Command-F of a hardware keyboard.
            Button("Search entries") { searching = true }
                .keyboardShortcut("f").opacity(0).accessibilityHidden(true)
        }
        // Rows end above the search field instead of showing through it.
        .scrollEdgeEffectStyle(.hard, for: .bottom)
        .autocorrectionDisabled()
        .textInputAutocapitalization(.never)
        .onChange(of: library.searchText) { activity = .now }
        .navigationDestination(isPresented: $showingEntry) {
            entryPage
        }
        .navigationDestination(isPresented: presented($health)) {
            if let health {
                HealthView(model: health, changed: { phone.save() }) { id in
                    library.reveal(entry: id)
                    showingHealthEntry = true
                }
                .navigationTitle("Password Health")
                .navigationBarTitleDisplayMode(.inline)
                .toolbar { lock }
                .navigationDestination(isPresented: $showingHealthEntry) { entryPage }
                .simultaneousGesture(activityGesture)
            }
        }
        .sheet(item: $sheet) { sheet in
            if let editor = session.editor {
                NavigationStack {
                    Group {
                        switch sheet {
                        case .settings: DatabaseSettingsSheet(editor: editor).navigationTitle("Database Settings")
                        case .masterKey: ChangeMasterKeySheet(editor: editor).navigationTitle("Change Master Key")
                        }
                    }
                    .navigationBarTitleDisplayMode(.inline)
                }
                .interactiveDismissDisabled()
                .simultaneousGesture(activityGesture)
                .privacyShield()
            }
        }
        .sheet(isPresented: presented($importing)) {
            if let importing {
                ImportView(model: importing) { phone.save() }
                    .simultaneousGesture(activityGesture)
                    .privacyShield()
            }
        }
        .alert(Text(CSVExportWarning.title), isPresented: $warnExport) {
            Button("Cancel", role: .cancel) {}
            Button(role: .destructive, action: exportCSV) { Text(CSVExportWarning.button) }
        } message: { Text(CSVExportWarning.message) }
        .exports($exporting)
        .sheet(isPresented: Binding(get: { phone.draft != nil }, set: { _ in })) {
            if let draft = phone.draft {
                NavigationStack {
                    EntryEditorView(model: draft) {
                        if draft.createdID != nil {
                            if library.selection != .smart(.allEntries), let group = draft.destination {
                                library.selection = .group(group)
                            }
                            library.searchText = ""
                        }
                        phone.finishForm()
                    }
                    .navigationTitle(draft.isNew ? "New Entry" : "Edit Entry")
                    .navigationBarTitleDisplayMode(.inline)
                }
                .environment(\.scanOneTimeCode) { codeScan = CodeScan(done: $0) }
                .sheet(item: $codeScan) { scan in
                    PhoneScanner(purpose: .oneTimeCode) { code in
                        codeScan = nil
                        activity = .now
                        if case .codeSetup(let url) = code { scan.done(url.absoluteString) }
                    }
                    .privacyShield()
                }
                .interactiveDismissDisabled()
                .simultaneousGesture(activityGesture)
                .onChange(of: draft.draft) { activity = .now }
                .privacyShield()
            }
        }
        // An open entry form finishes first; the setup link waits meanwhile. Not `canEdit`:
        // a save in the background must not close the sheet.
        .sheet(item: Binding(
            get: {
                session.editor?.recoveryOnly == false && phone.draft == nil ? phone.app.codeSetup : nil
            },
            set: { if $0 == nil { phone.app.endCodeSetup() } }
        )) { request in
            PhoneCodeSetup(phone: phone, request: request, session: session) { showingEntry = true }
                .simultaneousGesture(activityGesture)
                .privacyShield()
        }
        .sheet(isPresented: $recovering) {
            BackupRecoveryView(recents: phone.app.recents.items).privacyShield()
        }
        .alert("New Group", isPresented: $newGroup) {
            TextField("Name", text: $groupName)
            Button("Cancel", role: .cancel) { groupName = "" }
            Button("Create") {
                defer { groupName = "" }
                guard let group = targetGroup, let editor = session.editor else { return }
                do {
                    let result = try editor.apply(.addGroup(parentId: group,
                        name: groupName.trimmingCharacters(in: .whitespacesAndNewlines)))
                    if let id = result.createdId { library.selection = .group(id) }
                    library.searchText = ""
                    phone.save()
                } catch { phone.notice = "Could not create the group." }
            }.disabled(groupName.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
        }
        .sheet(isPresented: $groups) {
            NavigationStack {
                SidebarView(library: library, actions: canEdit ? actions(groupsUI) : nil)
                    .sessionConfirmations(actions(groupsUI), ui: groupsUI)
                    .sheet(item: $groupsUI.moving) { move($0, groupsUI) }
                    .navigationTitle("Lists and Groups")
                    .navigationBarTitleDisplayMode(.inline)
                    .onChange(of: library.selection) {
                        library.searchText = ""
                        groups = false
                    }
                    .toolbar { Button("Done") { groups = false } }
            }
            .simultaneousGesture(activityGesture)
            .privacyShield()
        }
        .toolbar {
            ToolbarItemGroup(placement: .topBarTrailing) {
                Button("New Entry", systemImage: "plus") {
                    guard let editor = session.editor, let group = targetGroup else { return }
                    phone.draft = EntryEditorModel(editor: editor, newIn: group)
                }
                .keyboardShortcut("n")
                .disabled(!canEdit || targetGroup == nil)
                lock
                Menu {
                    Button("New Group", systemImage: "folder.badge.plus") { newGroup = true }
                        .disabled(!canEdit || targetGroup == nil)
                    if let editor = session.editor {
                        Button("Undo", systemImage: "arrow.uturn.backward") { revise(editor, redo: false) }
                            .disabled(!editor.canUndo || editor.isSaving)
                        Button("Redo", systemImage: "arrow.uturn.forward") { revise(editor, redo: true) }
                            .disabled(!editor.canRedo || editor.isSaving)
                    }
                    Divider()
                    Button("Password Generator", systemImage: "dice") {
                        phone.generator = GeneratorModel(app: phone.app)
                    }
                    if let editor = session.editor {
                        Button("Database Settings", systemImage: "slider.horizontal.3") { sheet = .settings }
                            .disabled(!canEdit)
                        Button("Change Master Key", systemImage: "key.horizontal") { sheet = .masterKey }
                            .disabled(!canEdit)
                        Divider()
                        Button("Password Health", systemImage: "checkmark.shield") {
                            health = HealthModel(editor: editor)
                        }.disabled(!canEdit)
                        Button("Import…", systemImage: "square.and.arrow.down") {
                            importing = ImportModel(editor: editor)
                        }.disabled(!canEdit)
                        Button("Merge Another File…", systemImage: "arrow.triangle.merge") {
                            listUI.choosingMerge = true
                        }.disabled(actions(listUI)?.canMerge != true)
                        Button("Export as CSV…", systemImage: "square.and.arrow.up") { warnExport = true }
                            .disabled(!canEdit)
                    }
                    Picker(selection: $order) {
                        ForEach(EntryListSort.allCases, id: \.self) { Text($0.title).tag($0) }
                    } label: {
                        Label("Sort By", systemImage: "arrow.up.arrow.down")
                    }
                    .pickerStyle(.menu)
                    Button("Recover a Backup", systemImage: "clock.arrow.circlepath") { recovering = true }
                    Divider()
                    Toggle(biometricTitle, isOn: Binding(get: { quickEnabled }, set: setQuick))
                        .disabled(!quickEnabled && (!session.quickUnlockPossible || !remembered))
                    if !remembered {
                        Text("Remember this database to use Quick Unlock.")
                    } else if !session.quickUnlockPossible {
                        Text("Biometrics require a supported device with Face ID or Touch ID set up.")
                    }
                } label: {
                    Label("Database Options", systemImage: "ellipsis.circle")
                }
            }
        }
        .onChange(of: order, initial: true) { library.sortOrder = order.comparators }
        .onAppear {
            quickEnabled = session.isQuickUnlockEnabled
            if !restored {
                restored = true
                showingEntry = library.selectedEntryID != nil
            }
        }
        .alert("Quick Unlock unavailable", isPresented: $quickFailure) {
            Button("OK") {}
        } message: { Text("Check biometric enrollment and unlock with your password before trying again.") }
        .simultaneousGesture(activityGesture)
    }

    /// The name of the list, which opens the choice of lists and groups.
    private var listTitle: some View {
        Button { groups = true } label: {
            HStack(spacing: 6) {
                Text(library.searchText.isEmpty ? library.selectionTitle : "Search Results")
                    .font(.title2.bold())
                    .foregroundStyle(Color.primary)
                    .lineLimit(2)
                    .multilineTextAlignment(.leading)
                Image(systemName: "chevron.down.circle.fill")
                    .symbolRenderingMode(.hierarchical)
                    .foregroundStyle(.tint)
                    .accessibilityHidden(true)
                Spacer(minLength: 8)
                Text(library.visibleEntries.count, format: .number)
                    .font(.body.monospacedDigit())
                    .foregroundStyle(Color.secondary)
            }
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .textCase(nil)
        .accessibilityHint("Shows lists and groups")
        .padding(.bottom, 4)
    }

    @ViewBuilder private var empty: some View {
        if !library.searchText.isEmpty {
            ContentUnavailableView.search(text: library.searchText)
        } else {
            ContentUnavailableView {
                Label("No Entries", systemImage: "tray")
            } description: {
                Text(library.selection == .smart(.allEntries) ? "Tap + to add your first login." : "This list has no entries.")
            }
        }
    }

    /// The details hold the clipboard rules and the message.
    private func detail(_ id: String) -> EntryDetailModel? {
        library.selectedEntryID = id
        return library.detail
    }

    /// The list does not know which entries have a password.
    private func copyPassword(_ id: String) {
        if detail(id)?.copyPassword() == false { phone.notice = "This entry has no password." }
    }

    @ViewBuilder private var rows: some View {
            if library.selection == .smart(.recycleBin), !library.visibleEntries.isEmpty {
                Button("Empty Recycle Bin…", systemImage: "trash", role: .destructive) {
                    actions(listUI)?.requestEmptyRecycleBin()
                }.disabled(!canEdit)
            }
            if library.visibleEntries.isEmpty {
                empty
            }
            ForEach(library.visibleEntries) { row in
                Button {
                    library.selectedEntryID = row.id
                    showingEntry = true
                } label: {
                    EntryRowLabel(row: row, library: library, tileSize: 36)
                        .padding(.vertical, 3)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .swipeActions(edge: .trailing) {
                    Button("Password", systemImage: "key.fill") { copyPassword(row.id) }
                        .tint(.brand)
                        .accessibilityLabel("Copy Password")
                }
                .swipeActions(edge: .leading) {
                    if !row.userName.isEmpty {
                        Button("User Name", systemImage: "person.fill") { detail(row.id)?.copyUserName() }
                            .tint(.gray)
                            .accessibilityLabel("Copy User Name")
                    }
                }
                .contextMenu {
                    Button("Copy User Name", systemImage: "person") { detail(row.id)?.copyUserName() }
                        .disabled(row.userName.isEmpty)
                    Button("Copy Password", systemImage: "key") { copyPassword(row.id) }
                    if row.hasOneTimeCode {
                        Button("Copy One-Time Code", systemImage: "timer") { detail(row.id)?.copyOneTimeCode() }
                    }
                }
            }
    }

    private var entryPage: some View {
        EntryDetailView(detail: library.detail, showVersions: canEdit ? { showHistory() } : nil)
            .navigationTitle("Entry")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                Button("Edit") { editEntry() }.disabled(!canEdit)
                entryMenu
                lock
            }
            .sessionConfirmations(actions(entryUI), ui: entryUI)
            .sheet(item: $entryUI.moving) { move($0, entryUI) }
            .sheet(item: $history, onDismiss: { phone.save() }) { model in
                HistoryView(model: model) { history = nil }
                    .onDisappear { model.discard() }
                    .simultaneousGesture(activityGesture)
                    .privacyShield()
            }
            // Deleted: there is nothing left to show.
            .onChange(of: library.selectedEntryID) { _, id in
                if id == nil { showingEntry = false; showingHealthEntry = false }
            }
            .safeAreaInset(edge: .bottom) {
                if let editor = session.editor {
                    PhoneSaveStatus(editor: editor, phone: phone)
                        .padding(.horizontal).background(.bar)
                }
            }
            .onDisappear { library.detail?.concealAll() }
            .simultaneousGesture(activityGesture)
    }

    private func showHistory() {
        guard let id = library.selectedEntryID, let editor = session.editor else { return }
        history = EntryHistoryModel(editor: editor, entryID: id)
    }

    private var entryMenu: some View {
        Menu {
            if let id = library.selectedEntryID {
                if library.detail?.inRecycleBin == true {
                    Button("Restore…", systemImage: "arrow.uturn.backward") { entryUI.moving = .entry(id) }
                } else {
                    let favorite = actions(entryUI)?.isFavorite(id) == true
                    Button(favorite ? "Remove from Favorites" : "Add to Favorites",
                           systemImage: favorite ? "star.slash" : "star") {
                        if actions(entryUI)?.toggleFavorite(id) == true { phone.save() }
                    }
                    Button("Duplicate", systemImage: "plus.square.on.square") {
                        if actions(entryUI)?.duplicateEntry(id) != nil { phone.save() }
                    }
                    Button("Move to…", systemImage: "folder") { entryUI.moving = .entry(id) }
                }
                Button("Earlier Versions", systemImage: "clock.arrow.circlepath") {
                    showHistory()
                }
                Divider()
                Button("Delete", systemImage: "trash", role: .destructive) {
                    actions(entryUI)?.deleteSelectedEntry()
                    phone.save()
                }
            }
        } label: {
            Label("Entry Options", systemImage: "ellipsis.circle")
        }
        .disabled(!canEdit)
    }

    /// The shared editing actions; what they ask shows on the screen that owns `ui`.
    private func actions(_ ui: SessionUIState) -> SessionActions? {
        session.editor.map { SessionActions(library: library, editor: $0, ui: ui) }
    }

    @ViewBuilder private func move(_ item: MovingItem, _ ui: SessionUIState) -> some View {
        if let actions = actions(ui) {
            MoveView(actions: actions, item: item) { phone.save() }
                .simultaneousGesture(activityGesture)
                .privacyShield()
        }
    }

    private func presented<Model>(_ model: Binding<Model?>) -> Binding<Bool> {
        Binding(get: { model.wrappedValue != nil }, set: { if !$0 { model.wrappedValue = nil } })
    }

    private func exportCSV() {
        guard let editor = session.editor else { return }
        Task {
            do {
                let csv = try await editor.exportCSV()
                // A lock meanwhile: nothing may be left on disk.
                guard session.library === library, !phone.securing, !phone.blocked else { return }
                let url = try PhoneExport.write(csv, named: "Passwords.csv", fromDatabase: true)
                exporting = ExportedFile(url: url, moves: false)
            } catch {
                phone.notice = String(localized: CSVExportWarning.failure)
            }
        }
    }

    private var targetGroup: String? {
        if case .group(let id) = library.selection { return id }
        return library.groups.first?.id
    }

    private var canEdit: Bool {
        guard let editor = session.editor else { return false }
        return !editor.isSaving && !editor.isClosing && !editor.recoveryOnly
    }

    private func editEntry() {
        guard let editor = session.editor, let id = library.selectedEntryID,
              let form = EntryEditorModel(editor: editor, entryID: id) else {
            phone.notice = "This entry is no longer available."
            return
        }
        phone.draft = form
    }

    private func revise(_ editor: DatabaseEditor, redo: Bool) {
        do {
            if redo { try editor.redo() } else { try editor.undo() }
            phone.save()
        } catch { phone.notice = "The change could not be applied." }
    }

    private var activityGesture: some Gesture {
        DragGesture(minimumDistance: 0).onEnded { _ in activity = .now }
    }

    private var lock: some View {
        Button("Lock", systemImage: "lock.fill") { phone.lock() }
            .keyboardShortcut("l")
    }

    private var biometricTitle: String {
        let context = LAContext()
        _ = context.canEvaluatePolicy(.deviceOwnerAuthenticationWithBiometrics, error: nil)
        return context.biometryType == .touchID ? "Use Touch ID" : "Use Face ID"
    }

    private func setQuick(_ enabled: Bool) {
        quickEnabled = session.setQuickUnlockEnabled(enabled)
        if enabled && (!quickEnabled || !session.unlockForm.canQuickUnlock) {
            quickEnabled = session.setQuickUnlockEnabled(false)
            quickFailure = true
        }
    }
}

private struct CodeScan: Identifiable {
    let id = UUID()
    let done: @MainActor (String) -> Void
}

/// Keeps the setup model for as long as the sheet is open.
private struct PhoneCodeSetup: View {
    let phone: PhoneModel
    let stored: () -> Void
    @State private var model: CodeSetupModel

    init(phone: PhoneModel, request: CodeSetupRequest, session: DatabaseSession, stored: @escaping () -> Void) {
        self.phone = phone
        self.stored = stored
        _model = State(initialValue: CodeSetupModel(app: phone.app, request: request, session: session))
    }

    var body: some View {
        CodeSetupView(model: model) { done in
            phone.app.endCodeSetup()
            guard done else { return }
            stored()
            phone.save()
        }
    }
}
