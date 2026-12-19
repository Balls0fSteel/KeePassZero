// "Use Touch ID for This Database" (D13): in the File menu and the tab's toolbar menu.
// UX.md keeps per-database options in Database Settings, which arrive with editing (M5).

import SwiftUI

/// Turns quick unlock on or off for one database; disabled with a reason when this Mac or
/// this build cannot do it (no Touch ID, or an ad-hoc signed build without a team).
public struct QuickUnlockToggle: View {
    @Bindable var session: DatabaseSession

    public init(session: DatabaseSession) {
        self.session = session
    }

    public var body: some View {
        let possible = session.quickUnlockPossible
        let unavailable = session.usesHardwareKey ? Self.hardwareKey : Self.unavailable
        Toggle(
            L("Use Touch ID for This Database"),
            isOn: Binding(
                get: { session.isQuickUnlockEnabled },
                set: { session.setQuickUnlockEnabled($0) })
        )
        .disabled(!possible)
        .help(Text(possible ? Self.hint : unavailable))
        .accessibilityHint(Text(possible ? Self.hint : unavailable))
        if !possible {
            Text(unavailable)
                .font(.callout)
                .foregroundStyle(.secondary)
        }
    }

    static let hint = L("Lets Touch ID unlock this database; it starts after an unlock with the password.")
    static let hardwareKey = L(
        "Touch ID is not used with a hardware key: the key is asked at every unlock.")
    static let unavailable = L(
        "Touch ID is not available: this Mac has none, or this build is not signed with a team.")
}
