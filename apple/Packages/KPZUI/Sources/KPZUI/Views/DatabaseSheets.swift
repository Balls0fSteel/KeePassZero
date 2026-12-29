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
    @State private var confirmWeakKdf = false
    @State private var confirmUpgrade = false

    public init(model: DatabaseSettingsModel) {
        self.model = model
    }

    public var body: some View {
        VStack(spacing: 0) {
            Form {
                Section(L("General")) {
                    CaptionedField(L("Name")) {
                        TextField(text: $model.name) { Text(L("Name")) }
                    }
                    CaptionedField(L("Description")) {
                        TextField(text: $model.descriptionText, axis: .vertical) { Text(L("Description")) }
                            .lineLimit(2...4)
                    }
                    CaptionedField(L("Default user name")) {
                        TextField(text: $model.defaultUserName) { Text(L("Default user name")) }
                            .help(Text(L("Filled in for new entries.")))
                    }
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
                    if let weakness = model.kdfWeakness {
                        Label {
                            Text(verbatim: weakness.warning)
                        } icon: {
                            Image(systemName: "exclamationmark.triangle.fill")
                                .foregroundStyle(.orange)
                                .accessibilityLabel(Text(L("Warning")))
                        }
                        .font(.callout)
                        .accessibilityElement(children: .combine)
                    }
                } header: {
                    Text(L("Encryption"))
                } footer: {
                    Text(L("The cipher encrypts the file; ChaCha20 and AES-256 are both strong, Twofish is for older apps. The key derivation makes each password guess slow: more memory and iterations slow attackers down, and unlocking too. Argon2id is recommended; AES-KDF is for apps that know nothing newer."))
                        .font(.callout)
                        // A footer is grey by itself; `.secondary` would halve it again.
                        .foregroundStyle(Color.secondary)
                }
            }
            .formStyle(.grouped)
            .disabled(model.notSaved != nil)

            if model.failed {
                Text(L("The settings could not be changed."))
                    .foregroundStyle(.red)
                    .padding(.horizontal)
            }
            if let failure = model.notSaved {
                NotSavedNotice(
                    text: L("The settings are changed, but the file could not be saved yet."), failure: failure,
                    isBusy: model.isApplying, close: { dismiss() },
                    retry: { Task { if await model.retry() { dismiss() } } })
            } else {
                SheetButtons(
                    confirmTitle: L("Save"), canConfirm: model.hasChanges && !model.isApplying,
                    isBusy: model.isApplying, cancel: { dismiss() },
                    confirm: {
                        if model.needsWeakKdfConfirmation {
                            confirmWeakKdf = true
                        } else {
                            save()
                        }
                    })
            }
        }
        .upgradeQuestion($confirmUpgrade) {
            model.allowUpgrade()
            save()
        }
        .confirmationDialog(
            Text(L("Save with weak key derivation?")), isPresented: $confirmWeakKdf
        ) {
            Button(L("Save Anyway"), role: .destructive, action: save)
            Button(L("Cancel"), role: .cancel) {}
        } message: {
            Text(verbatim: model.kdfWeakness?.warning ?? "")
        }
        #if os(macOS)
            .frame(minWidth: 460, idealWidth: 500, minHeight: 560)
        #endif
        // Else the label goes to the buttons.
        .accessibilityElement(children: .contain)
        .accessibilityLabel(Text(L("Database Settings")))
    }

    private func save() {
        guard !model.needsUpgrade else {
            // After the question before this one has closed.
            Task { confirmUpgrade = true }
            return
        }
        Task {
            if await model.apply() { dismiss() }
        }
    }
}

// MARK: - Credentials

/// New password twice with a strength meter, and an optional key file.
struct CredentialsFields: View {
    @Bindable var form: CredentialsForm
    @State fileprivate var pickingKeyFile = false
    @State private var showPassword = false

