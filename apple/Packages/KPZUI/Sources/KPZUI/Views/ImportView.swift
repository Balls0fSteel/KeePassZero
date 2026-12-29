// Import from another app: choose its export, see what is in it, import. The export stays
// where it is; the last step reminds the user to delete it.

import KPZCore
import SwiftUI
import UniformTypeIdentifiers

public struct ImportView: View {
    let model: ImportModel
    /// Called after entries came in (the iPhone saves then).
    let imported: () -> Void
    @State private var picking = false
    @Environment(\.dismiss) private var dismiss

    public init(model: ImportModel, imported: @escaping () -> Void = {}) {
        self.model = model
        self.imported = imported
    }

    /// The exports other apps write; what a file holds decides, not its name.
    private static let types: [UTType] = [
        .commaSeparatedText, .json, .plainText, .zip, UTType(filenameExtension: "1pux"),
    ].compactMap { $0 }

    public var body: some View {
        page
        .fileImporter(isPresented: $picking, allowedContentTypes: Self.types) { result in
            switch result {
            case .success(let url): Task { await model.read(url) }
            case .failure(let error):
                if (error as? CocoaError)?.code != .userCancelled { model.pickingFailed() }
            }
        }
        .interactiveDismissDisabled(model.isBusy)
        #if os(macOS)
            .frame(width: 460, height: 380)
        #endif
    }

    #if os(macOS)
        private var page: some View {
            VStack(spacing: 0) {
                Form {
                    Section { steps } header: { Text(L("Import from Another App")) }
                }
                .formStyle(.grouped)
                buttons
            }
        }
    #else
        private var page: some View {
            NavigationStack {
                Form {
                    Section { steps }
                    if case .ready = model.step {
                        Button(L("Choose Another File…")) { picking = true }
                    }
                }
                .navigationTitle(Text(L("Import from Another App")))
                .navigationBarTitleDisplayMode(.inline)
                .toolbar { toolbar }
            }
        }

        @ToolbarContentBuilder private var toolbar: some ToolbarContent {
            if case .done = model.step {
                ToolbarItem(placement: .confirmationAction) { Button(L("Done")) { dismiss() } }
            } else {
                ToolbarItem(placement: .cancellationAction) {
                    Button(L("Cancel")) { dismiss() }
                        .keyboardShortcut(.cancelAction)
                        .disabled(model.step == .importing)
                }
                ToolbarItem(placement: .confirmationAction) {
                    if case .ready = model.step {
                        Button(L("Import")) { start() }.disabled(!model.canImport)
                    } else {
                        Button(L("Choose File…")) { picking = true }.disabled(model.isBusy)
                    }
                }
            }
        }
    #endif

    @ViewBuilder private var steps: some View {
        content
        if let problem = model.problem {
            Label(Self.message(problem), systemImage: "exclamationmark.triangle")
                .foregroundStyle(.red)
        }
    }

    @ViewBuilder private var content: some View {
        switch model.step {
        case .choose:
            Text(L("In the other app, export your passwords as CSV, as Bitwarden JSON or as 1Password 1PUX, without a password. Then choose that file here."))
            Text(L("Browsers, Apple Passwords and most password managers can write CSV."))
                .foregroundStyle(.secondary)
        case .reading: busy(L("Reading the file…"))
        case .importing: busy(L("Importing…"))
        case .ready(let summary): details(summary)
        case .done(let count):
            Label {
                Text(L("\(Int(count)) entries imported")).font(.headline)
            } icon: {
                Image(systemName: "checkmark.circle.fill").foregroundStyle(.green)
            }
            Text(L("They are in a new group named “Imported”. Undo takes them out again."))
            WarningLabel(Text(L("The exported file is not encrypted. Delete it now, and empty the trash.")))
        }
    }

    private func busy(_ text: LocalizedStringResource) -> some View {
        HStack(spacing: 10) {
            ProgressView().controlSize(.small)
            Text(text)
        }
    }

