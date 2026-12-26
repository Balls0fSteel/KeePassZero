// The entry editor (UX.md, Editing): a grouped form with the standard
// fields, generator, strength, tags, expiry, custom fields, attachments and icon; Cancel
// (Escape) and Save (Command-Return).

import KPZCore
import SwiftUI
import UniformTypeIdentifiers

/// Edits one entry's draft. `close` runs after a save, cancel or delete.
public struct EntryEditorView: View {
    @Bindable var model: EntryEditorModel
    var close: () -> Void

    @State private var showPassword = false
    @FocusState private var titleFocused: Bool
    @State private var showGenerator = false
    /// Made when the popover first opens (a model draws a password when created).
    @State private var generator: GeneratorModel?
    @State private var showIcons = false
    @State private var importing = false
    @State private var importFailed = false
    @State private var savingAttachment: String?
    @State private var confirmDelete = false

    public init(model: EntryEditorModel, close: @escaping () -> Void = {}) {
        self.model = model
        self.close = close
    }

    public var body: some View {
        Form {
            mainSection
            OneTimeCodeSection(model: model)
            PasskeySection(model: model)
            Section { notesEditor } header: { Text(L("Notes")) }
            Section { tagsAndExpiry } header: { Text(L("Tags and Expiry")) }
            customFieldsSection
            attachmentsSection
            #if os(iOS)
            if !model.isNew {
                Section {
                    Button(role: .destructive) { confirmDelete = true } label: {
                        Text(model.deletesPermanently ? "Delete Permanently" : "Move to Recycle Bin")
                    }
                }
            }
            #endif
        }
        .formStyle(.grouped)
        #if os(macOS)
            // Else the keys go to the button that deletes the entry. The window picks its first
            // control when it becomes the key window, which can be after the task has run.
            .defaultFocus($titleFocused, true)
            .task {
                titleFocused = true
                try? await Task.sleep(for: .milliseconds(200))
                if !titleFocused { titleFocused = true }
            }
        #else
            .task { if model.isNew { titleFocused = true } }
        #endif
        .safeAreaInset(edge: .top, spacing: 0) {
            if model.entryChanged {
                Label(L("This entry changed or was removed. Copy any edits you need before reopening it."),
                      systemImage: "exclamationmark.triangle")
                    .fixedSize(horizontal: false, vertical: true)
                    .padding()
            }
        }
        #if os(iOS)
        .autocorrectionDisabled()
        .textInputAutocapitalization(.never)
        .safeAreaInset(edge: .bottom, spacing: 0) {
            if model.failed || !model.isValid || model.isDirty {
                VStack {
                    if model.failed || !model.isValid {
                        Text(model.failed ? "Could not apply this edit." : "Check the marked fields.")
                            .foregroundStyle(.red)
                    }
                    if model.isDirty {
                        Text("Locking keeps valid unfinished edits in encrypted recovery.")
                            .font(.footnote).foregroundStyle(.secondary)
                    }
                }
                .frame(maxWidth: .infinity)
                .padding(.horizontal)
                .padding(.vertical, 6)
                .background(.bar)
            }
        }
        .toolbar {
            ToolbarItem(placement: .cancellationAction) {
                Button(L("Cancel")) { model.cancel(); close() }
            }
            ToolbarItem(placement: .confirmationAction) {
                Button(L("Save")) { if model.save() { close() } }
                    .disabled(!model.canSave || !model.isDirty)
            }
        }
        #else
        .safeAreaInset(edge: .bottom, spacing: 0) { bottomBar }
        #endif
        .fileImporter(
            isPresented: $importing, allowedContentTypes: [.item], allowsMultipleSelection: true
        ) { result in
            guard case .success(let urls) = result else { return }
            Task { @MainActor in
                do { try await model.importFiles(urls) }
                catch { importFailed = !model.isClosed }
            }
        }
        .alert(Text(L("No files were added. Check file access, size and duplicate names.")), isPresented: $importFailed) {
            Button(L("OK")) {}
        }
        .savesAttachment($savingAttachment) { model.attachmentData($0) }
        .confirmationDialog(
            Text(model.deletesPermanently ? L("Delete this entry permanently?") : L("Move to Recycle Bin")), isPresented: $confirmDelete
        ) {
            Button(role: .destructive) {
                if model.delete() != nil { close() }
            } label: {
                Text(L("Delete"))
            }
        } message: {
            if model.deletesPermanently { Text(L("It cannot be restored from the recycle bin.")) }
        }
    }

    // MARK: Main fields

