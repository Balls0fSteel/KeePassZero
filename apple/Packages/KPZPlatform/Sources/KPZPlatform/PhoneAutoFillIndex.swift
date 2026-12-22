#if os(iOS)
import Foundation
import Security

/// The app is the only writer. The provider reads a fresh, memory-only snapshot
/// for every request. Both targets have the same first keychain access group.
public struct PhoneAutoFillIndex: Sendable {
    private let account: String
    public init(account: String = "current") { self.account = account }

    private var query: [String: Any] {
        [kSecClass as String: kSecClassGenericPassword,
         kSecAttrService as String: "KeePassZero.PhoneAutoFillIndex.v1",
         kSecAttrAccount as String: account,
         kSecAttrSynchronizable as String: false]
    }

    /// Keep extension bookmarks and the expiry registry only. No database
    /// contents, identity cache, credentials or app-private bookmarks.
    @discardableResult
    @MainActor public func publish(_ recents: RecentDatabases, settings: AppSettings) -> Bool {
        let items = recents.items.filter { $0.shared != nil }.map { item in
            RecentDatabase(id: item.id, displayName: item.displayName, bookmark: Data(),
                           lastOpened: item.lastOpened, shared: item.shared, sharedKeyFile: item.sharedKeyFile)
        }
        let enabled = recents.isEnabled && settings.recentListEnabled
        if enabled && items.isEmpty { return clear() }
        var dates: [String: Double] = [:]
        for item in items where enabled {
            dates[item.id.uuidString] = settings.quickUnlockRecords[item.id]
        }
        let snapshot = Snapshot(items: enabled ? items : [], enabled: enabled,
                                days: settings.quickUnlockDays, dates: dates,
                                identities: settings.identityStoreEnabled)
        guard let data = try? PropertyListEncoder().encode(snapshot) else { clear(); return false }
        let attributes: [String: Any] = [
            kSecValueData as String: data,
            kSecAttrAccessible as String: kSecAttrAccessibleWhenUnlockedThisDeviceOnly
        ]
        var status = SecItemUpdate(query as CFDictionary, attributes as CFDictionary)
        if status == errSecItemNotFound {
            status = SecItemAdd(query.merging(attributes) { _, value in value } as CFDictionary, nil)
        }
        if status != errSecSuccess { clear() }
        return status == errSecSuccess
    }

    @discardableResult
    public func clear() -> Bool {
        let status = SecItemDelete(query as CFDictionary)
        return status == errSecSuccess || status == errSecItemNotFound
    }

    public struct Snapshot: Codable {
        public let items: [RecentDatabase]
        public let enabled: Bool
        public let days: Int
        public let dates: [String: Double]
        /// "Suggest matching logins" is on. Nil in an index an older version wrote.
        public var identities: Bool?
    }

    /// Whether the extension may tell the system about a passkey it just saved.
    public nonisolated static func identitiesAllowed() -> Bool {
        let index = PhoneAutoFillIndex().read()
        return index.enabled && index.identities == true
    }

    public func read() -> Snapshot {
        var request = query
        request[kSecReturnData as String] = true
        request[kSecMatchLimit as String] = kSecMatchLimitOne
        var item: CFTypeRef?
        guard SecItemCopyMatching(request as CFDictionary, &item) == errSecSuccess,
              let data = item as? Data,
              let record = try? PropertyListDecoder().decode(Snapshot.self, from: data)
        else { return Snapshot(items: [], enabled: true, days: 7, dates: [:]) }
        return record
    }
}
#endif
