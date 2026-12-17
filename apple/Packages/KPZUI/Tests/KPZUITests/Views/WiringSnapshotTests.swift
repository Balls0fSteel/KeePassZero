// Headless snapshots of the views added for the app wiring: the window root (welcome and a
// locked tab) and the Touch ID option. Demo data only; files go to $KPZ_SNAPSHOT_DIR.

import Foundation
import KPZPlatform
import SwiftUI
import Testing

@testable import KPZUI

@MainActor
@Test func wiringSnapshots() throws {
    let suite = "KPZUI.wiringtests.\(UUID().uuidString)"
    let defaults = UserDefaults(suiteName: suite) ?? .standard
    let app = AppModel(
        settings: AppSettings(defaults: defaults), recents: RecentDatabases(defaults: defaults),
        clipboard: InMemoryClipboard(), quickUnlock: InMemoryQuickUnlockStore(isAvailable: false),
        defaults: defaults)
    let controller = AppController(app: app, defaults: defaults)
    let session = DatabaseSession(displayName: "Demo Database")
    let size = CGSize(width: 900, height: 600)
    for (scheme, suffix) in [(ColorScheme.light, "light"), (.dark, "dark")] {
        _ = try Snapshot.write(
            DatabaseWindow(controller: controller, sessionID: .constant(nil)),
            name: "Window-welcome-\(suffix)", size: size, colorScheme: scheme,
            mode: .hostingView)
        _ = try Snapshot.write(
            SessionView(session: session), name: "Window-locked-\(suffix)", size: size,
            colorScheme: scheme, mode: .hostingView)
        _ = try Snapshot.write(
            Form { QuickUnlockToggle(session: session) }.formStyle(.grouped),
            name: "QuickUnlockToggle-unavailable-\(suffix)",
            size: CGSize(width: 520, height: 140), colorScheme: scheme, mode: .hostingView)
    }
    defaults.removePersistentDomain(forName: suite)
}
