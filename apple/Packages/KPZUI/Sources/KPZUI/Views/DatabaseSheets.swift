// The database sheets (M5; UX.md, Settings): Database Settings, Change Master Key and New
// Database. Each applies through its model (DatabaseForms.swift) and saves.

import KPZCore
import UniformTypeIdentifiers
import SwiftUI

// MARK: - Database settings

/// Database > Database Settings…
public struct DatabaseSettingsView: View {
    @Bindable var model: DatabaseSettingsModel
    @Environment(\.dismiss) private var dismiss

    public init(model: DatabaseSettingsModel) {
        self.model = model
    }

    public var body: some View {
        VStack(spacing: 0) {
            Form {
                Section(L("General")) {
                    TextField(text: $model.name) { Text(L("Name")) }
                    TextField(text: $model.descriptionText, axis: .vertical) { Text(L("Description")) }
                        .lineLimit(2...4)
                    TextField(text: $model.defaultUserName) { Text(L("Default user name")) }
                        .help(Text(L("Filled in for new entries by apps that use it.")))
                }
                Section(L("Recycle Bin and History")) {
                    Toggle(isOn: $model.recycleBinEnabled) { Text(L("Move deleted items to the recycle bin")) }
                    Toggle(isOn: $model.limitHistoryItems) { Text(L("Limit versions kept per entry")) }
                    if model.limitHistoryItems {
                        Stepper(value: $model.historyMaxItems, in: DatabaseSettingsModel.historyItemsRange) {
                            Text(L("Versions: \(model.historyMaxItems)"))
                        }
                    }
                    Toggle(isOn: $model.limitHistorySize) { Text(L("Limit history size per entry")) }
                    if model.limitHistorySize {
                        Stepper(value: $model.historyMaxSizeMiB, in: DatabaseSettingsModel.historySizeRange) {
                            Text(L("Size: \(model.historyMaxSizeMiB) MiB"))
                        }
                    }
                }
                Section {
                    Picker(selection: $model.cipher) {
                        Text(verbatim: "ChaCha20").tag(CipherKind.chaCha20)
                        Text(verbatim: "AES-256").tag(CipherKind.aes256)
                        Text(verbatim: "Twofish").tag(CipherKind.twofish)
                    } label: {
                        Text(L("Cipher"))
                    }
                    Picker(selection: $model.kdf) {
                        Text(verbatim: "Argon2id").tag(KdfChoice.argon2id)
                        Text(verbatim: "Argon2d").tag(KdfChoice.argon2d)
                        Text(verbatim: "AES-KDF").tag(KdfChoice.aesKdf)
                    } label: {
                        Text(L("Key derivation"))
                    }
                    switch model.kdf {
                    case .argon2id, .argon2d:
                        Stepper(value: $model.argonMemoryMiB, in: DatabaseSettingsModel.memoryRange, step: 16) {
                            Text(L("Memory: \(model.argonMemoryMiB) MiB"))
                        }
                        Stepper(value: $model.argonIterations, in: DatabaseSettingsModel.iterationRange) {
                            Text(L("Iterations: \(model.argonIterations)"))
                        }
                        Stepper(value: $model.argonParallelism, in: DatabaseSettingsModel.parallelismRange) {
                            Text(L("Parallelism: \(model.argonParallelism)"))
                        }
                    case .aesKdf:
                        Stepper(value: $model.aesRounds, in: DatabaseSettingsModel.aesRoundsRange, step: 100_000) {
                            Text(L("Rounds: \(model.aesRounds)"))
                        }
                    }
                } header: {
                    Text(L("Encryption"))
                } footer: {
                    Text(L("The cipher encrypts the file; ChaCha20 and AES-256 are both strong, Twofish is for older apps. The key derivation makes each password guess slow: more memory and iterations slow attackers down, and unlocking too. Argon2id is recommended; AES-KDF is for apps that know nothing newer."))
                        .font(.callout)
                        .foregroundStyle(.secondary)
                }
            }
            .formStyle(.grouped)

            if model.failed {
                Text(L("The settings could not be changed."))
                    .foregroundStyle(.red)
                    .padding(.horizontal)
            }
            SheetButtons(
                confirmTitle: L("Save"), canConfirm: model.hasChanges && !model.isApplying,
                isBusy: model.isApplying, cancel: { dismiss() },
                confirm: {
                    Task {
                        if await model.apply() { dismiss() }
                    }
                })
        }
        .frame(minWidth: 460, idealWidth: 500, minHeight: 560)
        .accessibilityLabel(Text(L("Database Settings")))
    }
}

