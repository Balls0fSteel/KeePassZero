// Saving a login from the iPhone's AutoFill (D43): the system hands over what was typed on a
// page or in an app; it becomes a new entry or the new password of the entry that has the
// same user name there. The file is written like every other save (`AutoFillSaver`).

import AuthenticationServices
import Foundation
import KPZCore
import KPZPlatform

/// A login the system asks to save. Holds a secret; prints redacted.
public struct PasswordSaveRequest: Sendable, Equatable, CustomStringConvertible,
    CustomDebugStringConvertible
{
    /// The site; nil for an app that names none.
    public var site: AutoFillService?
    /// The app's or site's name for people, when the system knows one.
    public var name: String?
    public var userName: String
    public var password: String

    public init(site: AutoFillService?, name: String? = nil, userName: String, password: String) {
        self.site = site
        self.name = name
        self.userName = userName
        self.password = password
    }

    public var description: String { "PasswordSaveRequest(redacted)" }
    public var debugDescription: String { description }

    private var address: URL? { site?.matchURL.flatMap(URL.init(string:)) }

    /// What the new entry is called: the name, else the host.
    public var title: String {
        if let name, !name.isEmpty { return name }
        return address?.host() ?? site?.identifier ?? ""
    }

    /// What makes the entry match next time: scheme and host, never the page's path, which
    /// can carry a token. Empty for an app without a site.
    var url: String {
        guard let site else { return "" }
        guard let address, let host = address.host(), let scheme = address.scheme else {
            return site.identifier
        }
        let port = address.port.map { ":\($0)" } ?? ""
        return "\(scheme)://\(host)\(port)"
    }

    /// The fields of a new entry.
    var newEntry: [EntryEdit] {
        [
            .setField(name: "Title", value: title, protect: nil),
            .setField(name: "UserName", value: userName, protect: nil),
            .setField(name: "Password", value: password, protect: true),
            .setField(name: "URL", value: url, protect: nil),
        ]
    }

    /// The old password goes to the entry's history.
    var update: [EntryEdit] { [.setField(name: "Password", value: password, protect: true)] }
}

/// The identity of a login just saved, for the system's identity store (opt-in). No secret.
public struct PasswordIdentityRecord: Sendable, Equatable {
    public var record: CredentialRecordID
    public var site: AutoFillService
    public var userName: String
}

#if os(iOS)
extension PasswordSaveRequest {
    @available(iOS 26.2, *)
    public init(_ request: ASSavePasswordRequest) {
        let service = request.serviceIdentifier
        self.init(
            site: service.type == .app
                ? nil : AutoFillService(identifier: service.identifier, isURL: service.type == .URL),
            name: request.title ?? (service.type == .app ? service.displayName : nil),
            userName: request.credential.user, password: request.credential.password)
    }
}
#endif
