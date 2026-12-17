// Shown with no database open (UX.md, Windows and tabs): Open, Create, recent databases.

import SwiftUI

/// The welcome view.
public struct WelcomeView: View {
    @Bindable var app: AppModel

    public init(app: AppModel) {
        self.app = app
    }

    public var body: some View {
        // TODO(wave1): Open / Create buttons, recent list, empty state text.
        VStack(spacing: 12) {
            Image(systemName: "lock.shield")
                .font(.system(size: 48))
                .accessibilityHidden(true)
            Text("KeePassZero")
                .font(.largeTitle)
            Text("Open a database to begin.")
                .foregroundStyle(.secondary)
        }
        .padding(40)
        .frame(minWidth: 480, minHeight: 320)
    }
}
