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
        @State private var file: AttachmentFile?
        @State private var exporting = false
    #endif

    var body: some View {
        Button(L("Create…")) { asking = true }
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
                .fileExporter(
                    isPresented: $exporting, document: file, contentType: .data,
                    defaultFilename: Self.name
                ) { result in
                    let made = file?.data
                    file = nil
                    switch result {
                    case .success(let url):
                        guard let made else { return }
                        Task { failure = await form.useNewKeyFile(url, holding: made) }
                    case .failure(let error):
                        if (error as? CocoaError)?.code != .userCancelled { failure = .notSaved }
                    }
                }
                .onDisappear { file = nil }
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
            guard let key = try? newKeyFile() else {
                failure = .notSaved
                return
            }
            file = AttachmentFile(data: key)
            exporting = true
        #endif
    }
}
