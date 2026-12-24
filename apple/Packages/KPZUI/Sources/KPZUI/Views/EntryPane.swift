// The detail column (UX.md, Main layout and Editing): the selected entry's detail with Edit
// (Command-E), History, Duplicate and Delete. Mac editors live in their own windows.

import KPZCore
import SwiftUI

/// The detail column of an unlocked database.
public struct EntryPane: View {
    let library: LibraryModel
    let editor: DatabaseEditor?
    /// Moving and restoring; the sheet for it is the library view's.
    let actions: SessionActions?

    @State private var draft: EntryEditorModel?
    @State private var history: EntryHistoryModel?
    /// What the user asked for while a changed draft was open.
    @State private var pending: Pending?
    @State private var askUnsaved = false
    @State private var confirmDelete = false

    public init(library: LibraryModel, editor: DatabaseEditor?, actions: SessionActions? = nil) {
        self.library = library
        self.actions = actions
        self.editor = editor
    }

    private var isEditing: Bool {
        guard let draft, let selected = library.selectedEntryID else { return false }
        return library.editingEntryID == selected && draft.entryID == selected
    }

    public var body: some View {
        Group {
            if isEditing, let draft {
                EntryEditorView(model: draft, close: closeEditor)
            } else {
                EntryDetailView(detail: library.detail)
                    .safeAreaInset(edge: .bottom, spacing: 0) {
                        if editor != nil, library.detail != nil { detailBar }
                    }
            }
        }
        .onChange(of: library.editingEntryID, initial: true) { syncDraft() }
        .onChange(of: library.selectedEntryID) { old, new in selectionChanged(from: old, to: new) }
        .onDisappear {
            draft?.discard()
            draft = nil
            history?.discard()
            history = nil
        }
        .alert(Text(L("Save changes to this entry?")), isPresented: $askUnsaved) {
            Button {
                resolvePending(save: true)
            } label: {
                Text(L("Save"))
            }
            .keyboardShortcut(.defaultAction)
            Button(role: .destructive) {
                resolvePending(save: false)
            } label: {
                Text(L("Discard"))
            }
            if case .select = pending {
                Button(role: .cancel) {
                    pending = nil
                } label: {
                    Text(L("Cancel"))
                }
            }
        } message: {
            Text(L("Your edits have not been saved yet."))
        }
        .sheet(item: $history, onDismiss: { history?.discard() }) { model in
            HistoryView(model: model) {
                model.discard()
                history = nil
            }
        }
        .confirmationDialog(
            Text(L("Delete this entry permanently?")), isPresented: $confirmDelete
        ) {
            Button(role: .destructive) {
                deleteSelected()
            } label: {
                Text(L("Delete"))
            }
        } message: {
            Text(L("It cannot be restored from the recycle bin."))
        }
    }

    // MARK: Detail actions

    private var detailBar: some View {
        let inBin = library.detail?.inRecycleBin == true
        return HStack {
            Menu {
                if !inBin {
                    Button {
                        duplicateSelected()
                    } label: {
                        Text(L("Duplicate"))
                    }
                    if actions != nil {
                        Button(L("Move to…"), action: moveSelected)
                    }
                }
                Button(role: .destructive) {
                    guard let editor, let id = library.selectedEntryID else { return }
                    if EntryActions.deletesPermanently(id, editor: editor) {
                        confirmDelete = true
                    } else {
                        deleteSelected()
                    }
                } label: {
                    Text(L("Delete"))
                }
            } label: {
                Image(systemName: "ellipsis.circle")
            }
            .menuStyle(.borderlessButton)
            .fixedSize()
            .accessibilityLabel(Text(L("More Actions")))
            .help(Text(L("More Actions")))
            Button {
                openHistory()
            } label: {
                Label(L("History"), systemImage: "clock.arrow.circlepath")
            }
            .help(Text(L("Earlier versions of this entry")))
            if inBin, actions != nil {
                Button(action: moveSelected) {
                    Label(L("Restore…"), systemImage: "arrow.uturn.backward")
                }
                .help(Text(L("Move this entry out of the recycle bin")))
            }
            Spacer()
            Button {
                library.editingEntryID = library.selectedEntryID
            } label: {
                #if os(macOS)
                    Label(L("Edit"), systemImage: "macwindow.badge.plus")
                #else
                    Text(L("Edit"))
                #endif
            }
            .keyboardShortcut("e", modifiers: .command)
        }
        .padding(.horizontal, 20)
        .padding(.vertical, 10)
        .background(.bar)
    }