// MARK: - Credentials

/// New password twice with a strength meter, and an optional key file.
struct CredentialsFields: View {
    @Bindable var form: CredentialsForm
    @State private var pickingKeyFile = false

    var body: some View {
        SecureField(text: $form.password) { Text(L("Password")) }
            .textContentType(.newPassword)
        SecureField(text: $form.confirmation) { Text(L("Repeat password")) }
            .textContentType(.newPassword)
        if form.showsMismatch {
            Label {
                Text(L("The passwords do not match."))
            } icon: {
                Image(systemName: "exclamationmark.circle").accessibilityHidden(true)
            }
            .foregroundStyle(.red)
            .font(.callout)
        }
        if form.strength != nil {
            StrengthMeter(estimate: form.strength)
        }
        LabeledContent {
            HStack {
                if let url = form.keyFileURL {
                    // The file name only, never the path (rule 4).
                    Text(verbatim: url.lastPathComponent)
                        .lineLimit(1)
                        .truncationMode(.middle)
                    Button(L("Remove")) { form.keyFileURL = nil }
                        .accessibilityLabel(Text(L("Remove key file")))
                } else {
                    Text(L("None")).foregroundStyle(.secondary)
                }
                Button(L("Choose…")) { pickingKeyFile = true }
                    .accessibilityLabel(Text(L("Choose key file")))
            }
        } label: {
            Text(L("Key file (optional)"))
        }
        .fileImporter(isPresented: $pickingKeyFile, allowedContentTypes: [.item]) { result in
            if case .success(let url) = result { form.keyFileURL = url }
        }
    }
}

/// Database > Change Master Key…
public struct ChangeMasterKeyView: View {
    @Bindable var model: ChangeMasterKeyModel
    @Environment(\.dismiss) private var dismiss

    public init(model: ChangeMasterKeyModel) {
        self.model = model
    }

    public var body: some View {
        VStack(spacing: 0) {
            Form {
                Section {
                    CredentialsFields(form: model.form)
                } header: {
                    Text(L("New Master Key"))
                } footer: {
                    Text(L("From the next save on, only the new password and key file open this database, also on other devices. Backups keep the old key."))
                        .font(.callout)
                        .foregroundStyle(.secondary)
                }
            }
            .formStyle(.grouped)
            if model.failed {
                Text(L("The master key could not be changed."))
                    .foregroundStyle(.red)
                    .padding(.horizontal)
            }
            SheetButtons(
                confirmTitle: L("Change Master Key"),
                canConfirm: model.form.isComplete && !model.isApplying, isBusy: model.isApplying,
                cancel: {
                    model.form.clear()
                    dismiss()
                },
                confirm: {
                    Task {
                        if await model.apply() { dismiss() }
                    }
                })
        }
        .frame(minWidth: 440, minHeight: 340)
        .accessibilityLabel(Text(L("Change Master Key")))
    }
}

/// File > New Database…: name and credentials, then a save panel.
public struct NewDatabaseView: View {
    @Bindable var model: NewDatabaseModel
    /// Asks where to save (a save panel); nil when cancelled.
    let chooseLocation: @MainActor (String) async -> URL?
    /// Creates the database at the URL; the sheet closes when it returns true.
    let create: @MainActor (URL) async -> Bool
    @Environment(\.dismiss) private var dismiss

