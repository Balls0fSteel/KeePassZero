// The unlock form shown in a locked tab (UX.md, Unlock form).

import SwiftUI

/// Password, key file, Touch ID, error, progress.
public struct UnlockView: View {
    @Bindable var session: DatabaseSession

    public init(session: DatabaseSession) {
        self.session = session
    }

    public var body: some View {
        // TODO(wave1): SecureField (focused), key file picker, Unlock / Cancel, error text,
        // progress while busy, Touch ID button.
        VStack(spacing: 12) {
            Text(session.displayName)
                .font(.title2)
            Text("Locked")
                .foregroundStyle(.secondary)
        }
        .padding(40)
    }
}
