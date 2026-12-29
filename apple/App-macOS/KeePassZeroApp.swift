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
                // In the next turn: SwiftUI brings a window of its own choice forward first.
                .onOpenURL { url in Task { @MainActor in delegate.controller.openURL(url) } }
                .handlesExternalEvents(preferring: ["*"], allowing: ["*"])
        }
        .handlesExternalEvents(matching: ["*"])
        .defaultSize(width: 1080, height: 640)
        .windowResizability(.contentMinSize)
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

        // Help > Licence and Third-Party Notices.
        Window(LicenceWindow.title, id: LicenceWindow.windowID) {
            LicenceWindow()
        }
        .restorationBehavior(.disabled)

        Settings {
            SettingsView(
                settings: delegate.controller.app.settings, browser: delegate.controller.app.browser,
                support: delegate.support,
                recents: delegate.controller.app.recents.items)
        }
    }
}

/// Launch and quit: the lock triggers start at launch; quitting locks every database and
/// clears the clipboard if it still holds our copy.
@MainActor
final class AppDelegate: NSObject, NSApplicationDelegate {
    let controller: AppController
    /// The optional support purchase (D26); empty product list in a build without one.
    let support: SupportModel

    override init() {
        // Settings and the recent list live in the app group the AutoFill extension shares
        // (a team-signed build); an ad-hoc build keeps them in the standard defaults. The
        // first launch with the group copies the older settings over.
        let container = SharedContainer.current()
        container.migrate(from: .standard)
        controller = AppController(
            app: AppModel(
                settings: AppSettings(defaults: container.defaults),
                recents: RecentDatabases(defaults: container.defaults),
                clipboard: SystemClipboard(),
                quickUnlock: SecureEnclaveQuickUnlockStore(),
                sharedContainer: container))
        support = SupportModel(
            store: StoreKitSupportStore(), productIDs: SupportConfiguration.productIDs(),
            defaults: container.defaults)
        super.init()
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        controller.start()
        // Only a user who opened the Support pane before gets StoreKit's listener.
        Task { await support.resume() }
    }

    /// Of several files opened at once SwiftUI hands only the first to `onOpenURL`; the
    /// others come here.
    func application(_ application: NSApplication, open urls: [URL]) {
        Task { @MainActor in
            for url in urls { controller.openURL(url) }
        }
    }

    func applicationShouldTerminate(_ sender: NSApplication) -> NSApplication.TerminateReply {
        guard controller.resolveEntryWindows() else { return .terminateCancel }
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
