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

        // Window > Password Generator (UX.md, Keyboard: Option-Command-G).
        Window(PasswordGeneratorWindow.title, id: PasswordGeneratorWindow.windowID) {
            PasswordGeneratorWindow(app: delegate.controller.app)
        }
        .keyboardShortcut("g", modifiers: [.command, .option])
        .windowResizability(.contentSize)
        .restorationBehavior(.disabled)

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
            // A database that can neither be saved nor kept stops the quit (its banner
            // says why); nothing is dropped.
            let safe = await controller.app.saveAllBeforeLock()
            sender.reply(toApplicationShouldTerminate: safe)
        }
        return .terminateLater
    }

    func applicationWillTerminate(_ notification: Notification) {
        controller.finishTermination()
    }
}
