// Native-messaging host manifests for the browser proxy (M8, D16). A browser finds the host
// by a JSON manifest in a per-browser folder of the user's Library. A sandboxed app cannot
// write there on its own: the user picks the folder once in an open panel (done by the UI),
// the app keeps a security-scoped bookmark and writes the manifest, which points at the proxy
// inside the app bundle. This file holds the parts that need no window: the manifest JSON,
// the folders, and writing with a bookmark.

#if os(macOS)
    import Darwin
    import Foundation

    /// A browser whose native-messaging folder the app can install into.
    public enum NativeMessagingBrowser: String, CaseIterable, Identifiable, Sendable {
        case chrome, chromium, edge, brave, vivaldi, firefox

        public var id: String { rawValue }

        public var title: String {
            switch self {
            case .chrome: "Google Chrome"
            case .chromium: "Chromium"
            case .edge: "Microsoft Edge"
            case .brave: "Brave"
            case .vivaldi: "Vivaldi"
            case .firefox: "Firefox"
            }
        }

        /// Firefox lists extension ids (`allowed_extensions`); the others list origins.
        public var isFirefox: Bool { self == .firefox }

        /// The browser's folder under `~/Library/Application Support`, without the
        /// `NativeMessagingHosts` part.
        public var supportFolder: [String] {
            switch self {
            case .chrome: ["Google", "Chrome"]
            case .chromium: ["Chromium"]
            case .edge: ["Microsoft Edge"]
            case .brave: ["BraveSoftware", "Brave-Browser"]
            case .vivaldi: ["Vivaldi"]
            case .firefox: ["Mozilla"]
            }
        }
    }

    /// What goes into a manifest, and its JSON.
    public enum NativeMessagingManifest {
        /// The host name the KeePassXC-Browser extension connects to. The unmodified
        /// extension has it built in, so the manifest must carry exactly this name.
        /// TODO-verify against the protocol document at the hand check.
        public static let hostName = "org.keepassxc.keepassxc_browser"
        public static let fileName = hostName + ".json"
        public static let folderName = "NativeMessagingHosts"

        /// False until the extension ids below and the host name are checked against the real
        /// extension at the hand check (docs/work/m8-browser.md). While false, the Browser
        /// settings say so next to the install buttons. Set it to true only after that check.
        public static let extensionIDsVerified = false

        /// Origins of the KeePassXC-Browser extension in Chrome-family browsers (Chrome Web
        /// Store ids). TODO-verify: from memory of the extension's store listings, not from
        /// the protocol document; check them at the hand check.
        public static let chromeOrigins = [
            "chrome-extension://oboonakemofpalcgghocfoadofidjkkk/",
            "chrome-extension://pdffhmdngciaglkoonimfcmckehcpafo/",
        ]
        /// The extension's id in Firefox. TODO-verify, as above.
        public static let firefoxExtensions = ["keepassxc-browser@keepassxc.org"] // public extension ID; privacy-check: allow

        /// The manifest for `browser`, pointing at the proxy executable at `proxyPath`
        /// (an absolute path inside the app bundle).
        public static func json(for browser: NativeMessagingBrowser, proxyPath: String) throws -> Data {
            var object: [String: Any] = [
                "name": hostName,
                "description": "KeePassZero browser support",
                "path": proxyPath,
                "type": "stdio",
            ]
            if browser.isFirefox {
                object["allowed_extensions"] = firefoxExtensions
            } else {
                object["allowed_origins"] = chromeOrigins
            }
            return try JSONSerialization.data(
                withJSONObject: object,
                options: [.prettyPrinted, .sortedKeys, .withoutEscapingSlashes])
        }
    }

    /// Why a manifest could not be installed.
    public enum NativeMessagingError: Error, Equatable, Sendable {
        /// The chosen folder is not the browser's native-messaging folder (or its parent).
        case wrongFolder
        /// The proxy is missing from the app bundle.
        case noProxy
        /// The folder could not be opened or written.
        case writeFailed
    }

    /// Writes manifests into folders the user chose, remembering them with bookmarks.
    public struct NativeMessagingInstaller: @unchecked Sendable {
        private let defaults: UserDefaults
        private let bookmarks: BookmarkStore
        static let bookmarksKey = "browserManifestFolders"

        public init(defaults: UserDefaults, bookmarks: BookmarkStore = BookmarkStore()) {
            self.defaults = defaults
            self.bookmarks = bookmarks
        }

        /// The user's real home folder (a sandboxed process's own home is its container).
        public static func realHome() -> URL {
            if let entry = getpwuid(getuid()), let dir = entry.pointee.pw_dir {
                return URL(fileURLWithPath: String(cString: dir), isDirectory: true)
            }
            return FileManager.default.homeDirectoryForCurrentUser
        }

        /// The folder the browser reads manifests from.
        public static func nativeMessagingFolder(
            for browser: NativeMessagingBrowser, home: URL = realHome()
        ) -> URL {
            var url = home.appending(path: "Library", directoryHint: .isDirectory)
                .appending(path: "Application Support", directoryHint: .isDirectory)
            for part in browser.supportFolder { url.append(path: part, directoryHint: .isDirectory) }
            return url.appending(path: NativeMessagingManifest.folderName, directoryHint: .isDirectory)
        }

        /// Where the open panel should start: the native-messaging folder if it exists,
        /// else its parent, else Application Support.
        public static func panelStart(
            for browser: NativeMessagingBrowser, home: URL = realHome(),
            fileManager: FileManager = .default
        ) -> URL {
            var url = nativeMessagingFolder(for: browser, home: home)
            while url.pathComponents.count > home.pathComponents.count + 2 {
                if fileManager.fileExists(atPath: url.path) { return url }
                url.deleteLastPathComponent()
            }
            return url
        }

        /// The folder to write into, given what the user picked: the native-messaging folder
        /// itself, or its parent (the subfolder is made then). Anything else is refused.
        static func target(
            for browser: NativeMessagingBrowser, picked: URL, home: URL
        ) throws -> URL {
            let expected = Self.nativeMessagingFolder(for: browser, home: home).standardizedFileURL
            let picked = picked.standardizedFileURL
            if picked.path == expected.path { return picked }
            if picked.path == expected.deletingLastPathComponent().path { return expected }
            throw NativeMessagingError.wrongFolder
        }

        /// Writes the manifest for `browser` into `picked` (the folder from the open panel,
        /// which carries the sandbox access) pointing at `proxy`, and remembers the folder.
        /// Returns the manifest file. Replaces a manifest of the same name; another app's
        /// (KeePassXC uses the same host name) is replaced too, so the caller says so first.
        @discardableResult
        public func install(
            _ browser: NativeMessagingBrowser, into picked: URL, proxy: URL,
            home: URL = NativeMessagingInstaller.realHome(), fileManager: FileManager = .default
        ) throws -> URL {
            guard fileManager.isExecutableFile(atPath: proxy.path) else {
                throw NativeMessagingError.noProxy
            }
            let folder = try Self.target(for: browser, picked: picked, home: home)
            let json = try NativeMessagingManifest.json(for: browser, proxyPath: proxy.path)
            let opened = picked.startAccessingSecurityScopedResource()
            defer { if opened { picked.stopAccessingSecurityScopedResource() } }
            let file = folder.appending(path: NativeMessagingManifest.fileName)
            do {
                try fileManager.createDirectory(at: folder, withIntermediateDirectories: true)
                try json.write(to: file, options: .atomic)
            } catch {
                throw NativeMessagingError.writeFailed
            }
            if let bookmark = try? bookmarks.makeBookmark(for: picked, readWrite: true) {
                var stored = defaults.dictionary(forKey: Self.bookmarksKey) ?? [:]
                stored[browser.id] = bookmark
                defaults.set(stored, forKey: Self.bookmarksKey)
            }
            return file
        }

        /// Browsers a manifest was installed for (a folder is remembered).
        public var installedBrowsers: [NativeMessagingBrowser] {
            let stored = defaults.dictionary(forKey: Self.bookmarksKey) ?? [:]
            return NativeMessagingBrowser.allCases.filter { stored[$0.id] != nil }
        }

        /// Writes the manifests again through the remembered folders (the app moved, or
        /// the proxy changed). Returns the browsers that were updated.
        @discardableResult
        public func refreshAll(proxy: URL, home: URL = NativeMessagingInstaller.realHome()) -> [NativeMessagingBrowser] {
            let stored = defaults.dictionary(forKey: Self.bookmarksKey) ?? [:]
            var done: [NativeMessagingBrowser] = []
            for browser in NativeMessagingBrowser.allCases {
                guard let data = stored[browser.id] as? Data,
                    let resolved = try? bookmarks.resolve(data),
                    (try? install(browser, into: resolved.url, proxy: proxy, home: home)) != nil
                else { continue }
                done.append(browser)
            }
            return done
        }

        /// Forgets the remembered folder of `browser` (the manifest file stays; the user may
        /// delete it).
        public func forget(_ browser: NativeMessagingBrowser) {
            var stored = defaults.dictionary(forKey: Self.bookmarksKey) ?? [:]
            stored[browser.id] = nil
            defaults.set(stored, forKey: Self.bookmarksKey)
        }
    }
#endif
