// The entry editor (UX.md, Editing): a grouped form with the standard
// fields, generator, strength, tags, expiry, custom fields, attachments and icon; Cancel
// (Escape) and Save (Command-Return).

import ImageIO
import KPZCore
import SwiftUI
import UniformTypeIdentifiers

/// Edits one entry's draft. `close` runs after a save, cancel or delete.
public struct EntryEditorView: View {
    @Bindable var model: EntryEditorModel
    var close: () -> Void

    @State private var showPassword = false
    @State private var showGenerator = false
    /// Made when the popover first opens (a model draws a password when created).
    @State private var generator: GeneratorModel?
    @State private var showIcons = false
    @State private var importing = false
    @State private var importFailed = false
    @State private var exportFailed = false
    @State private var exportFile: AttachmentFile?
    @State private var exportName = ""
    @State private var exporting = false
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
            VStack {
                if model.failed || !model.isValid {
                    Text(model.failed ? "Could not apply this edit." : "Check the marked fields.")
                        .foregroundStyle(.red)
                }
                if model.isDirty {
                    Text("Locking keeps valid unfinished edits in encrypted recovery.")
                        .font(.footnote).foregroundStyle(.secondary)
                }
            }.padding(.horizontal).background(.bar)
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
        .alert(Text(L("The attachment could not be saved.")), isPresented: $exportFailed) {
            Button(L("OK")) {}
        }
        .fileExporter(
            isPresented: $exporting, document: exportFile, contentType: .data,
            defaultFilename: exportName
        ) { result in
            if case .failure(let error) = result, (error as? CocoaError)?.code != .userCancelled {
                exportFailed = true
            }
            // The bytes are not kept once written (or refused).
            exportFile = nil
        }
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
            LabeledContent {
                HStack {
                    TextField(text: $model.draft.title, prompt: Text(L("Title"))) {
                        Text(L("Title"))
                    }
                    .labelsHidden()
                    iconButton
                }
            } label: {
                Text(L("Title"))
            }
            TextField(text: $model.draft.userName) { Text(L("User Name")) }
            passwordRow
            if !model.draft.password.isEmpty {
                LabeledContent {
                    StrengthMeter(estimate: model.passwordStrength)
                } label: {
                    Text(L("Strength"))
                }
            }
            TextField(text: $model.draft.url) { Text(L("URL")) }
        }
    }

    private var passwordRow: some View {
        LabeledContent {
            HStack(spacing: 6) {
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
        } label: {
            Text(L("Password"))
        }
    }

    private var iconButton: some View {
        Button {
            showIcons = true
        } label: {
            if let id = model.draft.customIconID {
                DatabaseIcon(model: model, id: id).frame(width: 20, height: 20)
            } else {
                Image(systemName: StandardIcon.symbol(model.draft.iconID))
                    .frame(width: 20)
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
        TextField(text: $model.draft.tagsText, prompt: Text(L("Separate tags with commas"))) {
            Text(L("Tags"))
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
            ForEach(model.draft.attachments) { item in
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
                        let opened = model.exportAttachment(item.name) { data in
                            exportFile = AttachmentFile(data: data)
                        }
                        if opened {
                            exportName = item.name
                            exporting = true
                        } else { exportFailed = true }
                    } label: {
                        Image(systemName: "square.and.arrow.down")
                    }
                    .buttonStyle(.borderless)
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

/// One custom field: name, value (concealed when protected), protect, reveal, remove.
struct CustomFieldEditorRow: View {
    let model: EntryEditorModel
    let field: CustomFieldDraft

    private var isRevealed: Bool { model.revealedFields.contains(field.id) }

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            HStack(spacing: 6) {
                TextField(
                    text: Binding(get: { field.name }, set: { model.setName($0, of: field.id) }),
                    prompt: Text(L("Name"))
                ) {
                    Text(L("Field Name"))
                }
                .labelsHidden()
                .frame(maxWidth: 160)
                .accessibilityLabel(Text(L("Field Name")))
                valueField
                    .labelsHidden()
                    .autocorrectionDisabled()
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
            if let problem = model.problem(for: field.id) {
                Text(Self.message(problem))
                    .font(.caption)
                    .foregroundStyle(.red)
            }
        }
        .accessibilityElement(children: .contain)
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

/// Decode only a small thumbnail of an embedded icon.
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
            thumbnail = nil
            guard let data = model.customIconData(id),
                let source = CGImageSourceCreateWithData(data as CFData, nil),
                CGImageSourceGetType(source) as String? == UTType.png.identifier
            else { return }
            thumbnail = CGImageSourceCreateThumbnailAtIndex(source, 0, [
                kCGImageSourceCreateThumbnailFromImageAlways: true,
                kCGImageSourceThumbnailMaxPixelSize: 64,
            ] as CFDictionary)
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

/// The bytes of an attachment for the file exporter.
struct AttachmentFile: FileDocument {
    static var readableContentTypes: [UTType] { [.data] }

    var data: Data

    init(data: Data) { self.data = data }

    init(configuration: ReadConfiguration) throws {
        data = configuration.file.regularFileContents ?? Data()
    }

    func fileWrapper(configuration: WriteConfiguration) throws -> FileWrapper {
        FileWrapper(regularFileWithContents: data)
    }
}
