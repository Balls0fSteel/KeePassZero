// The app-group container the app and its AutoFill extension share (ARCHITECTURE.md, App
// group; M6). It holds the recent list (with the bookmarks the extension can resolve), the
// quick-unlock registry and the other settings, never secrets. A build without a team (ad
// hoc) has no app group: everything then stays in the app's standard defaults and the
// extension has nothing to read.

import Foundation

#if os(macOS)
    import Security
#endif

/// Where the shared settings live: the app group's defaults, or the standard defaults when
/// this process has no app group.
public struct SharedContainer: @unchecked Sendable {
    /// The app group in use; nil when there is none (ad-hoc build, tests).
    public let groupIdentifier: String?
    /// The defaults to keep `AppSettings` and `RecentDatabases` in.
    public let defaults: UserDefaults
    /// The group container's folder; nil when not shared.
    public let directory: URL?

    /// True when another process of the app (the extension) reads the same defaults.
    public var isShared: Bool { groupIdentifier != nil }

    /// Marks, in the shared defaults, that the app's older standard defaults were copied in.
    public static let migratedKey = "sharedContainer.migrated"

    /// The entitlement that names the app groups.
    static let appGroupsEntitlement = "com.apple.security.application-groups"

    /// Info.plist key with the group, for platforms whose entitlements cannot be read at
    /// run time (iOS later).
    static let infoPlistKey = "KPZAppGroup"

    /// The defaults keys that move to the shared container: every setting and the recent
    /// list. The open tabs stay with the app (`AppController`).
    public static var sharedKeys: [String] {
        AppSettings.Key.allCases.map(\.rawValue) + [
            RecentDatabases.defaultKey, RecentDatabases.defaultKey + ".enabled",
        ]
    }

    public init(groupIdentifier: String?, defaults: UserDefaults, directory: URL? = nil) {
        self.groupIdentifier = groupIdentifier
        self.defaults = defaults
        self.directory = directory
    }

    /// The container this process can use. The group comes from the process's own
    /// entitlements, so an ad-hoc build (no group entitlement) never touches a group
    /// container (macOS would ask the user for access to one it is not entitled to).
    public static func current() -> SharedContainer {
        guard let group = entitledAppGroup(), let defaults = UserDefaults(suiteName: group),
            let directory = FileManager.default.containerURL(
                forSecurityApplicationGroupIdentifier: group)
        else { return SharedContainer(groupIdentifier: nil, defaults: .standard) }
        return SharedContainer(groupIdentifier: group, defaults: defaults, directory: directory)
    }

    /// The first app group this process is entitled to, or nil.
    public static func entitledAppGroup() -> String? {
        #if os(macOS)
            guard let task = SecTaskCreateFromSelf(nil),
                let value = SecTaskCopyValueForEntitlement(
                    task, appGroupsEntitlement as CFString, nil),
                let groups = value as? [String]
            else { return nil }
            return groups.first { !$0.isEmpty }
        #else
            let value = Bundle.main.object(forInfoDictionaryKey: infoPlistKey) as? String
            return value?.isEmpty == false ? value : nil
        #endif
    }

    /// Copies the shared keys from the app's older store `old` into this container, once
    /// (first launch of a build with the app group). A key already set here is kept. The
    /// old values stay where they were, so a later ad-hoc build still finds its settings.
    /// Returns how many keys were copied; 0 when not shared or already done.
    @discardableResult
    public func migrate(from old: UserDefaults, keys: [String] = SharedContainer.sharedKeys)
        -> Int
    {
        guard isShared, old !== defaults, !defaults.bool(forKey: Self.migratedKey) else {
            return 0
        }
        var copied = 0
        for key in keys where defaults.object(forKey: key) == nil {
            guard let value = old.object(forKey: key) else { continue }
            defaults.set(value, forKey: key)
            copied += 1
        }
        defaults.set(true, forKey: Self.migratedKey)
        return copied
    }

    /// The file the shared document-scoped bookmarks are relative to
    /// (`BookmarkStore.makeSharedBookmark`): a small placeholder in the group container,
    /// created on first use. Any process that can read it (the app and the extension) can
    /// resolve them. Nil when not shared or the file cannot be made.
    public func bookmarkOwnerFile() -> URL? {
        guard let directory else { return nil }
        let folder = directory.appending(path: "Bookmarks", directoryHint: .isDirectory)
        let file = folder.appending(path: "owner.kpzanchor")
        if FileManager.default.fileExists(atPath: file.path) { return file }
        do {
            try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
            try Data("KeePassZero bookmark anchor\n".utf8).write(to: file, options: .withoutOverwriting)
        } catch {
            guard FileManager.default.fileExists(atPath: file.path) else { return nil }
        }
        return file
    }
}