    @ViewBuilder private var mainSection: some View {
        Section {
            HStack(spacing: 10) {
                iconButton
                TextField(text: $model.draft.title, prompt: Text(L("Title"))) {
                    Text(L("Title"))
                }
                .labelsHidden()
                .font(.title3.weight(.semibold))
                .multilineTextAlignment(.leading)
                .focused($titleFocused)
            }
            EditorRow(L("User Name")) {
                TextField(text: $model.draft.userName) { Text(L("User Name")) }
                    #if os(iOS)
                        .keyboardType(.emailAddress)
                    #endif
            }
            passwordRow
            if !model.draft.password.isEmpty {
                LabeledContent {
                    StrengthMeter(estimate: model.passwordStrength)
                } label: {
                    Text(L("Strength"))
                }
            }
            EditorRow(L("Website")) {
                TextField(text: $model.draft.url) { Text(L("Website")) }
                    #if os(iOS)
                        .keyboardType(.URL)
                    #endif
            }
        }
    }

    private var passwordRow: some View {
        EditorRow(L("Password")) {
            HStack(spacing: Self.buttonSpacing) {
                Group {
                    if showPassword {
                        // Editable text: the value is visible only while the toggle is on.
                        TextField(text: $model.draft.password) { Text(L("Password")) }
                    } else {
                        SecureField(text: $model.draft.password) { Text(L("Password")) }
                    }
                }
                .labelsHidden()
                .font(.system(.body, design: .monospaced))
                .autocorrectionDisabled()
                Button {
                    showPassword.toggle()
                } label: {
                    Image(systemName: showPassword ? "eye.slash" : "eye")
                }
                .buttonStyle(.borderless)
                .accessibilityLabel(Text(showPassword ? L("Hide Password") : L("Show Password")))
                .help(Text(showPassword ? L("Hide") : L("Show")))
                Button {
                    if generator == nil { generator = model.makeGenerator() }
                    showGenerator = true
                } label: {
                    Image(systemName: "dice")
                }
                .buttonStyle(.borderless)
                .accessibilityLabel(Text(L("Password Generator")))
                .help(Text(L("Password Generator")))
                .popover(isPresented: $showGenerator, arrowEdge: .bottom) {
                    if let generator {
                        GeneratorView(model: generator) { data in
                            model.draft.password = String(decoding: data, as: UTF8.self)
                            showGenerator = false
                        }
                    }
                }
            }
        }
    }

    /// A finger needs more room between two buttons than a pointer.
    #if os(macOS)
        private static let buttonSpacing: CGFloat = 6
    #else
        private static let buttonSpacing: CGFloat = 18
    #endif

    private var iconButton: some View {
        Button {
            showIcons = true
        } label: {
            if let id = model.draft.customIconID {
                DatabaseIcon(model: model, id: id).frame(width: 32, height: 32)
                    .clipShape(.rect(cornerRadius: 7, style: .continuous))
            } else {
                EntryIcon(
                    iconID: model.draft.iconID, customIconID: nil, title: model.draft.title,
                    images: nil, size: 32)
            }
        }
        .buttonStyle(.borderless)
        .accessibilityLabel(Text(L("Icon")))
        .accessibilityValue(Text(model.draft.customIconID == nil ? L("Icon \(model.draft.iconID)") : L("Custom Icon")))
        .help(Text(L("Choose Icon")))
        .popover(isPresented: $showIcons, arrowEdge: .bottom) {
            IconPicker(model: model) { showIcons = false }
        }
    }

    private var notesEditor: some View {
        TextEditor(text: $model.draft.notes)
            .font(.body)
            .frame(minHeight: 80)
            .accessibilityLabel(Text(L("Notes")))
    }

    @ViewBuilder private var tagsAndExpiry: some View {
        EditorRow(L("Tags")) {
            TextField(text: $model.draft.tagsText, prompt: Text(L("Separate tags with commas"))) {
                Text(L("Tags"))
            }
        }
        Toggle(
            isOn: Binding(
                get: { model.draft.expires != nil },
                set: { on in
                    model.draft.expires =
                        on ? Calendar.current.date(byAdding: .year, value: 1, to: .now) : nil
                })
        ) {
            Text(L("Expires"))
        }
        if let expires = model.draft.expires {
            DatePicker(
                selection: Binding(get: { expires }, set: { model.draft.expires = $0 }),
                displayedComponents: [.date, .hourAndMinute]
            ) {
                Text(L("Expiry Date"))
            }
        }
    }

    // MARK: Custom fields

    private var customFieldsSection: some View {
        Section {
            ForEach(model.draft.fields) { field in
                CustomFieldEditorRow(model: model, field: field)
            }
            Button {
                model.addField()
            } label: {
                Label(L("Add Field"), systemImage: "plus")
            }
            .buttonStyle(.borderless)
        } header: {
            Text(L("Custom Fields"))
        }
    }

    // MARK: Attachments

