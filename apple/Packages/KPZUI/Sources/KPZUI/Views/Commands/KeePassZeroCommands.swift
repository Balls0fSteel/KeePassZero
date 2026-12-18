// The menu bar (UX.md, Keyboard) for the read-only app of M4: no command edits a database.
// Commands act on the frontmost tab through focused scene values (FocusedValues.swift).

#if os(macOS)
    import AppKit
    import SwiftUI

    /// File, Edit, Entry and View commands. Window and Help are the system's (the Window
    /// menu brings the tab commands: Show Tab Bar, Show All Tabs, Merge All Windows).
    public struct KeePassZeroCommands: Commands {
        let controller: AppController

        @FocusedValue(\.databaseSession) private var session
        @FocusedValue(\.entryDetail) private var detail
        @FocusedValue(\.searchFocus) private var searchFocus
        @Environment(\.openWindow) private var openWindow

        public init(controller: AppController) {
            self.controller = controller
        }

        public var body: some Commands {
            // File. Replacing `.newItem` also removes "New Window" (Command-N is New Entry
            // from M5). The system's Close (Command-W) closes the tab, which closes and
            // locks its database.
            CommandGroup(replacing: .newItem) {
                Button(L("Open…")) { openDatabases() }
                    .keyboardShortcut("o")
                Button(L("Open in New Tab…")) { openDatabases() }
                    .keyboardShortcut("t")
            }
            CommandGroup(after: .saveItem) {
                Divider()
                Button(L("Lock")) { session?.lockSoon() }
                    .keyboardShortcut("l")
                    .disabled(session == nil || session?.state == .locked)
                Button(L("Lock All")) { controller.app.lockAll() }
                    .keyboardShortcut("l", modifiers: [.command, .shift])
                    .disabled(controller.app.sessions.isEmpty)
                Divider()
                if let session {
                    QuickUnlockToggle(session: session)
                }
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
                Button(L("Copy URL")) { detail?.copyURL() }
                    .keyboardShortcut("u")
                    .disabled(!CommandRouting.canCopy("URL", in: detail))
                Button(L("Copy One-Time Code")) { detail?.copyOneTimeCode() }
                    .keyboardShortcut("c", modifiers: [.command, .option])
                    .disabled(!CommandRouting.canCopyOneTimeCode(in: detail))
                Divider()
                Button(L("Open URL")) {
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
            }

            // View: sidebar and toolbar items.
            SidebarCommands()
            ToolbarCommands()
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
