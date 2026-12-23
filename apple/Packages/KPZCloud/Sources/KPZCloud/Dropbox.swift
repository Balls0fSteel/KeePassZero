// Dropbox, for one account. The ID of an item stays the same when it is moved or renamed.

import Foundation
import KPZPlatform

struct Dropbox: Service {
    let caller: Caller
    /// The space of a team, which its members otherwise do not see.
    var root: String?

    /// Below the 150 MiB of one request, and small enough to send again.
    private static let part = 32 << 20

    private struct Item: Decodable {
        var tag: String?
        var id: String?
        var name: String?
        var size: Int?
        var server_modified: String?
        var path_display: String?
        var rev: String?
        var content_hash: String?
        enum CodingKeys: String, CodingKey {
            case tag = ".tag"
            case id, name, size, server_modified, path_display, rev, content_hash
        }
    }

    func person() async throws -> Person {
        struct Account: Decodable {
            struct Name: Decodable { var display_name: String? }
            struct Spaces: Decodable {
                var root_namespace_id: String?
                var home_namespace_id: String?
            }
            var account_id: String
            var email: String?
            var name: Name?
            var root_info: Spaces?
        }
        let account = try await ask("users/get_current_account", nil).json(Account.self)
        let label = [account.email, account.name?.display_name].compactMap { $0 }.first { !$0.isEmpty }
        let top = account.root_info?.root_namespace_id
        return Person(
            id: account.account_id, label: label ?? "Dropbox",
            root: top == account.root_info?.home_namespace_id ? nil : top)
    }

    func list(_ folder: String?) async throws -> [CloudItem] {
        struct Page: Decodable {
            var entries: [Item]
            var cursor: String?
            var has_more: Bool?
        }
        return try await pages(
            "files/list_folder", more: "files/list_folder/continue",
            ["path": folder ?? "", "limit": 2_000], Page.self
        ) { ($0.entries, $0.has_more == true ? $0.cursor : nil) }
    }

    func databases() async throws -> [CloudItem] {
        struct Page: Decodable {
            struct Match: Decodable {
                struct Outer: Decodable { var metadata: Item? }
                var metadata: Outer?
            }
            var matches: [Match]
            var cursor: String?
            var has_more: Bool?
        }
        let options: [String: Any] = [
            "filename_only": true, "max_results": 1_000, "file_extensions": ["kdbx"],
        ]
        return try await pages(
            "files/search_v2", more: "files/search/continue_v2",
            ["query": "kdbx", "options": options], Page.self
        ) { ($0.matches.compactMap { $0.metadata?.metadata }, $0.has_more == true ? $0.cursor : nil) }
    }

    private func pages<Page: Decodable>(
        _ path: String, more: String, _ first: [String: Any], _ type: Page.Type,
        _ read: (Page) -> (items: [Item], cursor: String?)
    ) async throws -> [CloudItem] {
        var found: [CloudItem] = []
        var page = read(try await ask(path, first).json(type))
        while true {
            for item in page.items where item.tag == "file" || item.tag == "folder" {
                found.append(try file(item).item)
            }
            guard let cursor = page.cursor, found.count < mostListed else { break }
            page = read(try await ask(more, ["cursor": cursor]).json(type))
        }
        return unique(found)
    }

    func about(_ id: String) async throws -> RemoteFile {
        try file(try await ask("files/get_metadata", ["path": id]).json(Item.self))
    }

    func fetch(_ id: String, limit: Int) async throws -> Data {
        try await content("files/download", ["path": id], Data(), limit: limit).body
    }

    func upload(_ id: String, _ data: Data, over tag: String) async throws -> RemoteFile? {
        // Strict: also a deleted file, or one with the same bytes, counts as another version.
        var commit: [String: Any] = [
            "path": id, "mode": [".tag": "update", "update": tag], "autorename": false,
            "strict_conflict": true, "mute": true,
        ]
        let all = parts(of: data, size: Self.part)
        guard all.count > 1 else {
            commit["content_hash"] = hash(data)
            return try file(try await content("files/upload", commit, data).json(Item.self))
        }
        struct Session: Decodable { var session_id: String }
        var session = ""
        for (index, part) in all.enumerated() {
            let bytes = data.subdata(in: part.shifted(to: data))
            let cursor: [String: Any] = ["session_id": session, "offset": part.lowerBound]
            if index == 0 {
                session = try await content("files/upload_session/start", ["close": false], bytes)
                    .json(Session.self).session_id
            } else if index < all.count - 1 {
                _ = try await content(
                    "files/upload_session/append_v2", ["cursor": cursor, "close": false], bytes)
            } else {
                return try file(
                    try await content(
                        "files/upload_session/finish", ["cursor": cursor, "commit": commit], bytes
                    ).json(Item.self))
            }
        }
        return nil
    }

