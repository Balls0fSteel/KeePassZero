// What is kept on the device: who is signed in (keychain) and the last version seen of each
// file, still encrypted as it came.

import CryptoKit
import Foundation
import KPZPlatform
import Security

/// Someone signed in, and the token that keeps it so.
struct KeptAccount: Codable, Sendable, Equatable {
    var account: CloudAccount
    var refresh: String
    /// See `Person.root`.
    var root: String?
}

protocol AccountStore: Sendable {
    func load() throws -> [KeptAccount]
    func save(_ accounts: [KeptAccount]) throws
}

/// One keychain item, on this device only and outside every backup that moves to another. The
/// app and its AutoFill extension share it through their first keychain access group.
struct KeychainAccountStore: AccountStore {
    var name = "accounts"

    private var query: [String: Any] {
        [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: "KeePassZero.CloudAccounts.v1",
            kSecAttrAccount as String: name,
            kSecAttrSynchronizable as String: false,
        ]
    }

    func load() throws -> [KeptAccount] {
        var request = query
        request[kSecReturnData as String] = true
        request[kSecMatchLimit as String] = kSecMatchLimitOne
        var item: CFTypeRef?
        let status = SecItemCopyMatching(request as CFDictionary, &item)
        if status == errSecItemNotFound { return [] }
        // Not "nobody": saving on top of that would sign everyone out.
        guard status == errSecSuccess, let data = item as? Data else { throw CloudProblem.unexpected }
        return (try? JSONDecoder().decode([KeptAccount].self, from: data)) ?? []
    }

    func save(_ accounts: [KeptAccount]) throws {
        guard !accounts.isEmpty else {
            let status = SecItemDelete(query as CFDictionary)
            guard status == errSecSuccess || status == errSecItemNotFound else {
                throw CloudProblem.unexpected
            }
            return
        }
        let attributes: [String: Any] = [
            kSecValueData as String: try JSONEncoder().encode(accounts),
            kSecAttrAccessible as String: kSecAttrAccessibleWhenUnlockedThisDeviceOnly,
        ]
        var status = SecItemUpdate(query as CFDictionary, attributes as CFDictionary)
        if status == errSecItemNotFound {
            status = SecItemAdd(
                query.merging(attributes) { _, new in new } as CFDictionary, nil)
        }
        guard status == errSecSuccess else { throw CloudProblem.unexpected }
    }
}

/// One file per address, named by its digest: a line of JSON, then the bytes.
struct FileCache: Sendable {
    let folder: URL

    struct Seen: Sendable {
        var tag: String
        var data: Data
        var digest: Data { Data(SHA256.hash(data: data)) }
    }

    private struct About: Codable {
        var tag: String
        var digest: Data
    }

    private static func name(_ address: URL) -> String {
        hex(SHA256.hash(data: Data(address.absoluteString.utf8)))
    }

    private func file(_ address: URL) -> URL { folder.appending(path: Self.name(address)) }

    /// Nil also for a damaged copy.
    func load(_ address: URL) -> Seen? {
        guard let whole = try? Data(contentsOf: file(address)),
            let end = whole.firstIndex(of: UInt8(ascii: "\n")),
            let about = try? JSONDecoder().decode(About.self, from: whole[..<end])
        else { return nil }
        let seen = Seen(tag: about.tag, data: Data(whole[(end + 1)...]))
        return seen.digest == about.digest ? seen : nil
    }

    func save(_ seen: Seen, for address: URL) throws {
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        var folder = folder
        var values = URLResourceValues()
        values.isExcludedFromBackup = true
        try? folder.setResourceValues(values)
        var whole = try JSONEncoder().encode(About(tag: seen.tag, digest: seen.digest))
        whole.append(UInt8(ascii: "\n"))
        whole.append(seen.data)
        try whole.write(to: file(address), options: .atomic)
    }

    func remove(_ address: URL) { try? FileManager.default.removeItem(at: file(address)) }

    /// Removes every copy but those of `addresses`.
    func keepOnly(_ addresses: [URL]) {
        let kept = Set(addresses.map(Self.name))
        let names = (try? FileManager.default.contentsOfDirectory(atPath: folder.path)) ?? []
        for name in names where !kept.contains(name) {
            try? FileManager.default.removeItem(at: folder.appending(path: name))
        }
    }
}
