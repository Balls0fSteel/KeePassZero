// What the menu commands act on: the frontmost tab's session, its selected entry and its
// search field (UX.md, Keyboard). Each database window publishes these with
// `focusedSceneValue`; `KeePassZeroCommands` reads them with `@FocusedValue`.

import SwiftUI

/// Puts keyboard focus in a tab's search field (Edit > Find).
public struct SearchFocusAction {
    let focus: @MainActor () -> Void

    public init(_ focus: @escaping @MainActor () -> Void) {
        self.focus = focus
    }

    @MainActor
    public func callAsFunction() { focus() }
}

extension FocusedValues {
    /// The session shown in the key window's tab.
    @Entry public var databaseSession: DatabaseSession?
    /// The selected entry's detail in the key window's tab, while unlocked.
    @Entry public var entryDetail: EntryDetailModel?
    /// Focuses the key window's search field, while unlocked.
    @Entry public var searchFocus: SearchFocusAction?
}