    var body: some View {
        HStack {
            PasswordInput(title: L("Password"), text: $form.password, isShown: showPassword)
                .textContentType(.newPassword)
            RevealButton(isShown: $showPassword)
        }
        PasswordInput(title: L("Repeat password"), text: $form.confirmation, isShown: showPassword)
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
        keyFile
        .fileImporter(isPresented: $pickingKeyFile, allowedContentTypes: [.item]) { result in
            if case .success(let url) = result { form.keyFileURL = url }
        }
        if form.newKeyFileURL != nil {
            Label {
                Text(L("New key file saved. Without this file the database cannot be opened. Keep a copy apart from the database."))
                    .fixedSize(horizontal: false, vertical: true)
            } icon: {
                Image(systemName: "exclamationmark.triangle.fill").foregroundStyle(.orange)
                    .accessibilityHidden(true)
            }
            .font(.callout)
        }
    }
}

extension CredentialsFields {
    #if os(macOS)
        private var keyFile: some View {
            LabeledContent {
                HStack {
                    keyFileName
                    if form.keyFileURL != nil { removeButton }
                    chooseButton
                    if form.keyFileURL == nil { NewKeyFileButton(form: form) }
                }
            } label: {
                Text(L("Key file (optional)"))
            }
        }
    #else
        /// A row for each: buttons side by side are too small for a finger.
        private var keyFile: some View {
            Group {
                LabeledContent {
                    keyFileName
                } label: {
                    Text(L("Key file (optional)"))
                }
                chooseButton
                if form.keyFileURL == nil { NewKeyFileButton(form: form) } else { removeButton }
            }
        }
    #endif

    @ViewBuilder private var keyFileName: some View {
        if let url = form.keyFileURL {
            // The file name only, never the path (rule 4).
            Text(verbatim: url.lastPathComponent)
                .lineLimit(1)
                .truncationMode(.middle)
        } else {
            Text(L("None")).foregroundStyle(.secondary)
        }
    }

    private var chooseButton: some View {
        Button(Self.chooseTitle) { pickingKeyFile = true }
            .accessibilityLabel(Text(L("Choose key file")))
    }

    private var removeButton: some View {
        Button(L("Remove")) { form.keyFileURL = nil }
            .accessibilityLabel(Text(L("Remove key file")))
    }

    private static var chooseTitle: LocalizedStringResource {
        #if os(macOS)
            L("Choose…")
        #else
            L("Choose Key File…")
        #endif
    }
}

