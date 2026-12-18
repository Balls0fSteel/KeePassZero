// The Mac app's entry point. Almost everything lives in the packages KPZUI and KPZPlatform;
// this target only installs them: one window per database, tabbed together (D8), the menu
// commands (UX.md, Keyboard), the Settings window, and the launch and quit hooks (D12).

import AppKit
import KPZPlatform
import KPZUI
import SwiftUI

@main
struct KeePassZeroApp: App {
    @NSApplicationDelegateAdaptor(AppDelegate.self) private var delegate

    var body: some Scene {
        WindowGroup(id: AppController.windowGroupID, for: UUID.self) { $sessionID in
            DatabaseWindow(controller: delegate.controller, sessionID: $sessionID)
        }
        // The app restores its own tabs, locked, from bookmarks (AppController); the
        // system's window restoration would bring back windows without their sessions.
        .restorationBehavior(.disabled)
        .commands {
            KeePassZeroCommands(controller: delegate.controller)
        }

        Settings {
            SettingsView(settings: delegate.controller.app.settings)
        }
    }
}

/// Launch and quit: the lock triggers start at launch; quitting locks every database and
/// clears the clipboard if it still holds our copy.
@MainActor
final class AppDelegate: NSObject, NSApplicationDelegate {
    let controller = AppController(
        app: AppModel(
            settings: AppSettings(),
            recents: RecentDatabases(),
            clipboard: SystemClipboard(),
            quickUnlock: SecureEnclaveQuickUnlockStore()))

    func applicationDidFinishLaunching(_ notification: Notification) {
        controller.start()
    }

    func applicationShouldTerminate(_ sender: NSApplication) -> NSApplication.TerminateReply {
        controller.prepareForTermination()
        guard controller.app.hasUnsavedChanges else { return .terminateNow }
        // Unsaved edits are written (or kept in the container) before the process ends.
        Task { @MainActor in
            await controller.app.saveAllBeforeLock()
            sender.reply(toApplicationShouldTerminate: true)
        }
        return .terminateLater
    }

    func applicationWillTerminate(_ notification: Notification) {
        controller.finishTermination()
    }
}
