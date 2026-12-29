#if os(macOS)
    import AppKit
    import KPZPlatform
    import SwiftUI

    /// One set per unlocked library. Entry IDs never become scene restoration data,
    /// window titles or frame autosave keys.
    @MainActor
    @Observable
    final class EntryWindows {
        @ObservationIgnored private var windows: [String: EntryWindow] = [:]
        weak var focused: EntryWindow?

        func window(for id: String, editor: DatabaseEditor) -> EntryWindow? {
            guard !editor.isClosing, !editor.vault.isLocked() else { return nil }
            if let existing = windows[id] {
                if existing.model.isDirty || existing.model.importingFiles || existing.model.matchesCurrentEntry() {
                    if existing.window.isMiniaturized { existing.window.deminiaturize(nil) }
                    return existing
                }
                existing.window.close()
            }
            guard let model = EntryEditorModel(editor: editor, entryID: id) else { return nil }
            return place(EntryWindow(model: model, key: id, owner: self), editor: editor)
        }

        /// A window for an entry that exists only once it is saved; `made` hears its ID and
        /// its group then.
        func newEntry(in group: String, editor: DatabaseEditor, made: @escaping (String, String) -> Void) -> EntryWindow? {
            guard !editor.isClosing, !editor.vault.isLocked() else { return nil }
            let key = "new in " + group
            if let existing = windows[key] {
                if !existing.model.isDirty {
                    if existing.window.isMiniaturized { existing.window.deminiaturize(nil) }
                    return existing
                }
                // Filled in: it keeps its window and makes room for one more.
                existing.key = UUID().uuidString
                windows[existing.key] = existing
            }
            let model = EntryEditorModel(editor: editor, newIn: group)
            let item = EntryWindow(model: model, key: key, owner: self)
            item.made = made
            return place(item, editor: editor)
        }

        private func place(_ item: EntryWindow, editor: DatabaseEditor) -> EntryWindow {
            ScreenCapture.setBlocked(editor.sessionServices.settings.blockScreenCapture, for: item.window)
            if let previous = windows.values.first(where: { $0.window.isVisible })?.window {
                let frame = previous.frame
                let point = NSPoint(x: frame.minX + 26, y: frame.maxY - 26)
                item.window.setFrameTopLeftPoint(point)
                if let screen = previous.screen {
                    item.window.setFrame(item.window.constrainFrameRect(item.window.frame, to: screen), display: false)
                }
            } else {
                item.window.center()
            }
            windows[item.key] = item
            return item
        }

        func remove(_ item: EntryWindow) {
            if focused === item { focused = nil }
            windows[item.key] = nil
        }

        func applyScreenCapture(_ blocked: Bool) {
            for item in windows.values { ScreenCapture.setBlocked(blocked, for: item.window) }
        }

        /// User-initiated database close, lock or quit. Never prompt on a security lock.
        func resolveChanges() -> Bool {
            for item in Array(windows.values) where item.model.isDirty {
                item.window.makeKeyAndOrderFront(nil)
                guard item.resolveChanges() else { return false }
                item.window.close()
            }
            return true
        }

        /// The edits an automatic lock keeps in a recovery copy.
        var unsaved: [EntryEditorModel] { windows.values.map(\.model).filter(\.isDirty) }

        /// Synchronous, including when a sheet is up or the editor is minimized.
        func discardAll() {
            for item in Array(windows.values) { item.window.close() }
        }
    }

    @MainActor
    final class EntryWindow: NSObject, NSWindowDelegate {
        let model: EntryEditorModel
        let window: NSWindow
        /// What its owner finds it by.
        fileprivate(set) var key: String
        fileprivate var made: ((String, String) -> Void)?
        private weak var owner: EntryWindows?

        init(model: EntryEditorModel, key: String, owner: EntryWindows) {
            self.model = model
            self.key = key
            self.owner = owner
            window = NSWindow(
                contentRect: NSRect(x: 0, y: 0, width: 540, height: 600),
                styleMask: [.titled, .closable, .miniaturizable, .resizable],
                backing: .buffered, defer: false)
            super.init()
            window.isReleasedWhenClosed = false
            window.isRestorable = false
            window.tabbingMode = .disallowed
            window.title =
                model.isNew
                ? String(localized: "New Entry", bundle: .module) : String(localized: "Edit Entry", bundle: .module)
            window.delegate = self
            // Escape asks like the close button: a stray key must not drop what was typed.
            let content = EntryEditorView(
                model: model, close: { [weak window] in window?.close() },
                cancel: { [weak window] in window?.performClose(nil) })
                .onChange(of: model.isDirty) { [weak window] _, dirty in
                    window?.isDocumentEdited = dirty
                }
            let host = NSHostingView(rootView: content)
            host.sizingOptions = []
            window.contentView = host
            window.contentMinSize = NSSize(width: 440, height: 340)
        }

        func windowDidBecomeKey(_ notification: Notification) {
            owner?.focused = self
        }

        func windowDidResignKey(_ notification: Notification) {
            if owner?.focused === self { owner?.focused = nil }
        }

        @discardableResult
        func save() -> Bool {
            guard model.save() else { return false }
            window.close()
            return true
        }

        func windowShouldClose(_ sender: NSWindow) -> Bool {
            resolveChanges()
        }

        func resolveChanges() -> Bool {
            guard model.isDirty else { return true }
            let alert = NSAlert()
            alert.messageText = String(localized: "Save changes to this entry?", bundle: .module)
            alert.informativeText = String(localized: "Your edits have not been saved yet.", bundle: .module)
            alert.addButton(withTitle: String(localized: "Save", bundle: .module)).isEnabled = model.canSave
            alert.addButton(withTitle: String(localized: "Discard", bundle: .module)).hasDestructiveAction = true
            alert.addButton(withTitle: String(localized: "Cancel", bundle: .module)).keyEquivalent = "\u{1b}"
            switch alert.runModal() {
            case .alertFirstButtonReturn: return model.save()
            case .alertSecondButtonReturn: return true
            default: return false
            }
        }

        func windowWillClose(_ notification: Notification) {
            if let id = model.createdID, let group = model.destination { made?(id, group) }
            made = nil
            model.discard()
            for sheet in window.sheets { window.endSheet(sheet, returnCode: .cancel) }
            window.contentView = nil
            owner?.remove(self)
        }
    }
#endif