/// Database > Change Master Key…
public struct ChangeMasterKeyView: View {
    @Bindable var model: ChangeMasterKeyModel
    @Environment(\.dismiss) private var dismiss
    @State private var question: MasterKeyQuestion?
    @State private var confirmUpgrade = false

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
                        // A footer is grey by itself; `.secondary` would halve it again.
                        .foregroundStyle(Color.secondary)
                }
                #if os(macOS)  // The iPhone app has no way to a hardware key.
                Section {
                    Toggle(L("Protect with a hardware key"), isOn: Binding(get: { model.hardwareKey.isOn }, set: { model.hardwareKey.isOn = $0 }))
                        .disabled(model.isApplying)
                        .accessibilityLabel(Text(L("Protect with a hardware key")))
                    if model.hardwareKey.isOn {
                        if model.hadHardwareKey {
                            Toggle(L("Use another key or slot"), isOn: $model.replaceKey)
                                .disabled(model.isApplying)
                        }
                        if !model.hadHardwareKey || model.replaceKey {
                            HardwareKeyPicker(choice: model.hardwareKey, isLocked: model.isApplying)
                        }
                    }
                } header: {
                    Text(L("Hardware Key"))
                } footer: {
                    Text(hardwareKeyFooter)
                        .font(.callout)
                        .foregroundStyle(model.removalLeavesNothing ? Color.red : Color.secondary)
                }
                #endif
            }
            .formStyle(.grouped)
            .disabled(model.notSaved != nil)
            if model.showsTouchPrompt {
                TouchPrompt(cancel: model.cancelKeyWait)
            }
            if let problem = model.keyProblem {
                Text(verbatim: problem.message)
                    .foregroundStyle(.red)
                    .padding(.horizontal)
            } else if model.failed {
                Text(model.keyFileUnreadable
                    ? L("The key file could not be read.") : L("The master key could not be changed."))
                    .foregroundStyle(.red)
                    .padding(.horizontal)
            }
            if let failure = model.notSaved {
                NotSavedNotice(
                    text: L("The master key is changed, but the file could not be saved yet. Until it is, the file opens with the old key."),
                    failure: failure, isBusy: model.isApplying, close: { dismiss() },
                    retry: { Task { if await model.retry() { dismiss() } } })
            } else {
                SheetButtons(
                    confirmTitle: Self.confirmTitle,
                    canConfirm: model.isComplete && !model.isApplying, isBusy: model.isApplying,
                    cancel: {
                        model.close()
                        dismiss()
                    },
                    confirm: {
                        if let asked = model.question { question = asked } else { apply() }
                    })
            }
        }
        .upgradeQuestion($confirmUpgrade) {
            model.allowUpgrade()
            apply()
        }
        .masterKeyQuestion($question, go: apply)
        .onDisappear { model.close() }
        #if os(macOS)
            .frame(minWidth: 440, minHeight: 440)
        #endif
        // Else the label goes to the buttons.
        .accessibilityElement(children: .contain)
        .accessibilityLabel(Text(L("Change Master Key")))
    }

    /// Short on the phone, where it stands beside the title.
    private static var confirmTitle: LocalizedStringResource {
        #if os(macOS)
            L("Change Master Key")
        #else
            L("Change")
        #endif
    }

    private var hardwareKeyFooter: LocalizedStringResource {
        if model.removalLeavesNothing {
            return L("Removing the hardware key needs a password or a key file, or the database would have no key at all.")
        }
        return L("A YubiKey slot set up for challenge-response (HMAC-SHA1). It is asked when you unlock and at every save; touch it when it blinks. Keep a backup key: without it the database cannot be opened.")
    }

    private func apply() {
        guard !model.needsUpgrade else {
            // After the question before this one has closed.
            Task { confirmUpgrade = true }
            return
        }
        Task {
            if await model.apply() { dismiss() }
        }
    }
}

/// The name and the master key of a new database, for the Mac sheet and the iPhone form.
public struct NewDatabaseFields: View {
    @Bindable var model: NewDatabaseModel
    /// Shows why the last try failed (the Mac sheet does so beside its buttons).
    let showsFailure: Bool

    public init(model: NewDatabaseModel, showsFailure: Bool = true) {
        self.model = model
        self.showsFailure = showsFailure
    }

