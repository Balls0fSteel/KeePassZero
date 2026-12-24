// The questions and refusals of `SessionActions`, for every screen that offers them: the
// Mac window, and the iPhone's entry list, entry page and groups.

import SwiftUI
import UniformTypeIdentifiers

extension View {
    /// Asks before a destructive action of `actions` and says when one was refused.
    public func sessionConfirmations(_ actions: SessionActions?, ui: SessionUIState) -> some View {
        modifier(SessionConfirmations(actions: actions, ui: ui))
    }

    /// The panel of "Merge Another File…"; `sessionConfirmations` then asks before merging.
    public func choosesMergeFile(_ ui: SessionUIState) -> some View {
        fileImporter(
            isPresented: Binding(get: { ui.choosingMerge }, set: { ui.choosingMerge = $0 }),
            allowedContentTypes: [UTType(filenameExtension: "kdbx") ?? .data]
        ) {
            guard case .success(let url) = $0 else { return }
            // After the panel has closed.
            Task { ui.confirmation = .mergeFile(url) }
        }
    }
}

struct SessionConfirmations: ViewModifier {
    let actions: SessionActions?
    @Bindable var ui: SessionUIState

    func body(content: Content) -> some View {
        content
            .alert(title, isPresented: shown, presenting: ui.confirmation) { pending in
                Button(role: .destructive) {
                    actions?.confirm(pending)
                } label: {
                    Text(Self.button(pending))
                }
                Button(L("Cancel"), role: .cancel) { ui.confirmation = nil }
            } message: { pending in
                Text(Self.message(pending))
            }
            .alert(
                Text(ui.mergeResult == .nothingNew ? L("Nothing to merge") : L("The file could not be merged.")),
                isPresented: Binding(
                    get: { ui.mergeResult != nil }, set: { if !$0 { ui.mergeResult = nil } })
            ) {
                Button(L("OK")) {}
            } message: {
                Text(ui.mergeResult == .nothingNew
                    ? L("This database already has everything that file holds.")
                    : L("Choose another copy of this database that opens with the same master key. Nothing was changed."))
            }
            .alert(Text(L("The change could not be made.")), isPresented: $ui.actionFailed) {
                Button(L("OK")) {}
            }
    }

    private var shown: Binding<Bool> {
        Binding(
            get: { ui.confirmation != nil },
            set: { if !$0 { ui.confirmation = nil } })
    }

    private var title: Text {
        switch ui.confirmation {
        case .deleteGroup(_, let name, _): Text(L("Delete the group “\(name)”?"))
        case .emptyRecycleBin: Text(L("Empty the recycle bin?"))
        case .deleteEntry(_, let title): Text(L("Delete “\(title)” for good?"))
        case .exportCSV: Text(CSVExportWarning.title)
        case .mergeFile: Text(L("Merge this file into the database?"))
        case nil: Text(verbatim: "")
        }
    }

    static func button(_ pending: PendingConfirmation) -> LocalizedStringResource {
        switch pending {
        case .deleteGroup: L("Delete Group")
        case .emptyRecycleBin: L("Empty Recycle Bin")
        case .deleteEntry: L("Delete Entry")
        case .exportCSV: CSVExportWarning.button
        case .mergeFile: L("Merge")
        }
    }

    static func message(_ pending: PendingConfirmation) -> LocalizedStringResource {
        switch pending {
        case .deleteGroup(_, _, let permanent):
            permanent
                ? L("The group and everything in it are removed. This database has no recycle bin; Undo can still bring them back until the database locks.")
                : L("The group and everything in it move to the recycle bin.")
        case .emptyRecycleBin:
            L("Everything in the recycle bin is removed. Undo can still bring it back until the database locks.")
        case .deleteEntry:
            L("The entry is removed, not moved to a recycle bin. Undo can still bring it back until the database locks.")
        case .exportCSV: CSVExportWarning.message
        case .mergeFile:
            L("Everything new in that copy is added here, and the newer version of each entry wins. What was deleted there is deleted here. Undo cannot take back a merge, or changes made before it. The chosen file is not changed.")
        }
    }
}
