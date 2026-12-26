// Headless snapshots of every view in light and dark at 1100x700, written to
// $KPZ_SNAPSHOT_DIR (never into the repository). Demo data only.

import Foundation
import KPZPlatform
import SwiftUI
import Testing

@testable import KPZUI

@MainActor
private enum Demo {
    static let size = CGSize(width: 1100, height: 700)

    static func library() -> LibraryModel {
        let day = Date(timeIntervalSince1970: 1_765_000_000)
        let entries = [
            EntryRow(
                id: "e1", title: "Demo Mail", userName: "demo-mail-user",
                url: "https://mail.example.test", modified: day, tags: ["email"]),
            EntryRow(
                id: "e2", title: "Demo Bank", userName: "demo-user",
                url: "https://bank.example.test", modified: day.addingTimeInterval(-86_400 * 9),
                tags: ["finance", "important"], hasOneTimeCode: true),
            EntryRow(
                id: "e3", title: "Demo Forum", userName: "forum_demo",
                url: "https://forum.example.test", modified: day.addingTimeInterval(-86_400 * 40)),
            EntryRow(id: "e4", title: "Demo Wi-Fi", userName: "", url: ""),
        ]
        let groups = [
            GroupNode(
                id: "g1", name: "Internet",
                children: [
                    GroupNode(id: "g1a", name: "Email"), GroupNode(id: "g1b", name: "Shopping"),
                ]),
            GroupNode(id: "g2", name: "Home"),
            GroupNode(id: "g3", name: "Work"),
        ]
        let library = LibraryModel(
            groups: groups, tags: ["email", "finance", "important"], entries: entries)
        library.selectedEntryID = "e2"
        return library
    }

    static func detail() -> EntryDetailModel {
        EntryDetailModel(
            entryID: "e2", title: "Demo Bank",
            fields: [
                FieldRow(id: "UserName", label: "User Name", value: "demo-user", isConcealed: false),
                FieldRow(id: "Password", label: "Password", value: nil, isConcealed: true),
                FieldRow(
                    id: "URL", label: "URL", value: "https://bank.example.test",
                    isConcealed: false),
                FieldRow(
                    id: "Notes", label: "Notes",
                    value: "Demo notes.\nSecond line of the notes.", isConcealed: false),
            ])
    }

    static func revealedDetail() -> EntryDetailModel {
        let detail = EntryDetailModel(
            entryID: "e2", title: "Demo Bank",
            fields: [
                FieldRow(id: "UserName", label: "User Name", value: "demo-user", isConcealed: false),
                FieldRow(
                    id: "Password", label: "Password", value: "O0l1I-Il1O0-demo", isConcealed: true),
            ])
        detail.reveal("Password")
        return detail
    }

    static func app(withRecents: Bool = false) -> AppModel {
        let suite = "KPZUI.viewtests.\(UUID().uuidString)"
        let defaults = UserDefaults(suiteName: suite) ?? .standard
        return AppModel(
            settings: AppSettings(defaults: defaults), recents: RecentDatabases(defaults: defaults),
            clipboard: InMemoryClipboard(), quickUnlock: InMemoryQuickUnlockStore(isAvailable: false))
    }
}

@MainActor
private func snap(_ view: some View, _ name: String) throws {
    for (scheme, suffix) in [(ColorScheme.light, "light"), (.dark, "dark")] {
        let url = try Snapshot.write(
            view, name: "\(name)-\(suffix)", size: Demo.size, colorScheme: scheme,
            mode: .hostingView)
        #expect(FileManager.default.fileExists(atPath: url.path))
    }
}

@MainActor
@Test func welcomeSnapshots() throws {
    try snap(WelcomeView(app: Demo.app()), "Welcome")
    let recents = (1...3).map {
        RecentDatabase(
            displayName: "Demo Database \($0)", bookmark: Data(),
            lastOpened: Date(timeIntervalSinceNow: -Double($0) * 86_400))
    }
    try snap(
        RecentDatabasesList(items: recents, open: { _ in }, remove: { _ in })
            .padding(40), "Welcome-recents-list")
}

@MainActor
@Test func unlockSnapshots() throws {
    let session = DatabaseSession(displayName: "Demo Database")
    try snap(UnlockView(session: session), "Unlock-empty")

    let withKey = DatabaseSession(displayName: "Demo Database")
    withKey.unlockForm.keyFileURL = URL(filePath: "/demo/demo.keyx")
    withKey.unlockForm.rememberKeyFile = true
    withKey.unlockForm.canQuickUnlock = true
    withKey.unlockForm.errorMessage = "Wrong password or key file."
    try snap(UnlockView(session: withKey), "Unlock-keyfile-error-touchid")

    let busy = DatabaseSession(displayName: "Demo Database")
    busy.unlockForm.isBusy = true
    try snap(UnlockView(session: busy), "Unlock-busy")
}

