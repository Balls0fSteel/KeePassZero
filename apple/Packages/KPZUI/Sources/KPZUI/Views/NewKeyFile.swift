// "Create…" beside the key file of a new master key: a new random key file, saved where the
// user says and read back before it is used.

import KPZCore
import SwiftUI
import UniformTypeIdentifiers

/// The button and its questions. The file becomes the form's key file only when it holds the
/// key for certain.
struct NewKeyFileButton: View {
    @Bindable var form: CredentialsForm
    @State private var asking = false
    @State private var failure: CredentialsForm.KeyFileFailure?
    #if os(iOS)
        @State private var file: ExportedFile?
        /// What the file must hold once it is in its place.
        @State private var made: Data?
    #endif

    var body: some View {
        Button(Self.title) { asking = true }
            .accessibilityLabel(Text(L("Create a new key file")))
            .alert(Text(L("Create a new key file?")), isPresented: $asking) {
                Button(L("Cancel"), role: .cancel) {}
                Button(L("Create…")) {
                    // After this question has closed.
                    Task { await create() }
                }
            } message: {
                Text(L("Without this file the database cannot be opened, also not with the password. Keep a copy apart from the database, for example on a USB stick."))
            }
            .alert(
                Text(L("The key file was not created.")),
                isPresented: Binding(get: { failure != nil }, set: { if !$0 { failure = nil } }),
                presenting: failure
            ) { _ in
                Button(L("OK")) {}
            } message: { failure in
                switch failure {
                case .exists: Text(L("A file with this name already exists there. Choose another name; existing files are never replaced."))
                case .notSaved: Text(L("It could not be saved and read back. Try another place."))
                }
            }
            #if os(iOS)
                .exports($file) { url in
                    let key = made
                    made = nil
                    guard let url, let key else { return }
                    Task { failure = await form.useNewKeyFile(url, holding: key) }
                }
            #endif
    }

    private static var title: LocalizedStringResource {
        #if os(macOS)
            L("Create…")
        #else
            L("Create New Key File…")
        #endif
    }

    private static var name: String {
        String(localized: "KeePassZero Key", bundle: .module) + ".keyx"
    }

    private func create() async {
        #if os(macOS)
            let panel = NSSavePanel()
            panel.allowedContentTypes = [UTType(filenameExtension: "keyx") ?? .data]
            panel.nameFieldStringValue = Self.name
            panel.canCreateDirectories = true
            panel.message = String(localized: "Choose where to save the new key file. Keep a copy apart from the database.", bundle: .module)
            panel.prompt = String(localized: "Create", bundle: .module)
            let response = await withCheckedContinuation { continuation in
                panel.begin { continuation.resume(returning: $0) }
            }
            guard response == .OK, let url = panel.url else { return }
            failure = await form.createKeyFile(at: url)
        #else
            guard let key = try? newKeyFile(),
                let url = try? PhoneExport.write(key, named: Self.name, fromDatabase: false)
            else {
                failure = .notSaved
                return
            }
            made = key
            file = ExportedFile(url: url, moves: true)
        #endif
    }
}
