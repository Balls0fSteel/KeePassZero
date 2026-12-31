// The menu bar (UX.md, Keyboard). Commands act on the frontmost tab through focused scene
// values (FocusedValues.swift); editing commands (M5) go through `SessionActions`.

#if os(macOS)
    import AppKit
    import SwiftUI

    /// File, Edit, Entry and View commands. Window and Help are the system's (the Window
    /// menu brings the tab commands: Show Tab Bar, Show All Tabs, Merge All Windows).
    public struct VaultBadgerCommands: Commands {
        let controller: AppController

        @FocusedValue(\.databaseSession) private var session
        @FocusedValue(\.entryDetail) private var detail
        @FocusedValue(\.searchFocus) private var searchFocus
        @FocusedValue(\.sessionActions) private var actions
        @FocusedValue(\.newDatabase) private var newDatabase
        @FocusedValue(\.readingQR) private var readingQR
        @Environment(\.openWindow) private var openWindow

        public init(controller: AppController) {
            self.controller = controller
        }

        public var body: some Commands {
            let editingSession = controller.editingSession
            let entry = editingSession?.library?.entryWindows.focused
            let lockTarget = editingSession ?? session
            // Nil while a sheet or question is over the tab.
            let actions = front
            // File. Replacing `.newItem` also removes "New Window" (Command-N is New Entry
            // from M5). The system's Close (Command-W) closes the tab, which closes and
            // locks its database.
            // Help: the licence and the notices of what the app is built from. It replaces the
            // system's item, which needs a help book.
            CommandGroup(replacing: .help) {
                Button(L("Licence and Third-Party Notices")) {
                    openWindow(id: LicenceWindow.windowID)
                }
            }
            CommandGroup(replacing: .newItem) {
                Button(L("New Entry")) { actions?.newEntry() }
                    .keyboardShortcut("n")
                    .disabled(actions == nil)
                Button(L("New Group")) { actions?.newGroup() }
                    .keyboardShortcut("n", modifiers: [.command, .shift])
                    .disabled(actions == nil)
                Button(L("New Database…")) { newDatabase?() }
                    .keyboardShortcut("n", modifiers: [.command, .option])
                    .disabled(newDatabase == nil)
                Divider()
                Button(L("Open…")) { openDatabases() }
                    .keyboardShortcut("o")
                Button(L("Open in New Tab…")) { openDatabases() }
                    .keyboardShortcut("t")
            }
            CommandGroup(after: .saveItem) {
                Button(L("Save")) {
                    if let entry {
                        // File > Save also writes the database when auto-save is off.
                        if entry.save(), let editor = editingSession?.editor {
                            Task { await editor.save() }
                        }
                    } else {
                        self.actions?.save()
                    }
                }
                .keyboardShortcut("s")
                .disabled(!(entry?.model.canSave ?? (self.actions?.canSave == true)))
                Divider()
                Button(L("Lock")) { lockTarget?.requestLock() }
                    .keyboardShortcut("l")
                    .disabled(lockTarget == nil || lockTarget?.state == .locked)
                Button(L("Lock All")) {
                    if controller.resolveEntryWindows() { controller.app.lockAll() }
                }
                .keyboardShortcut("l", modifiers: [.command, .shift])
                .disabled(controller.app.sessions.isEmpty)
                Divider()
                if let session {
                    QuickUnlockToggle(session: session)
                }
            }

            // Edit > Undo and Redo: a text field being edited keeps its own undo; otherwise
            // they undo and redo database edits (CommandRouting.UndoRoute).
            CommandGroup(replacing: .undoRedo) {
                Button(L("Undo")) { undo(redo: false) }
                    .keyboardShortcut("z")
                Button(L("Redo")) { undo(redo: true) }
                    .keyboardShortcut("z", modifiers: [.command, .shift])
            }

            // Edit: Command-C copies the selected text, or the selected entry's password
            // when no text is selected (UX.md). The other items do what the system's do.
            CommandGroup(replacing: .pasteboard) {
                Button(L("Cut")) { CommandRouting.sendEditAction(#selector(NSText.cut(_:))) }
                    .keyboardShortcut("x")
                Button(L("Copy")) { copy() }
                    .keyboardShortcut("c")
                Button(L("Paste")) { CommandRouting.sendEditAction(#selector(NSText.paste(_:))) }
                    .keyboardShortcut("v")
                Button(L("Delete")) {
                    CommandRouting.sendEditAction(#selector(NSText.delete(_:)))
                }
                Button(L("Select All")) {
                    CommandRouting.sendEditAction(#selector(NSText.selectAll(_:)))
                }
                .keyboardShortcut("a")
            }
            CommandGroup(replacing: .textEditing) {
                Button(L("Find…")) { searchFocus?() }
                    .keyboardShortcut("f")
                    .disabled(searchFocus == nil)
                Button(L("Find Next")) { session?.library?.navigateMatches(backwards: false) }
                    .keyboardShortcut("g")
                    .disabled(session?.library?.canNavigateMatches != true)
                Button(L("Find Previous")) { session?.library?.navigateMatches(backwards: true) }
                    .keyboardShortcut("g", modifiers: [.command, .shift])
                    .disabled(session?.library?.canNavigateMatches != true)
            }

            // Entry.
            CommandMenu(L("Entry")) {
                // Command-C is Edit > Copy, which copies the password when no text is
                // selected; one menu item per key equivalent keeps the match unambiguous.
                Button(L("Copy Password")) { detail?.copyPassword() }
                    .disabled(!CommandRouting.canCopy("Password", in: detail))
                Button(L("Copy User Name")) { detail?.copyUserName() }
                    .keyboardShortcut("b")
                    .disabled(!CommandRouting.canCopy("UserName", in: detail))
                Button(L("Copy Website")) { detail?.copyURL() }
                    .keyboardShortcut("u")
                    .disabled(!CommandRouting.canCopy("URL", in: detail))
                Button(L("Copy One-Time Code")) { detail?.copyOneTimeCode() }
                    .keyboardShortcut("c", modifiers: [.command, .option])
                    .disabled(!CommandRouting.canCopyOneTimeCode(in: detail))
                Button(L("Read QR Code…")) { readingQR?.wrappedValue = true }
                    .disabled(actions == nil || readingQR == nil)
                Divider()
                Button(L("Open Website")) {
                    if let url = CommandRouting.webURL(in: detail) { NSWorkspace.shared.open(url) }
                }
                .keyboardShortcut("u", modifiers: [.command, .shift])
                .disabled(CommandRouting.webURL(in: detail) == nil)
                Divider()
                Button(CommandRouting.passwordIsRevealed(in: detail) ? L("Hide Password") : L("Reveal Password")) {
                    detail?.reveal("Password")
                }
                .keyboardShortcut("r", modifiers: [.command, .shift])
                .disabled(!CommandRouting.canCopy("Password", in: detail))
                Divider()
                // Command-Delete deletes to the line start in a text field (DeleteRoute).
                Button(L("Move to Recycle Bin")) { deleteEntry() }
                    .keyboardShortcut(.delete, modifiers: .command)
                    .disabled(actions?.canDeleteSelectedEntry != true)
            }

            // Database: settings, credentials, groups, recycle bin.
            CommandMenu(L("Database")) {
                Button(L("Database Settings…")) { actions?.ui.sheet = .databaseSettings }
                    .disabled(actions == nil)
                Button(L("Change Master Key…")) { actions?.ui.sheet = .changeMasterKey }
                    .disabled(actions == nil)
                Divider()
                Button(L("Password Health…")) { actions?.ui.sheet = .health }
                    .disabled(actions == nil)
                Button(L("Import…")) { actions?.ui.sheet = .importEntries }
                    .disabled(actions == nil)
                Button(L("Export as CSV…")) { actions?.ui.confirmation = .exportCSV }
                    .disabled(actions == nil)
                Button(L("Merge Another File…")) { actions?.ui.choosingMerge = true }
                    .disabled(actions?.canMerge != true)
                Divider()
                Button(L("Rename Group")) {
                    if let actions, let id = selectedGroup { actions.ui.renamingGroupID = id }
                }
                .disabled(selectedGroup == nil)
                Button(L("Delete Group…")) {
                    if let id = selectedGroup { actions?.requestDeleteGroup(id) }
                }
                .disabled(selectedGroup.map { actions?.canDeleteGroup($0) != true } ?? true)
                Divider()
                Button(L("Empty Recycle Bin…")) { actions?.requestEmptyRecycleBin() }
                    .disabled(actions?.hasRecycleBin != true)
            }

            // View: sidebar and toolbar items.
            CommandGroup(before: .sidebar) {
                DetailPositionPicker(settings: controller.app.settings)
                Divider()
            }
            // Together, as the macOS 26 SDK takes ten commands in one block.
            Group {
                SidebarCommands()
                ToolbarCommands()
            }
        }

        /// The tab's actions, unless a sheet or question is over it.
        private var front: SessionActions? {
            guard let actions, !actions.ui.isCovered, readingQR?.wrappedValue != true else { return nil }
            return actions
        }

        /// The group selected in the sidebar of the key window's tab.
        private var selectedGroup: String? {
            guard case .group(let id) = front?.library.selection else { return nil }
            return id
        }

        private func undo(redo: Bool) {
            let actions = CommandRouting.sheetIsOpen() ? nil : front
            let databaseCan = redo ? actions?.canRedo == true : actions?.canUndo == true
            switch CommandRouting.undoRoute(
                textEditing: CommandRouting.textIsEditing(), databaseCan: databaseCan)
            {
            case .text, .system: CommandRouting.sendUndo(redo: redo)
            case .vault: if redo { actions?.redo() } else { actions?.undo() }
            }
        }

        private func deleteEntry() {
            switch CommandRouting.deleteRoute(textEditing: CommandRouting.textIsEditing()) {
            case .text:
                CommandRouting.sendEditAction(#selector(NSResponder.deleteToBeginningOfLine(_:)))
            // Also behind a sheet the tab's own state does not know (New Database, History).
            case .entry: if !CommandRouting.sheetIsOpen() { front?.deleteSelectedEntry() }
            }
        }

        private func openDatabases() {
            connect()
            controller.runOpenPanel()
        }

        private func copy() {
            switch CommandRouting.copyRoute(
                textSelected: CommandRouting.textIsSelected(), detail: detail)
            {
            case .password: detail?.copyPassword()
            case .selectedText: CommandRouting.sendEditAction(#selector(NSText.copy(_:)))
            }
        }

        private func connect() {
            let openWindow = openWindow
            controller.connect(
                openWindowForSession: { openWindow(id: AppController.windowGroupID, value: $0) },
                openEmptyWindow: { openWindow(id: AppController.windowGroupID) })
        }
    }
#endif
