// The questions and refusals of `SessionActions`, for every screen that offers them: the
// Mac window, and the iPhone's entry list, entry page and groups.

import SwiftUI

extension View {
    /// Asks before a destructive action of `actions` and says when one was refused.
    public func sessionConfirmations(_ actions: SessionActions?, ui: SessionUIState) -> some View {
        modifier(SessionConfirmations(actions: actions, ui: ui))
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
        case nil: Text(verbatim: "")
        }
    }

    static func button(_ pending: PendingConfirmation) -> LocalizedStringResource {
        switch pending {
        case .deleteGroup: L("Delete Group")
        case .emptyRecycleBin: L("Empty Recycle Bin")
        case .deleteEntry: L("Delete Entry")
        case .exportCSV: CSVExportWarning.button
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
        }
    }
}
