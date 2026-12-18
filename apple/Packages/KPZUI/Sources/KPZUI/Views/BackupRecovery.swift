import KPZPlatform
import SwiftUI
import UniformTypeIdentifiers

/// Recovery remains available when the original database cannot be opened.
struct BackupRecoveryButton: View {
    @State private var showing = false

    var body: some View {
        Button(L("Recover a Backup…")) { showing = true }
            .sheet(isPresented: $showing) { BackupRecoveryView() }
    }
}

private struct BackupRecoveryView: View {
    private struct Copy: Identifiable, Sendable {
        let store: BackupStore
        let fromAutoFill: Bool
        let key: String
        let item: BackupItem
        var id: String { (fromAutoFill ? "extension/" : "app/") + key + "/" + item.id }
    }

    @Environment(\.dismiss) private var dismiss
    @State private var copies: [Copy] = []
    @State private var selection: Copy?
    @State private var picking = false
    @State private var busy = true
    @State private var message: LocalizedStringResource?

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text(L("Recover a Backup")).font(.headline)
            Text(L("Save an encrypted copy to a folder, then open it with the key used at the time. The original stays unchanged."))
            List(copies) { copy in
                HStack {
                    VStack(alignment: .leading) {
                        Text(copy.item.date, format: .dateTime.year().month().day().hour().minute().second())
                        HStack {
                            Text(copy.key.hasSuffix("-unsaved") ? L("Unsaved changes") : L("Backup"))
                            if copy.fromAutoFill { Text(L("AutoFill")) }
                            Text(verbatim: String(copy.key.prefix(8)))
                            Text(copy.item.size, format: .byteCount(style: .file))
                        }.foregroundStyle(.secondary)
                    }
                    Spacer()
                    Button(L("Save Copy…")) {
                        selection = copy
                        picking = true
                    }.buttonStyle(.borderless)
                }
                .accessibilityElement(children: .contain)
            }
            .disabled(busy)
            .overlay {
                if busy { ProgressView() }
                else if copies.isEmpty && message == nil { Text(L("No local backups found.")) }
            }
            HStack {
                if let message { Text(message).accessibilityAddTraits(.isStaticText) }
                Spacer()
                Button(L("Done")) { dismiss() }.keyboardShortcut(.cancelAction).disabled(busy)
            }
        }
        .padding()
        .frame(width: 520, height: 420)
        .interactiveDismissDisabled(busy)
        .task {
            defer { busy = false }
            do {
                copies = try await offMain {
                    var stores = [try BackupStore.standard()]
                    let container = SharedContainer.current()
                    if container.directory != nil, let shared = AutoFillModel.backupStore(in: container) {
                        stores.append(shared)
                    }
                    var result: [Copy] = []
                    for (index, store) in stores.enumerated() {
                        for key in try store.availableKeys() {
                            for item in try store.list(key: key) {
                                result.append(Copy(store: store, fromAutoFill: index > 0, key: key, item: item))
                            }
                        }
                    }
                    return result.sorted { $0.item.date > $1.item.date }
                }
            } catch { message = L("Backups could not be read.") }
        }
        .fileImporter(isPresented: $picking, allowedContentTypes: [.folder]) { result in
            guard let selection, case .success(let folder) = result else { return }
            busy = true
            message = nil
            Task { @MainActor in
                let scoped = folder.startAccessingSecurityScopedResource()
                defer {
                    if scoped { folder.stopAccessingSecurityScopedResource() }
                    busy = false
                }
                do {
                    let destination = folder.appendingPathComponent("Recovered-\(selection.item.id)")
                    try await selection.store.exportCopy(selection.item, key: selection.key, to: destination)
                    message = L("Encrypted copy saved. Open it to check your entries.")
                } catch {
                    message = L("Could not save the copy. Try an empty writable folder.")
                }
            }
        }
    }
}
