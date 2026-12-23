// The seam to a cloud service an app reaches itself (D39). Only the types are here: the
// network code is in the KPZCloud package, which the iPhone app and its extension link and
// the Mac app does not.

import Foundation

/// What went wrong at a cloud service. No names, addresses or values (hard rule 4).
public enum CloudProblem: Error, Sendable, Hashable, CaseIterable {
    /// No connection, or the service is in trouble.
    case offline
    /// The account is not signed in here, or the service wants a new sign-in.
    case signIn
    /// The file is gone, or in the service's trash.
    case fileMissing
    /// The account may read the file but not change it.
    case readOnly
    /// The account may not use the file at all.
    case noAccess
    /// The account's storage is full.
    case noSpace
    case tooLarge
    /// The upload ended, but the service describes a file with other content.
    case notKept
    case unexpected
}

/// Where the bytes of the last read came from.
public enum CloudFileState: Sendable, Equatable {
    case fresh
    /// The last version seen on this device: there was no connection.
    case offline
    /// The last version seen on this device: the service wants a new sign-in.
    case signIn
}

/// Reads and saves databases at cloud services, by `CloudAddress`.
public protocol CloudFiles: Sendable {
    /// The newest version. Without a connection, or when the service wants a new sign-in,
    /// the last version seen: the way back into the account may be in this very database.
    func read(_ url: URL) async throws -> FileSnapshot

    /// Replaces the version `expected`, and no other: throws `PlatformError.fileChanged` with
    /// the newer file otherwise. Verifies and backs up first, and returns once the service
    /// describes exactly `data`. Throws a `CloudProblem` when the service cannot take it.
    func save(
        _ data: Data, to url: URL, expected: FileIdentity,
        verify: @escaping @Sendable (Data) async throws -> Void, backups: BackupPolicy?
    ) async throws -> FileIdentity

    /// Of the last `read` or `save`.
    func state(of url: URL) -> CloudFileState
}

/// `kpz-cloud://<service>/<account>/<file>`: names a file at a service wherever the app
/// otherwise keeps a file URL. Not secret, but it names an account: never logged.
public enum CloudAddress {
    public static let scheme = "kpz-cloud"

    public static func make(service: String, account: String, file: String) -> URL? {
        URL(string: "\(scheme)://\(service)/\(encoded(account))/\(encoded(file))")
    }

    public static func parts(_ url: URL) -> (service: String, account: String, file: String)? {
        guard isCloud(url),
            let parts = URLComponents(url: url, resolvingAgainstBaseURL: false),
            let service = parts.host, !service.isEmpty
        else { return nil }
        let path = parts.percentEncodedPath.split(separator: "/").compactMap {
            String($0).removingPercentEncoding
        }
        guard path.count == 2 else { return nil }
        return (service, path[0], path[1])
    }

    public static func isCloud(_ url: URL) -> Bool { url.scheme == scheme }

    /// What is kept in place of a bookmark: the address itself.
    public static func bookmark(for url: URL) -> Data? {
        isCloud(url) ? Data(url.absoluteString.utf8) : nil
    }

    /// The address in `bookmark`; nil for a bookmark of the system.
    public static func url(fromBookmark bookmark: Data) -> URL? {
        guard bookmark.starts(with: Data("\(scheme)://".utf8)),
            let text = String(data: bookmark, encoding: .utf8), let url = URL(string: text),
            parts(url) != nil
        else { return nil }
        return url
    }

    /// Everything but plain letters, digits and `-._~` as `%XX`.
    public static func encoded(_ text: String) -> String {
        text.addingPercentEncoding(withAllowedCharacters: plain) ?? ""
    }

    private static let plain = CharacterSet(
        charactersIn: "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-._~")
}