    public var body: some View {
        Section {
            TextField(text: $model.name) { Text(L("Name")) }
        } header: {
            // The iPhone form has a title of its own.
            if !showsFailure { Text(L("New Database")) }
        } footer: {
            if showsFailure, let failure = model.failure {
                NewDatabaseView.message(failure).foregroundStyle(.red)
            }
        }
        Section {
            CredentialsFields(form: model.form)
        } header: {
            Text(L("Master Key"))
        } footer: {
            Label {
                Text(L("Nobody can recover a forgotten master password. Use a long passphrase you can remember, and keep a copy somewhere safe."))
                    .fixedSize(horizontal: false, vertical: true)
            } icon: {
                Image(systemName: "exclamationmark.triangle.fill").foregroundStyle(.orange)
                    .accessibilityHidden(true)
            }
            .font(.callout)
            // A footer is grey by itself; this must be read.
            .foregroundStyle(Color.primary)
        }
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
    @State private var question: MasterKeyQuestion?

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
                NewDatabaseFields(model: model, showsFailure: false)
                Section {
                    HardwareKeyControl(choice: model.hardwareKey, isLocked: model.isCreating)
                } header: {
                    Text(L("Hardware Key"))
                } footer: {
                    Text(L("A YubiKey slot set up for challenge-response (HMAC-SHA1). With it on, a password is optional. Keep a backup key: if you lose the key, the database cannot be opened by anyone, including you."))
                        .font(.callout)
                        // A footer is grey by itself; `.secondary` would halve it again.
                        .foregroundStyle(Color.secondary)
                }
            }
            .formStyle(.grouped)
            if model.showsTouchPrompt {
                TouchPrompt(cancel: model.cancelKeyWait)
            }
            if let failure = model.failure {
                Self.message(failure)
                    .foregroundStyle(.red)
                    .padding(.horizontal)
            }
            SheetButtons(
                confirmTitle: L("Create…"), canConfirm: model.isComplete && !model.isCreating,
                isBusy: model.isCreating,
                cancel: {
                    model.close()
                    dismiss()
                },
                confirm: {
                    if let asked = model.question { question = asked } else { choose() }
                })
        }
        .masterKeyQuestion($question, go: choose)
        .onDisappear { model.close() }
        .frame(minWidth: 440, minHeight: 520)
        // Else the label goes to the buttons.
        .accessibilityElement(children: .contain)
        .accessibilityLabel(Text(L("New Database")))
    }

    private func choose() {
        Task {
            let name = model.name.trimmingCharacters(in: .whitespacesAndNewlines)
            guard let url = await chooseLocation(name) else { return }
            if await create(url) { dismiss() }
        }
    }

    static func message(_ failure: NewDatabaseModel.CreateFailure) -> Text {
        switch failure {
        case .fileExists:
            Text(L("A file with this name already exists there. Choose another name; existing files are never replaced."))
        case .keyFileUnreadable: Text(L("The key file could not be read."))
        case .writeFailed: Text(L("The database could not be created."))
        case .hardwareKey(let problem): Text(verbatim: problem.message)
        }
    }
}

/// Below a form whose change was made but is not in the file yet.
private struct NotSavedNotice: View {
    let text: LocalizedStringResource
    let failure: SaveFailure
    let isBusy: Bool
    let close: () -> Void
    let retry: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            Label {
                Text(text)
            } icon: {
                Image(systemName: "exclamationmark.triangle.fill").foregroundStyle(.orange)
                    .accessibilityHidden(true)
            }
            SaveFailureBanner.text(failure).font(.callout).foregroundStyle(.secondary)
            #if os(macOS)
                HStack {
                    if isBusy { ProgressView().controlSize(.small) }
                    Spacer()
                    Button(L("Close"), action: close).keyboardShortcut(.cancelAction)
                    Button(L("Try Again"), action: retry).keyboardShortcut(.defaultAction).disabled(isBusy)
                }
            #endif
        }
        .fixedSize(horizontal: false, vertical: true)
        .padding()
        #if os(iOS)
            .toolbar {
                SheetToolbar(
                    cancelTitle: L("Close"), confirmTitle: L("Try Again"), canConfirm: !isBusy,
                    isBusy: isBusy, cancel: close, confirm: retry)
            }
        #endif
    }
}

extension View {
    /// Asks before an older file is written in the newer format.
    fileprivate func upgradeQuestion(_ shown: Binding<Bool>, go: @escaping () -> Void) -> some View {
        alert(Text(L("Save in the newer format?")), isPresented: shown) {
            Button(L("Save in the Newer Format"), action: go)
            Button(L("Cancel"), role: .cancel) {}
        } message: {
            Text(L("This database is in an older format. KeePassZero saves KDBX 4.1, which very old apps cannot open. The previous version is backed up."))
        }
    }
}

extension View {
    /// Asks `question` before a master key is used; `go` runs at a yes.
    public func masterKeyQuestion(_ question: Binding<MasterKeyQuestion?>, go: @escaping () -> Void) -> some View {
        alert(
            Text(question.wrappedValue?.title ?? ""),
            isPresented: Binding(
                get: { question.wrappedValue != nil }, set: { if !$0 { question.wrappedValue = nil } }),
            presenting: question.wrappedValue
        ) { asked in
            // After this question has closed.
            Button(role: .destructive) { Task { go() } } label: { Text(asked.button) }
            Button(L("Cancel"), role: .cancel) {}
        } message: { asked in
            Text(asked.message)
        }
    }
}

