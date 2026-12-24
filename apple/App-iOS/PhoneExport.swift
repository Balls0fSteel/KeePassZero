import KPZPlatform
import KPZUI
import SwiftUI

/// Files on their way out through the Files picker. A CSV export is not encrypted: it lies in
/// a protected folder only while the picker is open, and is removed at the next launch at the
/// latest.
enum PhoneExport {
    private static var folder: URL {
        FileManager.default.temporaryDirectory.appending(path: "Export", directoryHint: .isDirectory)
    }

    /// A place for a file called `name`, in a fresh folder.
    static func place(named name: String, extension ext: String) throws -> URL {
        clear()
        try FileManager.default.createDirectory(
            at: folder, withIntermediateDirectories: true,
            attributes: [.protectionKey: FileProtectionType.complete])
        return folder.appending(path: fileName(name) + "." + ext, directoryHint: .notDirectory)
    }

    /// `name` without what a file name cannot hold.
    static func fileName(_ name: String) -> String {
        let parts = name.components(separatedBy: CharacterSet(charactersIn: "/:\\").union(.controlCharacters))
        let trimmed = parts.joined(separator: "-")
            .trimmingCharacters(in: CharacterSet(charactersIn: ".").union(.whitespaces))
        return trimmed.isEmpty ? "Passwords" : String(trimmed.prefix(80))
    }

    static func clear() { try? FileManager.default.removeItem(at: folder) }
}

/// A file waiting for a place in Files.
struct ExportedFile: Identifiable {
    let id = UUID()
    let url: URL
    /// Move the file (a new database) or copy it (the CSV export).
    let moves: Bool
}

/// The system's "save to" picker. `done` gets the new place, or nil when cancelled; the file
/// left behind is removed either way, also when a lock takes the picker away.
struct ExportPicker: UIViewControllerRepresentable {
    let file: ExportedFile
    let done: @MainActor (URL?) -> Void

    func makeUIViewController(context: Context) -> UIDocumentPickerViewController {
        let picker = UIDocumentPickerViewController(forExporting: [file.url], asCopy: !file.moves)
        picker.delegate = context.coordinator
        return picker
    }

    func updateUIViewController(_ picker: UIDocumentPickerViewController, context: Context) {}

    static func dismantleUIViewController(_ picker: UIDocumentPickerViewController, coordinator: Coordinator) {
        coordinator.finish(nil, tell: false)
    }

    func makeCoordinator() -> Coordinator { Coordinator(done: done) }

    @MainActor
    final class Coordinator: NSObject, UIDocumentPickerDelegate {
        private var done: (@MainActor (URL?) -> Void)?

        init(done: @escaping @MainActor (URL?) -> Void) { self.done = done }

        func finish(_ url: URL?, tell: Bool = true) {
            guard let done else { return }
            self.done = nil
            PhoneExport.clear()
            if tell { done(url) }
        }

        func documentPicker(_ controller: UIDocumentPickerViewController, didPickDocumentsAt urls: [URL]) {
            finish(urls.first)
        }

        func documentPickerWasCancelled(_ controller: UIDocumentPickerViewController) { finish(nil) }
    }
}

/// New Database: a name and a master key, then a place in Files. The file is written and
/// verified before the picker shows; cancelling the picker returns to the form.
struct PhoneNewDatabase: View {
    let phone: PhoneModel
    @State private var model = NewDatabaseModel()
    @State private var exporting: ExportedFile?
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        NavigationStack {
            Form { NewDatabaseFields(model: model) }
                .disabled(model.isCreating)
                .navigationTitle("New Database")
                .navigationBarTitleDisplayMode(.inline)
                .toolbar {
                    ToolbarItem(placement: .cancellationAction) {
                        Button("Cancel") { dismiss() }.disabled(model.isCreating)
                    }
                    ToolbarItem(placement: .confirmationAction) {
                        if model.isCreating {
                            ProgressView()
                        } else {
                            Button("Create…", action: create).disabled(!model.isComplete)
                        }
                    }
                }
        }
        .interactiveDismissDisabled()
        .onDisappear { model.close() }
        .sheet(item: $exporting) { file in
            ExportPicker(file: file) { url in
                exporting = nil
                guard let url else { return }
                let password = model.form.password
                let keyFile = model.form.keyFileURL
                dismiss()
                Task { await phone.openNew(url, password: password, keyFile: keyFile) }
            }
            .ignoresSafeArea()
            .interactiveDismissDisabled()
        }
    }

    private func create() {
        Task {
            guard let url = try? PhoneExport.place(named: model.name, extension: "kdbx") else {
                phone.notice = "The database could not be created."
                return
            }
            guard await model.write(to: url, in: phone.app) else {
                PhoneExport.clear()
                return
            }
            exporting = ExportedFile(url: url, moves: true)
        }
    }
}
