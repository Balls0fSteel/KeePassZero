// Saving a file kept in an entry to a place outside the database, for the entry page and the
// editor: the user is told first that the copy is not encrypted.

import SwiftUI
import UniformTypeIdentifiers

extension View {
    /// While `name` names an attachment: asks, then lets the user choose where its copy goes.
    /// `data` gives the bytes, read only after the yes; nil shows that it did not work.
    func savesAttachment(_ name: Binding<String?>, data: @escaping (String) -> Data?) -> some View {
        modifier(AttachmentSaving(name: name, data: data))
    }
}

private struct AttachmentSaving: ViewModifier {
    @Binding var name: String?
    let data: (String) -> Data?
    @State private var file: AttachmentFile?
    @State private var fileName = ""
    @State private var choosing = false
    @State private var failed = false

    func body(content: Content) -> some View {
        content
            .alert(
                Text(L("Save a copy without encryption?")),
                isPresented: Binding(get: { name != nil }, set: { if !$0 { name = nil } }),
                presenting: name
            ) { name in
                Button(L("Cancel"), role: .cancel) {}
                Button(L("Save…")) {
                    // After this question has closed.
                    Task { choose(name) }
                }
            } message: { _ in
                Text(L("The saved file is not encrypted. Anyone who gets it can read it. Delete it when you no longer need it."))
            }
            .alert(Text(L("The attachment could not be saved.")), isPresented: $failed) {
                Button(L("OK")) {}
            }
            .fileExporter(
                isPresented: $choosing, document: file, contentType: .data,
                defaultFilename: fileName
            ) { result in
                if case .failure(let error) = result, (error as? CocoaError)?.code != .userCancelled {
                    failed = true
                }
                // The bytes are not kept once written (or refused).
                file = nil
            }
            .onDisappear { file = nil }
    }

    private func choose(_ name: String) {
        guard let bytes = data(name) else {
            failed = true
            return
        }
        file = AttachmentFile(data: bytes)
        fileName = name
        choosing = true
    }
}

/// The bytes of a file for the file exporter.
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
