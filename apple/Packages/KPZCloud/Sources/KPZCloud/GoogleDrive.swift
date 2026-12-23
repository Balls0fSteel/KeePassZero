// Google Drive, for one account. The app sees only the files the user chose for it on
// Google's page (on any device) and those it made, so there are no folders here.

import CryptoKit
import Foundation
import KPZPlatform

struct GoogleDrive: Service {
    let caller: Caller

    private static let origin = "https://www.googleapis.com"
    private static let files = "\(origin)/drive/v3"
    private static let old = "\(origin)/drive/v2"
    private static let uploads = "\(origin)/upload/drive/v2"
    private static let facts = "id,name,mimeType,size,modifiedTime,headRevisionId,sha256Checksum"
    private static let folder = "application/vnd.google-apps.folder"
    private static let bytes = "application/octet-stream"
    /// What one request may bring.
    private static let small = 5_000_000
    /// A multiple of 256 KiB, as the service demands.
    private static let part = 8 << 20
    private static let hurried: Set<String> = [
        "userRateLimitExceeded", "rateLimitExceeded", "sharingRateLimitExceeded",
    ]

    private struct Item: Decodable {
        var id: String
        var name: String?
        var mimeType: String?
        /// A number in quotes.
        var size: String?
        var modifiedTime: String?
        var headRevisionId: String?
        var sha256Checksum: String?
        var trashed: Bool?
    }

    func person() async throws -> Person {
        struct About: Decodable {
            struct User: Decodable {
                var permissionId: String
                var emailAddress: String?
                var displayName: String?
            }
            var user: User
        }
        let user = try await call(
            "GET", "\(Self.files)/about?fields=user(permissionId,emailAddress,displayName)"
        ).json(About.self).user
        let label = [user.emailAddress, user.displayName].compactMap { $0 }.first { !$0.isEmpty }
        return Person(id: user.permissionId, label: label ?? "Google Drive")
    }

    func list(_ folder: String?) async throws -> [CloudItem] {
        struct Page: Decodable {
            var files: [Item]
            var nextPageToken: String?
        }
        let first =
            "\(Self.files)/files?pageSize=1000&corpora=user&includeItemsFromAllDrives=true&supportsAllDrives=true"
            + "&q=" + encoded("trashed = false and mimeType != '\(Self.folder)'")
            + "&fields=" + encoded("nextPageToken,files(\(Self.facts))")
        var found: [CloudItem] = []
        var next: String?
        repeat {
            let page = try await call("GET", first + (next.map { "&pageToken=" + encoded($0) } ?? ""))
                .json(Page.self)
            found += page.files.map { file($0).item }
            next = page.nextPageToken
        } while next?.isEmpty == false && found.count < mostListed
        return unique(found)
    }

    func databases() async throws -> [CloudItem] { try await list(nil) }

    func about(_ id: String) async throws -> RemoteFile {
        let item = try await call("GET", "\(address(id))&fields=" + encoded("\(Self.facts),trashed"))
            .json(Item.self)
        // Still answers for weeks after the user deleted it, but nobody would look for a
        // change there.
        if item.trashed == true { throw CloudProblem.fileMissing }
        return file(item)
    }

    func fetch(_ id: String, limit: Int) async throws -> Data {
        try await call("GET", "\(address(id))&alt=media", limit: limit).body
    }

    /// Version 3 of the interface cannot name what an upload replaces. Version 2 can, with a
    /// tag that also changes with a new name or a new share: then we look again.
    func upload(_ id: String, _ data: Data, over tag: String) async throws -> RemoteFile? {
        struct Old: Decodable {
            struct Labels: Decodable { var trashed: Bool? }
            var etag: String
            var headRevisionId: String?
            var labels: Labels?
        }
        for _ in 0..<3 {
            let now = try await call(
                "GET", "\(Self.old)/files/\(encoded(id))?supportsAllDrives=true&fields="
                    + encoded("etag,headRevisionId,labels(trashed)")
            ).json(Old.self)
            if now.labels?.trashed == true || Self.version(now.headRevisionId) != tag {
                throw ChangedMeanwhile()
            }
            do {
                try await send(id, data, etag: now.etag)
                return nil
            } catch is ChangedMeanwhile {}
        }
        throw ChangedMeanwhile()
    }

