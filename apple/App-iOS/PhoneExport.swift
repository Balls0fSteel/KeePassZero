import KPZUI
import SwiftUI

/// New Database: a name and a master key, then a place in Files. The file is written and
/// verified before the picker shows; cancelling the picker returns to the form.
struct PhoneNewDatabase: View {
    let phone: PhoneModel
    @State private var model = NewDatabaseModel()
    @State private var exporting: ExportedFile?
    @State private var question: MasterKeyQuestion?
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
                            Button("Create…") {
                                if let asked = model.question { question = asked } else { create() }
                            }
                            .disabled(!model.isComplete)
                        }
                    }
                }
        }
        .interactiveDismissDisabled()
        .onDisappear { model.close() }
        .masterKeyQuestion($question, go: create)
        .exports($exporting) { url in
            guard let url else { return }
            let password = model.form.password
            let keyFile = model.form.keyFileURL
            dismiss()
            Task { await phone.openNew(url, password: password, keyFile: keyFile) }
        }
    }

    private func create() {
        Task {
            guard let url = try? PhoneExport.place(named: model.name + ".kdbx") else {
                phone.notice = "The database could not be created."
                return
            }
            guard await model.write(to: url, in: phone.app) else {
                PhoneExport.clear(url)
                return
            }
            exporting = ExportedFile(url: url, moves: true)
        }
    }
}
