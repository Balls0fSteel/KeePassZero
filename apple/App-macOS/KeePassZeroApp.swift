// The Mac app's entry point. Almost everything lives in the packages KPZUI and KPZPlatform;
// this target wires them into scenes, menus and window tabs.
// TODO(wave2): one window tab per database (D8), menus and shortcuts (UX.md), lock triggers.

import KPZPlatform
import KPZUI
import SwiftUI

@main
struct KeePassZeroApp: App {
    @State private var app = AppModel(
        settings: AppSettings(),
        recents: RecentDatabases(),
        clipboard: SystemClipboard(),
        quickUnlock: SecureEnclaveQuickUnlockStore())

    var body: some Scene {
        WindowGroup {
            RootView(app: app)
        }
        Settings {
            SettingsView(settings: app.settings)
        }
    }
}