    @ViewBuilder private func details(_ summary: ImportSummary) -> some View {
        LabeledContent(L("Format")) { Text(verbatim: Self.name(summary.format)) }
        count(L("Entries in the file"), summary.entries)
        if summary.alreadyHere > 0 { count(L("Already in this database"), summary.alreadyHere) }
        if summary.codes > 0 { count(L("With a one-time code"), summary.codes) }
        if model.canImport {
            LabeledContent(L("To import")) {
                Text(model.newEntries, format: .number).fontWeight(.semibold)
            }
        } else {
            Text(L("Every entry is already here. There is nothing to import."))
        }
        if summary.leftOutPasskeys > 0 {
            left(L("\(Int(summary.leftOutPasskeys)) passkeys cannot be imported."))
        }
        if summary.leftOutFiles > 0 {
            left(L("\(Int(summary.leftOutFiles)) attached files are not imported."))
        }
        if summary.leftOutOldPasswords > 0 {
            left(L("\(Int(summary.leftOutOldPasswords)) old passwords are not imported."))
        }
    }

    private func count(_ title: LocalizedStringResource, _ value: UInt32) -> some View {
        LabeledContent(title) { Text(value, format: .number) }
    }

    private func left(_ text: LocalizedStringResource) -> some View {
        Label(text, systemImage: "info.circle").foregroundStyle(.secondary)
    }

    #if os(macOS)
    private var buttons: some View {
        HStack {
            if case .done = model.step {
                Spacer()
                Button(L("Done")) { dismiss() }.keyboardShortcut(.defaultAction)
            } else {
                Button(L("Cancel")) { dismiss() }
                    .keyboardShortcut(.cancelAction)
                    .disabled(model.step == .importing)
                Spacer()
                if case .ready = model.step {
                    Button(L("Choose Another File…")) { picking = true }
                    Button(L("Import")) { start() }
                        .keyboardShortcut(.defaultAction)
                        .disabled(!model.canImport)
                } else {
                    Button(L("Choose File…")) { picking = true }
                        .keyboardShortcut(.defaultAction)
                        .disabled(model.isBusy)
                }
            }
        }
        .padding()
    }
    #endif

    private func start() {
        Task { if await model.importEntries() { imported() } }
    }

    static func name(_ format: ImportFormat) -> String {
        switch format {
        case .csv: "CSV"
        case .bitwardenJson: "Bitwarden JSON"
        case .onePassword1pux: "1Password 1PUX"
        }
    }

    static func message(_ problem: ImportModel.Problem) -> LocalizedStringResource {
        switch problem {
        case .notRecognized:
            L("This file is not an export that KeePassZero knows. Export as CSV, Bitwarden JSON or 1Password 1PUX.")
        case .encrypted: L("This export is encrypted. Export again without a password.")
        case .damaged: L("This file is damaged or incomplete.")
        case .tooLarge: L("This file is too large to import.")
        case .empty: L("There are no entries in this file.")
        case .unreadable: L("The file could not be read.")
        case .failed: L("The entries could not be imported. Nothing was changed.")
        }
    }
}

/// The words of the CSV export warning, the same on the Mac and the iPhone.
public enum CSVExportWarning {
    public static var title: LocalizedStringResource { L("Export without encryption?") }
    public static var button: LocalizedStringResource { L("Export as CSV…") }
    public static var message: LocalizedStringResource {
        L("The CSV file is not encrypted. Anyone who gets it can read all your passwords. Custom fields, attachments, passkeys and history are not in it. Delete the file as soon as you no longer need it.")
    }
    public static var failure: LocalizedStringResource { L("The export could not be saved.") }
}

#if os(macOS)
    import AppKit

    @MainActor
    enum CSVSavePanel {
        /// Asks where to save the export (`.csv`); nil when cancelled.
        static func run() async -> URL? {
            let panel = NSSavePanel()
            panel.allowedContentTypes = [.commaSeparatedText]
            panel.nameFieldStringValue = String(localized: "Passwords", bundle: .module) + ".csv"
            panel.canCreateDirectories = true
            panel.message = String(localized: "The file will not be encrypted.", bundle: .module)
            let response = await withCheckedContinuation { continuation in
                panel.begin { continuation.resume(returning: $0) }
            }
            return response == .OK ? panel.url : nil
        }
    }
#endif
