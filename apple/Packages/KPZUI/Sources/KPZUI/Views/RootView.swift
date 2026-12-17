// The window's content: welcome view with no database, else the session's view.
// TODO(wave2): one window tab per session (D8); this shows the first session for now.

import SwiftUI

/// Root of a window.
public struct RootView: View {
    @Bindable var app: AppModel

    public init(app: AppModel) {
        self.app = app
    }

    public var body: some View {
        if let session = app.sessions.first {
            SessionView(session: session)
        } else {
            WelcomeView(app: app)
        }
    }
}

/// One database tab: unlock form while locked, library while unlocked.
public struct SessionView: View {
    @Bindable var session: DatabaseSession

    public init(session: DatabaseSession) {
        self.session = session
    }

    public var body: some View {
        if let library = session.library, session.state == .unlocked {
            LibraryView(library: library, onLock: { session.lock() })
        } else {
            UnlockView(session: session)
        }
    }
}