    private func send(_ id: String, _ data: Data, etag: String) async throws {
        let to = "\(Self.uploads)/files/\(encoded(id))?supportsAllDrives=true&fields=id&uploadType="
        if data.count <= Self.small {
            _ = try await call(
                "PUT", to + "media", headers: ["If-Match": etag, "Content-Type": Self.bytes], body: data)
            return
        }
        let start = try await call(
            "PUT", to + "resumable",
            headers: [
                "If-Match": etag, "Content-Type": "application/json",
                "X-Upload-Content-Type": Self.bytes, "X-Upload-Content-Length": "\(data.count)",
            ], body: Data("{}".utf8))
        guard let session = start.headers["location"] else { throw CloudProblem.offline }
        guard session.hasPrefix("\(Self.origin)/") else { throw CloudProblem.unexpected }
        for part in parts(of: data, size: Self.part) {
            let last = part.upperBound - 1
            // No token: the address carries its own permission.
            let response = try await again(
                WebRequest(
                    method: "PUT", url: session,
                    headers: ["Content-Range": "bytes \(part.lowerBound)-\(last)/\(data.count)"],
                    body: data.subdata(in: part.shifted(to: data))))
            if response.code >= 400 { throw problem(response) }
            if part.upperBound < data.count,
                response.code != 308 || response.headers["range"]?.hasSuffix("-\(last)") != true
            {
                throw CloudProblem.offline
            }
        }
    }

    func signOut() async throws {
        let token = try await caller.token(false)
        _ = try await caller.web.send(
            WebRequest(
                method: "POST", url: "https://oauth2.googleapis.com/revoke",
                headers: ["Content-Type": "application/x-www-form-urlencoded"],
                body: Data(form([("token", token)]).utf8)))
    }

    func hash(_ data: Data) -> String { hex(SHA256.hash(data: data)) }

    private func address(_ id: String) -> String {
        "\(Self.files)/files/\(encoded(id))?supportsAllDrives=true"
    }

    /// Changes with the content only. A file that never had any has none.
    private static func version(_ revision: String?) -> String {
        revision.flatMap { $0.isEmpty ? nil : $0 } ?? "none"
    }

    private func file(_ item: Item) -> RemoteFile {
        RemoteFile(
            item: CloudItem(
                id: item.id, name: item.name ?? "", isFolder: item.mimeType == Self.folder,
                size: item.size.flatMap { Int($0) } ?? 0, changed: moment(item.modifiedTime),
                place: nil),
            tag: Self.version(item.headRevisionId), hash: item.sha256Checksum)
    }

    private func why(_ response: WebResponse) -> String {
        struct Answer: Decodable {
            struct Problem: Decodable {
                struct Reason: Decodable { var reason: String? }
                var errors: [Reason]?
            }
            var error: Problem
        }
        return (try? response.json(Answer.self))?.error.errors?.first?.reason ?? ""
    }

    func isBusy(_ response: WebResponse) -> Bool {
        isInTrouble(response) || (response.code == 403 && Self.hurried.contains(why(response)))
    }

    func problem(_ response: WebResponse) -> any Error {
        switch response.code {
        case 412: return ChangedMeanwhile()
        case 401: return CloudProblem.signIn
        case 403:
            switch why(response) {
            case let reason where Self.hurried.contains(reason): return CloudProblem.offline
            case "storageQuotaExceeded", "teamDriveFileLimitExceeded": return CloudProblem.noSpace
            case "insufficientFilePermissions", "fileNotModifiable", "cannotModifyContent",
                "contentRestricted":
                return CloudProblem.readOnly
            // The user did not agree to all that was asked for.
            case "insufficientPermissions": return CloudProblem.signIn
            default: return CloudProblem.noAccess
            }
        case 404: return CloudProblem.fileMissing
        case 413: return CloudProblem.tooLarge
        case 429, 500...: return CloudProblem.offline
        default: return CloudProblem.unexpected
        }
    }
}