    private var attachmentsSection: some View {
        Section {
            // Files of other apps may repeat a name.
            let repeated = repeatedNames(model.draft.attachments.map(\.name))
            ForEach(Array(model.draft.attachments.enumerated()), id: \.offset) { index, item in
                HStack {
                    Image(systemName: "paperclip").accessibilityHidden(true)
                    Text(item.name)
                    if let size = item.size {
                        Text(Int64(clamping: size), format: .byteCount(style: .file))
                            .foregroundStyle(.secondary)
                            .monospacedDigit()
                    }
                    Spacer()
                    Button {
                        savingAttachment = item.name
                    } label: {
                        Image(systemName: "square.and.arrow.down")
                    }
                    .buttonStyle(.borderless)
                    .disabled(repeated.contains(index))
                    .accessibilityLabel(Text(L("Save \(item.name) As…")))
                    .help(Text(L("Save As…")))
                    Button {
                        model.removeAttachment(item.name)
                    } label: {
                        Image(systemName: "minus.circle")
                    }
                    .buttonStyle(.borderless)
                    .accessibilityLabel(Text(L("Remove \(item.name)")))
                    .help(Text(L("Remove")))
                }
                .accessibilityElement(children: .contain)
                if repeated.contains(index) { RepeatedNameNote() }
            }
            Button {
                importing = true
            } label: {
                Label(L("Add File…"), systemImage: "plus")
            }
            .buttonStyle(.borderless)
            .disabled(model.importingFiles)
            if model.importingFiles { ProgressView() }
        } header: {
            Text(L("Attachments"))
        }
    }

    // MARK: Buttons

    private var bottomBar: some View {
        HStack {
            if !model.isNew {
                Button(role: .destructive) {
                    if model.deletesPermanently {
                        confirmDelete = true
                    } else if model.delete() != nil {
                        close()
                    }
                } label: {
                    Text(model.inRecycleBin ? L("Delete") : L("Move to Recycle Bin"))
                }
                .fixedSize()
            }
            if model.failed {
                Label(L("The entry could not be saved."), systemImage: "exclamationmark.triangle")
                    .foregroundStyle(.red)
                    .font(.callout)
            } else if !model.isValid {
                Text(L("Fix the marked fields to save."))
                    .foregroundStyle(.secondary)
                    .font(.callout)
            }
            Spacer()
            Button {
                model.cancel()
                close()
            } label: {
                Text(L("Cancel"))
            }
            .keyboardShortcut(.cancelAction)
            Button {
                if model.save() { close() }
            } label: {
                Text(L("Save"))
            }
            .keyboardShortcut(.return, modifiers: .command)
            .buttonStyle(.borderedProminent)
            .disabled(!model.canSave)
        }
        .padding(.horizontal, 20)
        .padding(.vertical, 10)
        .background(.bar)
    }
}

/// A field with its name: beside it on the Mac, above it on a phone, where a filled field
/// would otherwise not say what it is.
private struct EditorRow<Content: View>: View {
    let title: LocalizedStringResource
    let content: Content

    init(_ title: LocalizedStringResource, @ViewBuilder content: () -> Content) {
        self.title = title
        self.content = content()
    }

    var body: some View {
        #if os(macOS)
            LabeledContent { content.labelsHidden() } label: { Text(title) }
        #else
            VStack(alignment: .leading, spacing: 3) {
                Text(title)
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .accessibilityHidden(true)
                content.labelsHidden()
            }
        #endif
    }
}

/// One custom field: name, value (concealed when protected), protect, reveal, remove.
struct CustomFieldEditorRow: View {
    let model: EntryEditorModel
    let field: CustomFieldDraft

