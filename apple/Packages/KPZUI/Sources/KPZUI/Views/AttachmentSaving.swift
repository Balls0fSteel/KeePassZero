// Saving a file kept in an entry to a place outside the database, for the entry page and the
// editor: the user is told first that the copy is not encrypted.

import SwiftUI
import UniformTypeIdentifiers

extension View {
    /// While `name` names an attachment: asks, then lets the user choose where its copy goes.
    /// `data` gives the bytes, read at the yes and kept from then on, whatever the database
    /// does meanwhile; nil shows that it did not work.
    func savesAttachment(_ name: Binding<String?>, data: @escaping (String) -> Data?) -> some View {
        modifier(AttachmentSaving(name: name, data: data))
    }
}

private struct AttachmentSaving: ViewModifier {
    @Binding var name: String?
    let data: (String) -> Data?
    #if os(iOS)
        @State private var file: ExportedFile?
    #else
        @State private var file: AttachmentFile?
        @State private var fileName = ""
        @State private var choosing = false
    #endif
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
                    save(name)
                }
            } message: { _ in
                Text(L("The saved file is not encrypted. Anyone who gets it can read it. Delete it when you no longer need it."))
            }
            .alert(Text(L("The attachment could not be saved.")), isPresented: $failed) {
                Button(L("OK")) {}
            }
            #if os(iOS)
                .exports($file)
            #else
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
            #endif
    }

    private func save(_ name: String) {
        // The picker, or the refusal, comes after the question has closed.
        guard let bytes = data(name) else {
            Task { failed = true }
            return
        }
        #if os(iOS)
            // Written at once: a lock from now on finds it and removes it.
            let url = try? PhoneExport.write(bytes, named: name, fromDatabase: true)
            Task {
                file = url.map { ExportedFile(url: $0, moves: false) }
                failed = url == nil
            }
        #else
            Task {
                file = AttachmentFile(data: bytes)
                fileName = PhoneExport.fileName(name)
                choosing = true
            }
        #endif
    }
}

#if os(macOS)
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
#endif