extension MasterKeyQuestion {
    var title: LocalizedStringResource {
        switch self {
        case .hardwareKeyAlone: L("Protect the database with the hardware key alone?")
        case .noPassword: L("Use no password?")
        case .stopKeyFile: L("Stop using the key file?")
        case .unknownKeyFile: L("Without a key file?")
        }
    }

    var message: LocalizedStringResource {
        switch self {
        case .hardwareKeyAlone:
            L("No password or key file is set. If you lose this key, the database cannot be opened by anyone, including you.")
        case .noPassword(hardwareKey: false):
            L("Anyone who gets the key file and the database can open it.")
        case .noPassword(hardwareKey: true):
            L("Anyone who gets the key file, the hardware key and the database can open it.")
        case .stopKeyFile(hardwareKey: false):
            L("This database opens with a key file now. Afterwards the new password alone opens it.")
        case .stopKeyFile(hardwareKey: true):
            L("This database opens with a key file now. Afterwards the new password and the hardware key open it.")
        case .unknownKeyFile(hardwareKey: false):
            L("The database was opened without typing the master password, so the app cannot tell whether it uses a key file. If it does, choose that file here first. Otherwise the new password alone will open the database.")
        case .unknownKeyFile(hardwareKey: true):
            L("The database was opened without typing the master password, so the app cannot tell whether it uses a key file. If it does, choose that file here first. Otherwise the new password and the hardware key will open the database.")
        }
    }

    var button: LocalizedStringResource {
        switch self {
        case .hardwareKeyAlone: L("Use the Key Alone")
        case .noPassword(hardwareKey: false): L("Use Only the Key File")
        case .noPassword(hardwareKey: true): L("Use No Password")
        case .stopKeyFile: L("Stop Using the Key File")
        case .unknownKeyFile: L("Go On Without")
        }
    }
}

#if os(iOS)
    /// The buttons of a sheet in the bar of its navigation stack: at the bottom of a sheet the
    /// window controls of an iPad cover them.
    struct SheetToolbar: ToolbarContent {
        var cancelTitle: LocalizedStringResource = L("Cancel")
        let confirmTitle: LocalizedStringResource
        let canConfirm: Bool
        var isBusy = false
        let cancel: () -> Void
        let confirm: () -> Void

        var body: some ToolbarContent {
            ToolbarItem(placement: .cancellationAction) {
                Button(action: cancel) { Text(cancelTitle) }.keyboardShortcut(.cancelAction)
            }
            ToolbarItem(placement: .confirmationAction) {
                if isBusy {
                    ProgressView().accessibilityLabel(Text(L("Working…")))
                } else {
                    Button(action: confirm) { Text(confirmTitle) }.disabled(!canConfirm)
                }
            }
        }
    }
#endif

/// Cancel and a default button, with a spinner while busy: below the form on the Mac, in the
/// bar of the sheet's navigation stack on the phone.
struct SheetButtons: View {
    let confirmTitle: LocalizedStringResource
    let canConfirm: Bool
    let isBusy: Bool
    let cancel: () -> Void
    let confirm: () -> Void

    #if os(iOS)
        var body: some View {
            Color.clear.frame(height: 0).toolbar {
                SheetToolbar(
                    confirmTitle: confirmTitle, canConfirm: canConfirm, isBusy: isBusy,
                    cancel: cancel, confirm: confirm)
            }
        }
    #else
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
    #endif
}

#if os(macOS)
    import AppKit

    /// The New Database sheet with its model and the save panel; `onCreated` gets the new,
    /// unlocked session.
    struct NewDatabaseSheet: View {
        let app: AppModel
        let onCreated: @MainActor (DatabaseSession) -> Void
        @State private var model: NewDatabaseModel

        init(app: AppModel, onCreated: @escaping @MainActor (DatabaseSession) -> Void) {
            self.app = app
            self.onCreated = onCreated
            _model = State(initialValue: NewDatabaseModel(hardwareKeys: app.hardwareKeys))
        }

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