    func signOut() async throws { _ = try await ask("auth/token/revoke", nil) }

    func hash(_ data: Data) -> String { dropboxHash(data) }

    private func file(_ item: Item) throws -> RemoteFile {
        guard let id = item.id else { throw CloudProblem.unexpected }
        let place = item.path_display?.split(separator: "/").dropLast().last.map(String.init)
        return RemoteFile(
            item: CloudItem(
                id: id, name: item.name ?? "", isFolder: item.tag == "folder", size: item.size ?? 0,
                changed: moment(item.server_modified), place: place),
            tag: item.rev ?? "", hash: item.content_hash)
    }

    private func ask(_ path: String, _ argument: [String: Any]?) async throws -> WebResponse {
        var headers = space
        headers["Content-Type"] = "application/json"
        return try await call(
            "POST", "https://api.dropboxapi.com/2/\(path)", headers: headers,
            body: Data((argument.map(Self.ascii) ?? "null").utf8))
    }

    private func content(
        _ path: String, _ argument: [String: Any], _ body: Data, limit: Int = 4 << 20
    ) async throws -> WebResponse {
        var headers = space
        headers["Dropbox-API-Arg"] = Self.ascii(argument)
        headers["Content-Type"] = "application/octet-stream"
        return try await call(
            "POST", "https://content.dropboxapi.com/2/\(path)", headers: headers, body: body,
            limit: limit)
    }

    private var space: [String: String] {
        root.map { ["Dropbox-API-Path-Root": Self.ascii([".tag": "root", "root": $0])] } ?? [:]
    }

    /// JSON in plain letters only, as a header holds no others.
    static func ascii(_ json: [String: Any]) -> String {
        guard let data = try? JSONSerialization.data(withJSONObject: json, options: [.sortedKeys]),
            let text = String(data: data, encoding: .utf8)
        else { return "{}" }
        return text.utf16.map { unit in
            unit < 0x7f ? String(UnicodeScalar(UInt8(unit))) : String(format: "\\u%04x", unit)
        }.joined()
    }

    /// What went wrong, from the general to the special: "path/conflict/file/...".
    private func why(_ response: WebResponse) -> [Substring] {
        struct Answer: Decodable { var error_summary: String }
        return (try? response.json(Answer.self))?.error_summary.split(separator: "/") ?? []
    }

    func isBusy(_ response: WebResponse) -> Bool {
        isInTrouble(response)
            || (response.code == 409 && why(response).contains("too_many_write_operations"))
    }

    func problem(_ response: WebResponse) -> any Error {
        switch response.code {
        // 422: the team's space moved, and a sign-in tells where to.
        case 401, 422: return CloudProblem.signIn
        case 403: return CloudProblem.noAccess
        case 409:
            let why = why(response)
            func says(_ words: Set<Substring>) -> Bool { !words.isDisjoint(with: why) }
            if says(["conflict"]) { return ChangedMeanwhile() }
            if says(["not_found"]) { return CloudProblem.fileMissing }
            if why.contains(where: { $0.hasSuffix("insufficient_space") }) { return CloudProblem.noSpace }
            if says(["no_write_permission", "access_restricted", "operation_suppressed", "locked"]) {
                return CloudProblem.readOnly
            }
            if says(["restricted_content"]) { return CloudProblem.noAccess }
            if says(["payload_too_large"]) { return CloudProblem.tooLarge }
            if says(["too_many_write_operations", "content_hash_mismatch", "reset"]) {
                return CloudProblem.offline
            }
            return CloudProblem.unexpected
        case 429, 500...: return CloudProblem.offline
        default: return CloudProblem.unexpected
        }
    }
}