    private func openHistory() {
        guard let editor, let id = library.selectedEntryID else { return }
        history = EntryHistoryModel(editor: editor, entryID: id)
    }

    private func moveSelected() {
        guard let id = library.selectedEntryID else { return }
        actions?.ui.moving = .entry(id)
    }

    private func duplicateSelected() {
        guard let editor, let id = library.selectedEntryID,
            let copy = try? EntryActions.duplicate(id, editor: editor)
        else { return }
        library.select(entry: copy)
    }

    private func deleteSelected() {
        guard let editor, let id = library.selectedEntryID else { return }
        _ = try? EntryActions.delete(id, editor: editor)
        library.select(entry: nil)
    }

    // MARK: Draft lifetime

    /// What waits for the answer to "Save changes?".
    private enum Pending: Equatable {
        /// Another entry was selected.
        case select(EntryRow.ID?)
        /// Another entry was opened for editing (New Entry); `editingEntryID` holds it.
        case edit
    }

    /// Opens a draft when the library asks for one, drops it when it no longer does. The
    /// editor shows once the entry is also the selected one.
    private func syncDraft() {
        #if os(macOS)
            guard let id = library.editingEntryID, let editor else { return }
            library.editingEntryID = nil
            library.entryWindows.window(for: id, editor: editor)?.window.makeKeyAndOrderFront(nil)
        #else
            syncInlineDraft()
        #endif
    }

    private func syncInlineDraft() {
        guard let id = library.editingEntryID, let editor else {
            dropDraft()
            return
        }
        guard draft?.entryID != id || draft?.isClosed == true else { return }
        if let draft, needsAsking(draft) {
            pending = .edit
            askUnsaved = true
            return
        }
        draft?.discard()
        draft = EntryEditorModel(editor: editor, entryID: id)
        if draft == nil { library.editingEntryID = nil }
    }

    /// The draft holds changes and its entry still exists in an unlocked database.
    private func needsAsking(_ draft: EntryEditorModel) -> Bool {
        guard !draft.isClosed, draft.isDirty, let editor else { return false }
        return !editor.vault.isLocked() && (try? editor.vault.entry(id: draft.entryID)) != nil
    }

    private func dropDraft() {
        draft?.discard()
        draft = nil
    }

    /// The editor closed itself (save, cancel, delete).
    private func closeEditor() {
        dropDraft()
        library.editingEntryID = nil
    }

    private func selectionChanged(from old: EntryRow.ID?, to new: EntryRow.ID?) {
        guard pending == nil, let draft, !draft.isClosed, draft.entryID == old,
            library.editingEntryID == old
        else { return }
        // Unchanged, or a lock or a merge removed the entry: nothing to ask.
        guard needsAsking(draft) else {
            closeEditor()
            return
        }
        // Keep the edited entry selected until the user decides.
        pending = .select(new)
        library.select(entry: old)
        askUnsaved = true
    }

    private func resolvePending(save: Bool) {
        guard let draft, let action = pending else { return }
        if save {
            guard draft.save() else {
                // An invalid or refused draft stays open, showing why.
                pending = nil
                if case .edit = action { library.editingEntryID = draft.entryID }
                return
            }
        } else {
            draft.cancel()
        }
        pending = nil
        switch action {
        case .select(let target):
            closeEditor()
            library.select(entry: target)
        case .edit:
            dropDraft()
            syncDraft()
        }
    }
}