    public init(
        model: NewDatabaseModel, chooseLocation: @escaping @MainActor (String) async -> URL?,
        create: @escaping @MainActor (URL) async -> Bool
    ) {
        self.model = model
        self.chooseLocation = chooseLocation
        self.create = create
    }

    public var body: some View {
        VStack(spacing: 0) {
            Form {
                Section {
                    TextField(text: $model.name) { Text(L("Name")) }
                } header: {
                    Text(L("New Database"))
                }
                Section {
                    CredentialsFields(form: model.form)
                } header: {
                    Text(L("Master Key"))
                } footer: {
                    Text(L("The password cannot be recovered if you forget it. Use a long passphrase you can remember, or keep a copy somewhere safe."))
                        .font(.callout)
                        .foregroundStyle(.secondary)
                }
            }
            .formStyle(.grouped)
            if let failure = model.failure {
                Text(Self.message(failure))
                    .foregroundStyle(.red)
                    .padding(.horizontal)
            }
            SheetButtons(
                confirmTitle: L("Create…"), canConfirm: model.isComplete && !model.isCreating,
                isBusy: model.isCreating,
                cancel: {
                    model.form.clear()
                    dismiss()
                },
                confirm: {
                    Task {
                        let name = model.name.trimmingCharacters(in: .whitespacesAndNewlines)
                        guard let url = await chooseLocation(name) else { return }
                        if await create(url) { dismiss() }
                    }
                })
        }
        .frame(minWidth: 440, minHeight: 400)
        .accessibilityLabel(Text(L("New Database")))
    }

    static func message(_ failure: NewDatabaseModel.CreateFailure) -> LocalizedStringResource {
        switch failure {
        case .fileExists:
            L("A file with this name already exists there. Choose another name; existing files are never replaced.")
        case .keyFileUnreadable: L("The key file could not be read.")
        case .writeFailed: L("The database could not be created.")
        }
    }
}

/// Cancel and a default button, with a spinner while busy.
struct SheetButtons: View {
    let confirmTitle: LocalizedStringResource
    let canConfirm: Bool
    let isBusy: Bool
    let cancel: () -> Void
    let confirm: () -> Void

    var body: some View {
        HStack {
            if isBusy {
                ProgressView().controlSize(.small)
                    .accessibilityLabel(Text(L("Working…")))
            }
            Spacer()
            Button(L("Cancel"), action: cancel)
                .keyboardShortcut(.cancelAction)
            Button(action: confirm) { Text(confirmTitle) }
                .keyboardShortcut(.defaultAction)
                .disabled(!canConfirm)
        }
        .padding()
    }
}

#if os(macOS)
    import AppKit

    /// The New Database sheet with its model and the save panel; `onCreated` gets the new,
    /// unlocked session.
    struct NewDatabaseSheet: View {
        let app: AppModel
        let onCreated: @MainActor (DatabaseSession) -> Void
        @State private var model = NewDatabaseModel()

        var body: some View {
            NewDatabaseView(
                model: model,
                chooseLocation: { name in await Self.runSavePanel(suggestedName: name) },
                create: { url in
                    guard let session = await model.create(at: url, in: app) else { return false }
                    onCreated(session)
                    return true
                })
        }

        /// Asks where to save the new database (`.kdbx`).
        static func runSavePanel(suggestedName: String) async -> URL? {
            let panel = NSSavePanel()
            if let kdbx = UTType(filenameExtension: "kdbx") { panel.allowedContentTypes = [kdbx] }
            panel.nameFieldStringValue = "\(suggestedName).kdbx"
            panel.canCreateDirectories = true
            panel.message = String(localized: "Choose where to save the new database.", bundle: .module)
            panel.prompt = String(localized: "Create", bundle: .module)
            let response = await withCheckedContinuation { continuation in
                panel.begin { continuation.resume(returning: $0) }
            }
            return response == .OK ? panel.url : nil
        }
    }
#endif