@MainActor
@Test func libraryAndDetailSnapshots() throws {
    let library = Demo.library()
    try snap(LibraryView(library: library, onLock: {}), "Library")
    try snap(EntryDetailView(detail: Demo.detail(), tags: ["finance", "important"]), "Detail")
    try snap(EntryDetailView(detail: Demo.revealedDetail()), "Detail-revealed")
    try snap(EntryDetailView(detail: nil), "Detail-empty")
    try snap(LibraryView(library: LibraryModel()), "Library-empty")
}

@MainActor
@Test func settingsSnapshots() throws {
    let settings = Demo.app().settings
    for (scheme, suffix) in [(ColorScheme.light, "light"), (.dark, "dark")] {
        _ = try Snapshot.write(
            SettingsView(settings: settings), name: "Settings-\(suffix)",
            size: CGSize(width: 480, height: 520), colorScheme: scheme, mode: .hostingView)
    }
}

@MainActor
@Test func securitySettingsAndOneTimeCodeSnapshots() throws {
    let settings = Demo.app().settings
    for (scheme, suffix) in [(ColorScheme.light, "light"), (.dark, "dark")] {
        _ = try Snapshot.write(
            SecuritySettings(settings: settings), name: "Settings-security-\(suffix)",
            size: CGSize(width: 480, height: 520), colorScheme: scheme, mode: .hostingView)
        _ = try Snapshot.write(
            OneTimeCodeRow(code: "123456", secondsLeft: 18, copy: {}).padding(20),
            name: "OneTimeCode-\(suffix)", size: CGSize(width: 600, height: 100),
            colorScheme: scheme, mode: .hostingView)
    }
}

#if os(macOS)
    @MainActor
    @Test func databaseWindowCanShrinkVertically() throws {
        let controller = AppController(app: Demo.app())
        let welcome = NSHostingController(rootView: DatabaseWindow(controller: controller, sessionID: .constant(nil)))
        #expect(welcome.sizeThatFits(in: .zero).height <= 400)
        let session = DatabaseSession(displayName: "Demo Database")
        session.unlockForm.hardwareKey.isOn = true
        let locked = NSHostingController(rootView: SessionView(session: session).databaseWindowLayout(unlocked: false))
        #expect(locked.sizeThatFits(in: .zero).height <= 400)
        let view = LibraryView(library: Demo.library()).databaseWindowLayout(unlocked: true)
        let host = NSHostingController(rootView: view)
        let minimum = host.sizeThatFits(in: .zero)
        #expect(minimum.height <= 400)
        #expect(minimum.width <= 820)
        for height: CGFloat in [400, 640, 850] {
            let size = host.sizeThatFits(in: CGSize(width: 940, height: height))
            #expect(size.height == height)
        }
        _ = try Snapshot.write(
            view, name: "Library-short", size: CGSize(width: 820, height: 400),
            colorScheme: .light, mode: .hostingView)
    }

    @MainActor
    @Test func detailsBelowTheListFitTheSmallestWindow() throws {
        let view = LibraryView(library: Demo.library(), detailPosition: .below, onLock: {})
            .databaseWindowLayout(unlocked: true)
        let minimum = NSHostingController(rootView: view).sizeThatFits(in: .zero)
        #expect(minimum.height <= 400)
        #expect(minimum.width <= 820)
        for (name, size) in [("short", CGSize(width: 820, height: 400)), ("default", CGSize(width: 1080, height: 640))] {
            for (scheme, suffix) in [(ColorScheme.light, "light"), (.dark, "dark")] {
                _ = try Snapshot.write(
                    view, name: "Library-below-\(name)-\(suffix)", size: size,
                    colorScheme: scheme, mode: .hostingView)
            }
        }
    }

    @MainActor
    @Test func narrowOneTimeCodeMovesCountdownBelowDigits() throws {
        for code in ["123456", "12345678"] {
            let row = OneTimeCodeRow(code: code, secondsLeft: 18, copy: {}).padding(20)
            let host = NSHostingController(rootView: row)
            // As in the smallest detail column.
            #expect(host.sizeThatFits(in: CGSize(width: 264, height: 240)).width <= 264)
            let narrow = host.sizeThatFits(in: CGSize(width: 200, height: 240))
            let wide = host.sizeThatFits(in: CGSize(width: 480, height: 240))
            #expect(narrow.width <= 200)
            #expect(narrow.height > wide.height)
            _ = try Snapshot.write(
                row, name: "OneTimeCode-narrow-\(code.count)", size: CGSize(width: 200, height: 124),
                colorScheme: .light, mode: .hostingView)
        }
    }
#endif
