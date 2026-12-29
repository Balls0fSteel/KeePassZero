import KPZPlatform
import SwiftUI
import UniformTypeIdentifiers

/// Recovery remains available when the original database cannot be opened.
struct BackupRecoveryButton: View {
    /// They give the copies their names.
    var recents: [RecentDatabase] = []
    @State private var showing = false

    var body: some View {
        Button(L("Recover a Backup…")) { showing = true }
            .sheet(isPresented: $showing) {
                // The button stands in the value part of a form row, whose colour and
                // alignment the sheet would take over.
                BackupRecoveryView(recents: recents)
                    .foregroundStyle(Color.primary)
                    .multilineTextAlignment(.leading)
            }
    }
}

public struct BackupRecoveryView: View {
    private let names: [String: String]
    public init(recents: [RecentDatabase] = []) {
        names = Dictionary(recents.map { ($0.id.uuidString, $0.displayName) }, uniquingKeysWith: { first, _ in first })
    }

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

    public var body: some View {
        #if os(iOS)
            NavigationStack {
                page
                    .navigationTitle(Text(L("Recover a Backup")))
                    .navigationBarTitleDisplayMode(.inline)
                    .toolbar {
                        ToolbarItem(placement: .confirmationAction) { doneButton }
                    }
            }
        #else
            page
        #endif
    }

    private var doneButton: some View {
        Button(L("Done")) { dismiss() }.keyboardShortcut(.cancelAction).disabled(busy)
    }

    private var page: some View {
        VStack(alignment: .leading, spacing: 12) {
            #if os(macOS)
                Text(L("Recover a Backup")).font(.headline)
            #endif
            Text(L("Save an encrypted copy to a folder, then open it with the key used at the time. The original stays unchanged."))
            List(copies) { copy in
                #if os(iOS)
                let layout = AnyLayout(VStackLayout(alignment: .leading, spacing: 8))
                #else
                let layout = AnyLayout(HStackLayout())
                #endif
                layout {
                    VStack(alignment: .leading) {
                        if let name = names[copy.key.replacingOccurrences(of: "-unsaved", with: "")] {
                            Text(verbatim: name).font(.headline).lineLimit(1)
                        }
                        Text(copy.item.date, format: .dateTime.year().month().day().hour().minute().second())
                        HStack {
                            Text(copy.key.hasSuffix("-unsaved") ? L("Unsaved changes") : L("Backup"))
                            if copy.fromAutoFill { Text(L("AutoFill")) }
                            Text(verbatim: String(copy.key.prefix(8)))
                            Text(copy.item.size, format: .byteCount(style: .file))
                        }.font(.caption).foregroundStyle(.secondary)
                    }
                    #if os(macOS)
                    Spacer()
                    #endif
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
            #if os(iOS)
                if let message { Text(message).accessibilityAddTraits(.isStaticText) }
            #else
                HStack {
                    if let message { Text(message).accessibilityAddTraits(.isStaticText) }
                    Spacer()
                    doneButton
                }
            #endif
        }
        .padding()
        #if os(macOS)
        .frame(width: 520, height: 420)
        #endif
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
                    let destination = folder.appendingPathComponent("Recovered-\(UUID().uuidString).kdbx")
                    try await selection.store.exportCopy(selection.item, key: selection.key, to: destination)
                    message = L("Encrypted copy saved. Open it to check your entries.")
                } catch {
                    message = L("Could not save the copy. Try an empty writable folder.")
                }
            }
        }
    }
}
