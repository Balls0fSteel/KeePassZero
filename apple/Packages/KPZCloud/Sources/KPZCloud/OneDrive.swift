// OneDrive through Microsoft Graph, for one account.

import Foundation
import KPZPlatform

struct OneDrive: Service {
    let caller: Caller
    /// The account's drive. The ID of an item in another one, shared with the user, is
    /// "drive/item".
    var own: String?

    private static let origin = "https://graph.microsoft.com/"
    private static let base = "\(origin)v1.0/me/drive"
    private static let listed =
        "$top=200&$select=id,name,size,folder,file,lastModifiedDateTime,parentReference,remoteItem"
    /// A multiple of 320 KiB, as the service demands, and below its 60 MiB.
    private static let part = 32 * 320 * 1024

    private struct Drive: Decodable {
        struct Owner: Decodable {
            var user: Name?
            var group: Name?
        }
        struct Name: Decodable {
            var email: String?
            var displayName: String?
        }
        var id: String
        var owner: Owner?
    }

    private struct Item: Decodable {
        struct Parent: Decodable {
            var driveId: String?
            var name: String?
        }
        struct File: Decodable {
            struct Hashes: Decodable { var quickXorHash: String? }
            var hashes: Hashes?
        }
        struct Folder: Decodable {}
        final class Boxed: Decodable, Sendable {
            let item: Item
            init(from decoder: any Decoder) throws { item = try Item(from: decoder) }
        }
        var id: String?
        var name: String?
        var size: Int?
        var folder: Folder?
        var file: File?
        var lastModifiedDateTime: String?
        var parentReference: Parent?
        var cTag: String?
        var eTag: String?
        var remoteItem: Boxed?
    }

    private struct Page: Decodable {
        var value: [Item]
        var next: String?
        enum CodingKeys: String, CodingKey {
            case value
            case next = "@odata.nextLink"
        }
    }

    /// The account goes by its drive.
    func person() async throws -> Person {
        let drive = try await call("GET", Self.base).json(Drive.self)
        let owner = drive.owner?.user ?? drive.owner?.group
        let label = [owner?.email, owner?.displayName].compactMap { $0 }.first { !$0.isEmpty }
        return Person(id: drive.id, label: label ?? "OneDrive")
    }

    func list(_ folder: String?) async throws -> [CloudItem] {
        try await pages((folder.map(address) ?? "\(Self.base)/root") + "/children?" + Self.listed)
    }

    func databases() async throws -> [CloudItem] {
        try await pages("\(Self.base)/root/search(q='kdbx')?" + Self.listed)
    }

    private func pages(_ first: String) async throws -> [CloudItem] {
        var next: String? = first
        var found: [CloudItem] = []
        while let url = next, found.count < mostListed {
            // The token goes only to the service itself.
            guard url.hasPrefix(Self.origin) else { throw CloudProblem.unexpected }
            let page = try await call("GET", url).json(Page.self)
            for item in page.value {
                let real = item.remoteItem?.item ?? item
                if real.folder != nil || real.file != nil { found.append(try read(item).item) }
            }
            next = page.next
        }
        return unique(found)
    }

    func about(_ id: String) async throws -> RemoteFile {
        try read(try await call("GET", address(id)).json(Item.self))
    }

    func fetch(_ id: String, limit: Int) async throws -> Data {
        var response = try await call("GET", address(id) + "/content", limit: limit)
        for _ in 0..<3 {
            guard (301...308).contains(response.code) else { break }
            guard let to = response.headers["location"] else { throw CloudProblem.offline }
            // The address carries its own permission: ours is not for that server.
            response = try await caller.web.send(WebRequest(method: "GET", url: to, limit: limit))
        }
        guard response.code == 200 else { throw problem(response) }
        return response.body
    }

    func hash(_ data: Data) -> String { quickXorHash(data).base64EncodedString() }

    func upload(_ id: String, _ data: Data, over tag: String) async throws -> RemoteFile? {
        struct Session: Decodable { var uploadUrl: String }
        let to = try await call(
            "POST", address(id) + "/createUploadSession",
            headers: ["If-Match": tag, "Content-Type": "application/json"],
            body: Data(#"{"item":{"@microsoft.graph.conflictBehavior":"replace"}}"#.utf8)
        ).json(Session.self).uploadUrl
        do {
            for part in parts(of: data, size: Self.part) {
                let range = "bytes \(part.lowerBound)-\(part.upperBound - 1)/\(data.count)"
                // No token: the address carries its own permission.
                let response = try await again(
                    WebRequest(
                        method: "PUT", url: to, headers: ["Content-Range": range],
                        body: data.subdata(in: part.shifted(to: data))))
                guard (200...202).contains(response.code) else { throw problem(response) }
            }
        } catch {
            // Also when this task was cancelled: an open session would hold the file.
            let web = caller.web
            Task { _ = try? await web.send(WebRequest(method: "DELETE", url: to)) }
            throw error
        }
        return nil
    }

    private func address(_ id: String) -> String {
        guard let slash = id.firstIndex(of: "/") else { return "\(Self.base)/items/\(encoded(id))" }
        let item = id[id.index(after: slash)...]
        return "\(Self.origin)v1.0/drives/\(encoded(String(id[..<slash])))/items/\(encoded(String(item)))"
    }

    private func read(_ item: Item) throws -> RemoteFile {
        // What others share is listed as a stand-in that names the real one in their drive.
        let real = item.remoteItem?.item ?? item
        func text(_ key: KeyPath<Item, String?>) -> String? {
            [real[keyPath: key], item[keyPath: key]].compactMap { $0 }.first { !$0.isEmpty }
        }
        guard let id = text(\.id), let name = item.name ?? real.name else { throw CloudProblem.unexpected }
        let drive = real.parentReference?.driveId ?? item.parentReference?.driveId
        let isOwn = drive == nil || own.map { $0.lowercased() == drive?.lowercased() } ?? false
        return RemoteFile(
            item: CloudItem(
                id: isOwn ? id : "\(drive ?? "")/\(id)", name: name, isFolder: real.folder != nil,
                size: real.size ?? item.size ?? 0, changed: moment(text(\.lastModifiedDateTime)),
                place: real.parentReference?.name ?? item.parentReference?.name),
            tag: text(\.cTag) ?? text(\.eTag) ?? "", hash: real.file?.hashes?.quickXorHash)
    }

    func problem(_ response: WebResponse) -> any Error {
        switch response.code {
        case 412: ChangedMeanwhile()
        case 401: CloudProblem.signIn
        case 403, 423: CloudProblem.readOnly
        case 404, 410: CloudProblem.fileMissing
        case 413: CloudProblem.tooLarge
        case 507: CloudProblem.noSpace
        case 429, 500...: CloudProblem.offline
        default: CloudProblem.unexpected
        }
    }
}