    private var isRevealed: Bool { model.revealedFields.contains(field.id) }

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            fields
            if let problem = model.problem(for: field.id) {
                Text(Self.message(problem))
                    .font(.caption)
                    .foregroundStyle(.red)
            }
        }
        .accessibilityElement(children: .contain)
    }

    #if os(macOS)
        private var fields: some View {
            HStack(spacing: 6) {
                name.frame(maxWidth: 160)
                valueField
                    .labelsHidden()
                    .autocorrectionDisabled()
                buttons
            }
        }
    #else
        /// Under each other: a phone is too narrow for both.
        private var fields: some View {
            HStack(spacing: 14) {
                VStack(alignment: .leading, spacing: 3) {
                    name.font(.caption).foregroundStyle(.secondary)
                    valueField
                        .labelsHidden()
                        .autocorrectionDisabled()
                }
                buttons
            }
        }
    #endif

    private var name: some View {
        TextField(
            text: Binding(get: { field.name }, set: { model.setName($0, of: field.id) }),
            prompt: Text(L("Name"))
        ) {
            Text(L("Field Name"))
        }
        .labelsHidden()
        .accessibilityLabel(Text(L("Field Name")))
    }

    @ViewBuilder private var buttons: some View {
        if field.isProtected {
            Button {
                model.toggleReveal(field.id)
            } label: {
                Image(systemName: isRevealed ? "eye.slash" : "eye")
            }
            .buttonStyle(.borderless)
            .accessibilityLabel(Text(isRevealed ? L("Hide Value") : L("Show Value")))
            .help(Text(isRevealed ? L("Hide") : L("Show")))
        }
        Toggle(
            isOn: Binding(
                get: { field.isProtected },
                set: { model.setProtected($0, of: field.id) })
        ) {
            Image(systemName: field.isProtected ? "lock.fill" : "lock.open")
        }
        .toggleStyle(.button)
        .buttonStyle(.borderless)
        .accessibilityLabel(Text(L("Protect Value")))
        .help(Text(L("Protect Value")))
        Button {
            model.removeField(field.id)
        } label: {
            Image(systemName: "minus.circle")
        }
        .buttonStyle(.borderless)
        .accessibilityLabel(Text(L("Remove Field")))
        .help(Text(L("Remove")))
    }

    @ViewBuilder private var valueField: some View {
        let value = Binding(get: { field.value }, set: { model.setValue($0, of: field.id) })
        if field.isProtected && !isRevealed {
            SecureField(text: value, prompt: Text(L("Value"))) { Text(L("Field Value")) }
                .accessibilityLabel(Text(L("Field Value")))
        } else {
            TextField(text: value, prompt: Text(L("Value"))) { Text(L("Field Value")) }
                .accessibilityLabel(Text(L("Field Value")))
        }
    }

    static func message(_ problem: FieldProblem) -> LocalizedStringResource {
        switch problem {
        case .emptyName: L("Give the field a name.")
        case .duplicateName: L("Another field has this name.")
        case .reservedName: L("This name belongs to a standard field.")
        case .managedName: L("This name is used for one-time codes or passkeys.")
        }
    }
}

/// An image kept in the database, or a placeholder when it cannot be shown.
private struct DatabaseIcon: View {
    let model: EntryEditorModel
    let id: String
    @State private var thumbnail: CGImage?

    var body: some View {
        Group {
            if let thumbnail {
                Image(decorative: thumbnail, scale: 2).resizable().scaledToFit()
            } else {
                Image(systemName: "photo")
            }
        }
        .task(id: id) {
            thumbnail = model.customIconData(id).flatMap(CustomIconImages.thumbnail)
        }
    }
}

/// Custom icons use the database's UUIDs. Picking a standard icon clears that UUID.
struct IconPicker: View {
    let model: EntryEditorModel
    var done: () -> Void
    private let columns = Array(repeating: GridItem(.fixed(28), spacing: 4), count: 10)

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            if !model.customIcons.isEmpty {
                Text(L("Custom Icons")).font(.headline)
                ScrollView {
                    LazyVGrid(columns: columns, spacing: 4) {
                        ForEach(model.customIcons, id: \.id) { icon in
                            let selected = model.draft.customIconID == icon.id
                            Button {
                                model.setCustomIcon(icon.id)
                                done()
                            } label: {
                                DatabaseIcon(model: model, id: icon.id)
                                    .frame(width: 20, height: 20)
                                    .padding(3)
                                    .background(selected ? Color.accentColor.opacity(0.25) : .clear,
                                                in: .rect(cornerRadius: 5))
                            }
                            .buttonStyle(.borderless)
                            .accessibilityLabel(Text(icon.name ?? String(localized: "Custom Icon", bundle: .module)))
                            .accessibilityAddTraits(selected ? .isSelected : [])
                        }
                    }
                }
                .frame(width: 320, height: CGFloat(min(4, (model.customIcons.count + 9) / 10) * 32))
                Divider()
                Text(L("Standard Icons")).font(.headline)
            }
            standardIcons
        }
        .frame(width: 320)
        .padding(10)
    }

    private var standardIcons: some View {
        let selection = model.draft.customIconID == nil ? model.draft.iconID : nil
        return LazyVGrid(columns: columns, spacing: 4) {
            ForEach(0...EntryEditorModel.maxIconID, id: \.self) { id in
                Button {
                    model.setIcon(id)
                    done()
                } label: {
                    Image(systemName: StandardIcon.symbol(id))
                        .frame(width: 26, height: 26)
                        .background(
                            selection == id ? Color.accentColor.opacity(0.25) : .clear,
                            in: .rect(cornerRadius: 5))
                }
                .buttonStyle(.borderless)
                .accessibilityLabel(Text(L("Icon \(id)")))
                .accessibilityAddTraits(selection == id ? .isSelected : [])
            }
        }
    }
}
