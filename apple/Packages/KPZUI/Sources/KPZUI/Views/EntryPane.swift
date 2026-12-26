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

    private var showVersions: (() -> Void)? {
        guard editor != nil else { return nil }
        return { openHistory() }
    }

    public var body: some View {
        Group {
            if isEditing, let draft {
                EntryEditorView(model: draft, close: closeEditor)
            } else if library.detail == nil, library.visibleEntries.isEmpty {
                // The empty list says it.
                EntryDetailView.pageColor
            } else {
                EntryDetailView(detail: library.detail, showVersions: showVersions)
                    .safeAreaInset(edge: .top, spacing: 0) {
                        if editor != nil, library.detail != nil { detailBar.background(EntryDetailView.pageColor) }
                    }
            }
        }
        .onChange(of: library.editingEntryID, initial: true) { syncDraft() }
        #if os(macOS)
            .onChange(of: library.newEntryGroupID, initial: true) { openNewEntry() }
        #endif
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

    /// Above the page and always in sight: where the entry is, and what can be done with it.
    private var detailBar: some View {
        let inBin = library.detail?.inRecycleBin == true
        return HStack(spacing: 10) {
            Text(verbatim: (library.detail?.groupPath ?? []).joined(separator: " › "))
                .font(.callout)
                .foregroundStyle(.secondary)
                .lineLimit(1)
                .truncationMode(.head)
                .accessibilityLabel(Text(L("Group")))
                .accessibilityValue(Text(verbatim: library.detail?.groupPath.last ?? ""))
            Spacer(minLength: 0)
            if inBin, actions != nil {
                Button(L("Restore…"), action: moveSelected)
                    .help(Text(L("Move this entry out of the recycle bin")))
            } else if let actions, let id = library.selectedEntryID {
                let favorite = library.detail?.isFavorite == true
                Button {
                    actions.toggleFavorite(id)
                } label: {
                    Image(systemName: favorite ? "star.fill" : "star")
                        .foregroundStyle(favorite ? AnyShapeStyle(.yellow) : AnyShapeStyle(.secondary))
                }
                .buttonStyle(.borderless)
                .accessibilityLabel(Text(favorite ? L("Remove from Favorites") : L("Add to Favorites")))
                .help(Text(favorite ? L("Remove from Favorites") : L("Add to Favorites")))
            }
            Button(L("Edit")) { library.editingEntryID = library.selectedEntryID }
                .keyboardShortcut("e", modifiers: .command)
                .help(Text(L("Edit this entry in its own window")))
            moreMenu(inBin: inBin)
        }
        .fixedSize(horizontal: false, vertical: true)
        .padding(.horizontal, 16)
        .padding(.vertical, 8)
    }

    private func moreMenu(inBin: Bool) -> some View {
        Menu {
            if !inBin {
                Button(L("Duplicate"), action: duplicateSelected)
                if actions != nil {
                    Button(L("Move to…"), action: moveSelected)
                }
            }
            Button(L("Earlier Versions…"), action: openHistory)
            Divider()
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
        .menuIndicator(.hidden)
        .fixedSize()
        .accessibilityLabel(Text(L("More Actions")))
        .help(Text(L("More Actions")))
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
        let next = library.neighbour(of: id)
        guard (try? EntryActions.delete(id, editor: editor)) != nil else { return }
        library.select(entry: next)
    }

    // MARK: Draft lifetime

    /// What waits for the answer to "Save changes?".
    private enum Pending: Equatable {
        /// Another entry was selected.
        case select(EntryRow.ID?)
        /// Another entry was opened for editing; `editingEntryID` holds it.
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

    #if os(macOS)
        private func openNewEntry() {
            guard let group = library.newEntryGroupID, let editor else { return }
            library.newEntryGroupID = nil
            let item = library.entryWindows.newEntry(in: group, editor: editor) { [actions] id, group in
                actions?.showNewEntry(id, in: group)
            }
            item?.window.makeKeyAndOrderFront(nil)
        }
    #endif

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
