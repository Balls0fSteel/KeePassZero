// Native-messaging manifests (M8): the JSON per browser family, the folders, and writing.

#if os(macOS)
    import Foundation
    import Testing

    @testable import KPZPlatform

    private func object(_ data: Data) throws -> [String: Any] {
        try #require(JSONSerialization.jsonObject(with: data) as? [String: Any])
    }

    @Test func chromeManifestListsOriginsAndFirefoxListsExtensions() throws {
        let chrome = try object(
            NativeMessagingManifest.json(for: .chrome, proxyPath: "/Applications/App.app/Contents/Helpers/p"))
        #expect(chrome["name"] as? String == "org.keepassxc.keepassxc_browser")
        #expect(chrome["type"] as? String == "stdio")
        #expect(chrome["path"] as? String == "/Applications/App.app/Contents/Helpers/p")
        let origins = try #require(chrome["allowed_origins"] as? [String])
        #expect(!origins.isEmpty)
        #expect(origins.allSatisfy { $0.hasPrefix("chrome-extension://") && $0.hasSuffix("/") })
        #expect(chrome["allowed_extensions"] == nil)

        let firefox = try object(NativeMessagingManifest.json(for: .firefox, proxyPath: "/p"))
        #expect((firefox["allowed_extensions"] as? [String])?.isEmpty == false)
        #expect(firefox["allowed_origins"] == nil)
    }

    @Test func pathsWithSlashesAreNotEscaped() throws {
        let text = String(
            decoding: try NativeMessagingManifest.json(for: .chrome, proxyPath: "/a/b"), as: UTF8.self)
        #expect(text.contains("\"/a/b\""))
    }

    @Test func foldersFollowTheBrowsers() {
        let home = URL(fileURLWithPath: "/Users/u")
        #expect(
            NativeMessagingInstaller.nativeMessagingFolder(for: .chrome, home: home).path
                == "/Users/u/Library/Application Support/Google/Chrome/NativeMessagingHosts") // synthetic path; privacy-check: allow
        #expect(
            NativeMessagingInstaller.nativeMessagingFolder(for: .firefox, home: home).path
                == "/Users/u/Library/Application Support/Mozilla/NativeMessagingHosts") // synthetic path; privacy-check: allow
    }

    @Test func appRenameRefreshesTheBrowserHelperInTheRememberedFolder() throws {
        let home = try makeTemporaryDirectory()
        defer { try? FileManager.default.removeItem(at: home) }
        let defaults = freshDefaults()
        let old = home.appending(path: "KeePassZero.app/Contents/Helpers/keepasszero-proxy")
        let current = home.appending(path: "VaultBadger.app/Contents/Helpers/vaultbadger-proxy")
        for proxy in [old, current] {
            try FileManager.default.createDirectory(at: proxy.deletingLastPathComponent(), withIntermediateDirectories: true)
            try Data("#!/bin/sh\n".utf8).write(to: proxy)
            try FileManager.default.setAttributes([.posixPermissions: 0o755], ofItemAtPath: proxy.path)
        }
        let folder = NativeMessagingInstaller.nativeMessagingFolder(for: .chrome, home: home)
        let file = try NativeMessagingInstaller(defaults: defaults).install(.chrome, into: folder, proxy: old, home: home)
        try FileManager.default.removeItem(at: old)

        let installer = NativeMessagingInstaller(defaults: defaults)
        #expect(installer.refreshAll(proxy: current, home: home) == [.chrome])
        let updated = try object(Data(contentsOf: file))
        #expect(updated["path"] as? String == current.path)
        #expect(updated["description"] as? String == "VaultBadger browser support")
        #expect(updated["name"] as? String == "org.keepassxc.keepassxc_browser")
    }

    @Test func installWritesIntoTheChosenFolderOrItsParentAndRefusesOthers() throws {
        let home = try makeTemporaryDirectory()
        defer { try? FileManager.default.removeItem(at: home) }
        let proxy = home.appending(path: "proxy")
        try Data("#!/bin/sh\n".utf8).write(to: proxy)
        try FileManager.default.setAttributes([.posixPermissions: 0o755], ofItemAtPath: proxy.path)
        let installer = NativeMessagingInstaller(defaults: freshDefaults())

        // Picking the parent makes the NativeMessagingHosts folder.
        let parent = home.appending(path: "Library/Application Support/Google/Chrome", directoryHint: .isDirectory)
        try FileManager.default.createDirectory(at: parent, withIntermediateDirectories: true)
        let file = try installer.install(.chrome, into: parent, proxy: proxy, home: home)
        #expect(file.lastPathComponent == "org.keepassxc.keepassxc_browser.json")
        #expect(file.deletingLastPathComponent().lastPathComponent == "NativeMessagingHosts")
        let written = try object(Data(contentsOf: file))
        #expect(written["path"] as? String == proxy.path)

        // Picking the folder itself works; the existing file is replaced.
        let folder = file.deletingLastPathComponent()
        try installer.install(.chrome, into: folder, proxy: proxy, home: home)
        #expect(installer.installedBrowsers == [.chrome])

        // A wrong folder is refused and nothing is written there.
        let elsewhere = home.appending(path: "Documents", directoryHint: .isDirectory)
        try FileManager.default.createDirectory(at: elsewhere, withIntermediateDirectories: true)
        #expect(throws: NativeMessagingError.wrongFolder) {
            try installer.install(.chrome, into: elsewhere, proxy: proxy, home: home)
        }
        #expect(throws: NativeMessagingError.wrongFolder) {
            try installer.install(.firefox, into: folder, proxy: proxy, home: home)
        }
        // A missing proxy is refused.
        #expect(throws: NativeMessagingError.noProxy) {
            try installer.install(.chrome, into: folder, proxy: home.appending(path: "none"), home: home)
        }
    }

    @Test func panelStartsAtTheNearestExistingFolder() throws {
        let home = try makeTemporaryDirectory()
        defer { try? FileManager.default.removeItem(at: home) }
        let support = home.appending(path: "Library/Application Support", directoryHint: .isDirectory)
        try FileManager.default.createDirectory(at: support, withIntermediateDirectories: true)
        #expect(
            NativeMessagingInstaller.panelStart(for: .chrome, home: home).standardizedFileURL.path
                == support.standardizedFileURL.path)
        let hosts = NativeMessagingInstaller.nativeMessagingFolder(for: .chrome, home: home)
        try FileManager.default.createDirectory(at: hosts, withIntermediateDirectories: true)
        #expect(
            NativeMessagingInstaller.panelStart(for: .chrome, home: home).standardizedFileURL.path
                == hosts.standardizedFileURL.path)
    }
#endif
