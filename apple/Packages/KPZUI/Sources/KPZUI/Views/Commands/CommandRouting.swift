// Decisions behind the menu commands, kept apart from the menus so tests can check them.

import Foundation

#if os(macOS)
    import AppKit
#endif

/// Where Command-C goes (UX.md: "Command-C copies the password only when no text is
/// selected; otherwise it copies the text").
public enum CopyRoute: Sendable, Equatable {
    /// Send the standard copy action to the focused text.
    case selectedText
    /// Copy the selected entry's password with the clipboard rules.
    case password
}

/// The rules for the Entry menu and Edit > Copy.
@MainActor
public enum CommandRouting {
    /// Command-C: the text when some is selected or there is no password to copy, else the
    /// password.
    public static func copyRoute(textSelected: Bool, detail: EntryDetailModel?) -> CopyRoute {
        if textSelected { return .selectedText }
        return canCopy("Password", in: detail) ? .password : .selectedText
    }

    /// The selected entry has a non-empty field `id` (standard key or custom name).
    public static func canCopy(_ id: FieldRow.ID, in detail: EntryDetailModel?) -> Bool {
        detail?.fields.contains { $0.id == id } ?? false
    }

    /// The selected entry has a one-time code to copy.
    public static func canCopyOneTimeCode(in detail: EntryDetailModel?) -> Bool {
        detail?.hasOneTimeCode == true || detail?.oneTimeCode != nil
    }

    /// The entry's URL as a web link to open, or nil (only http and https are opened).
    public static func webURL(in detail: EntryDetailModel?) -> URL? {
        guard let text = detail?.fields.first(where: { $0.id == "URL" })?.value,
            let url = URL(string: text.trimmingCharacters(in: .whitespacesAndNewlines)),
            let scheme = url.scheme?.lowercased(), scheme == "http" || scheme == "https"
        else { return nil }
        return url
    }

    /// The password row is revealed in the detail.
    public static func passwordIsRevealed(in detail: EntryDetailModel?) -> Bool {
        detail?.revealed.contains("Password") ?? false
    }

    #if os(macOS)
        /// True when the key window's focused view holds selected text that it can copy.
        public static func textIsSelected() -> Bool {
            let copy = #selector(NSText.copy(_:))
            guard let responder = NSApp.keyWindow?.firstResponder else { return false }
            if let text = responder as? NSTextView {
                return text.selectedRanges.contains { $0.rangeValue.length > 0 }
            }
            guard let target = NSApp.target(forAction: copy, to: nil, from: nil) as AnyObject?
            else { return false }
            let item = NSMenuItem(title: "", action: copy, keyEquivalent: "")
            if let validator = target as? any NSMenuItemValidation {
                return validator.validateMenuItem(item)
            }
            if let validator = target as? any NSUserInterfaceValidations {
                return validator.validateUserInterfaceItem(item)
            }
            return false
        }

        /// Sends a standard edit action (cut, copy, paste, delete, select all) to the focused
        /// view, as the system's Edit menu would.
        public static func sendEditAction(_ action: Selector) {
            NSApp.sendAction(action, to: nil, from: nil)
        }
    #endif
}
