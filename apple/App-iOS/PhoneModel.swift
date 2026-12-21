import KPZCore
import KPZPlatform
import KPZUI
import SwiftUI
import UniformTypeIdentifiers

@MainActor
final class PhoneClipboard: ClipboardService {
    private var owned: Int?
    private var timer: Task<Void, Never>?

    func copy(secret: String, clearAfter: Duration?) {
        timer?.cancel()
        let board = UIPasteboard.general
        let lifetime = clearAfter ?? .seconds(30)
        let expiry = Date().addingTimeInterval(Double(lifetime.components.seconds))
        board.setItems([[UTType.utf8PlainText.identifier: secret, "org.nspasteboard.ConcealedType": Data()]],
                       options: [.localOnly: true, .expirationDate: expiry])
        owned = board.changeCount
        timer = Task { [weak self] in
            do { try await Task.sleep(for: lifetime) } catch { return }
            self?.clearIfOurs()
        }
    }

    func clearIfOurs() {
        timer?.cancel()
        if owned == UIPasteboard.general.changeCount { UIPasteboard.general.items = [] }
        owned = nil
    }
}

@MainActor @Observable
final class PhoneModel {
    let app: AppModel
    private(set) var current: DatabaseSession?
    var badFile = false

    init(container: SharedContainer = .current(),
         quick: any QuickUnlockStore = SecureEnclaveQuickUnlockStore()) {
        _ = hardenProcess()
        let defaults = container.defaults
        app = AppModel(settings: AppSettings(defaults: defaults),
                       recents: RecentDatabases(defaults: defaults),
                       clipboard: PhoneClipboard(), quickUnlock: quick,
                       sharedContainer: container)
        app.refreshSharedBookmarks()
    }

    func open(_ url: URL) {
        guard url.isFileURL, !url.hasDirectoryPath, url.pathExtension.lowercased() == "kdbx"
        else { badFile = true; return }
        let started = url.startAccessingSecurityScopedResource()
        defer { if started { url.stopAccessingSecurityScopedResource() } }
        close()
        current = app.open(url: url)
    }

    func open(_ recent: RecentDatabase) {
        close()
        current = app.open(recent: recent)
    }

    func close() {
        if let current { app.close(current) }
        current = nil
    }

    func setRemembered(_ enabled: Bool) {
        if !enabled {
            for recent in app.recents.items { forget(recent) }
        }
        app.recents.isEnabled = enabled
        app.settings.recentListEnabled = enabled
    }

    func forget(_ recent: RecentDatabase) {
        try? app.quickUnlock.remove(for: recent.id)
        app.settings.setQuickUnlockEnabled(false, for: recent.id)
        app.removeRecent(id: recent.id)
    }

    // Phone sessions expose no mutation commands, so locking is synchronous.
    func lock() { current?.lock() }
}
