// The services as their documentation describes them, in memory. Strict: a wrong header,
// address or token is refused, as the real ones would. Troubles come on demand.

import CryptoKit
import Foundation
import KPZPlatform

@testable import KPZCloud

final class MemoryAccounts: AccountStore, @unchecked Sendable {
    private let lock = NSLock()
    private var kept: [KeptAccount] = []
    private var isClosed = false
    /// As the keychain of a locked phone.
    var closed: Bool {
        get { lock.withLock { isClosed } }
        set { lock.withLock { isClosed = newValue } }
    }
    func load() throws -> [KeptAccount] {
        try lock.withLock { if isClosed { throw CloudProblem.unexpected }; return kept }
    }
    func save(_ accounts: [KeptAccount]) throws {
        try lock.withLock { if isClosed { throw CloudProblem.unexpected }; kept = accounts }
    }
}

struct Node {
    var id: String
    var name: String
    var parent = "root"
    /// Nil for a folder.
    var data: Data?
    var version = 1
    var trashed = false
    /// OneDrive: in another person's drive.
    var isShared = false
    var tag: String { "tag{\(id),\(version)}" }
}

final class FakeService: Web, @unchecked Sendable {
    let service: CloudService
    private let lock = NSRecursiveLock()
    private var nodes: [Node] = []
    private var sessions: [String: (id: String, data: Data)] = [:]
    private var challenge = ""
    private var refresh = "refresh-1"
    private var access = "access-1"
    private var issued = 1
    private(set) var log: [String] = []
    private(set) var revoked = false

    var offline = false
    var signedOut = false
    var hasHashes = true
    var pageSize = 100
    var busy: [Int] = []
    var retryAfter: String?
    /// Runs once, right before the question for an upload is looked at.
    var beforeUpload: ((FakeService) -> Void)?
    /// Takes the whole upload, but its last answer never arrives.
    var losesLastAnswer = false
    var shortDownloads = 0
    var keepsOtherBytes = false
    /// Never answers an upload; only a cancelled task gets out.
    var hangsAtUpload = false

    init(_ service: CloudService) { self.service = service }

    struct Broken: Error { var text: String }
    private func must(_ condition: Bool, _ text: String = #function) throws {
        if !condition { throw Broken(text: text) }
    }

    @discardableResult
    func put(_ name: String, _ data: Data?, in parent: String = "root", shared: Bool = false) -> String {
        lock.withLock {
            let id = (service == .dropbox ? "id:" : "ID!") + "\(nodes.count + 1)"
            nodes.append(Node(id: id, name: name, parent: parent, data: data, isShared: shared))
            return id
        }
    }
    func change(_ id: String, _ data: Data) {
        lock.withLock {
            guard let i = nodes.firstIndex(where: { $0.id == id }) else { return }
            nodes[i].data = data
            nodes[i].version += 1
        }
    }
    func trash(_ id: String) {
        lock.withLock { nodes[nodes.firstIndex { $0.id == id }!].trashed = true }
    }
    func data(_ id: String) -> Data? { lock.withLock { nodes.first { $0.id == id }?.data } }
    func expireAccess() { lock.withLock { access = "access-x" } }
    func count(_ text: String) -> Int { lock.withLock { log.filter { $0.contains(text) }.count } }
    var count: Int { lock.withLock { nodes.count } }

    /// What the user does on the page; the address the browser then opens.
    func approve(_ asked: CloudSignIn, picking: String? = nil) throws -> URL {
        let fields = fields(of: asked.url)
        try must(fields["response_type"] == "code" && fields["code_challenge_method"] == "S256")
        try must(fields["client_id"] == Self.clientID(service))
        let redirect = fields["redirect_uri"] ?? ""
        try must(redirect == Self.redirect(service) && redirect.hasPrefix(asked.callbackScheme + ":"))
        try must(fields["scope"] == Self.scope(service))
        lock.withLock { challenge = fields["code_challenge"] ?? "" }
        var answer = redirect + "?code=the-code&state=" + encoded(fields["state"] ?? "")
        if let picking {
            try must(fields["trigger_onepick"] == "true" && fields["prompt"] == "consent")
            answer += "&picked_file_ids=" + encoded(picking)
        }
        return URL(string: answer)!
    }

    static func clientID(_ service: CloudService) -> String {
        service == .googleDrive ? "12-ab.apps.googleusercontent.com" : "client-of-\(service.rawValue)"
    }
    static func redirect(_ service: CloudService) -> String {
        switch service {
        case .oneDrive: "msauth.org.example.app://auth"
        case .dropbox: "org.example.app://dropbox"
        case .googleDrive: "com.googleusercontent.apps.12-ab:/oauth2redirect"
        }
    }
    static func scope(_ service: CloudService) -> String {
        switch service {
        case .oneDrive: "https://graph.microsoft.com/Files.ReadWrite offline_access"
        case .dropbox: "account_info.read files.metadata.read files.content.read files.content.write"
        case .googleDrive: "https://www.googleapis.com/auth/drive.file"
        }
    }

    // MARK: Requests

    func send(_ request: WebRequest) async throws -> WebResponse {
        if lock.withLock({ hangsAtUpload && isUpload(request) }) { try await Task.sleep(for: .seconds(600)) }
        try Task.checkCancellation()
        return try lock.withLock { try answer(request) }
    }

    private func isUpload(_ request: WebRequest) -> Bool {
        request.url.contains("createUploadSession") || request.url.contains("/upload")
    }

    private func answer(_ request: WebRequest) throws -> WebResponse {
        log.append(request.method + " " + request.url)
        if offline { throw CloudProblem.offline }
        let url = request.url
        if [
            "https://login.microsoftonline.com/common/oauth2/v2.0/token",
            "https://api.dropboxapi.com/oauth2/token", "https://oauth2.googleapis.com/token",
        ].contains(url) { return try token(request) }
        if url == "https://oauth2.googleapis.com/revoke" {
            try must(String(decoding: request.body!, as: UTF8.self) == "token=" + access)
            revoked = true
            return json([:])
        }
        // Addresses with their own permission: our token has no business there.
        if url.hasPrefix("https://files.example/") || url.contains("upload_id=") {
            try must(request.headers["Authorization"] == nil, "token given away")
            return try session(request)
        }
        guard request.headers["Authorization"] == "Bearer \(access)" else { return json([:], 401) }
        if !busy.isEmpty {
            return json([:], busy.removeFirst(), retryAfter.map { ["retry-after": $0] } ?? [:])
        }
        if isUpload(request), let hook = beforeUpload {
            beforeUpload = nil
            hook(self)
        }
        switch service {
        case .oneDrive: return try graph(request)
        case .dropbox: return try dropbox(request)
        case .googleDrive: return try drive(request)
        }
    }

    private func json(_ body: [String: Any], _ code: Int = 200, _ headers: [String: String] = [:]) -> WebResponse {
        WebResponse(code: code, headers: headers, body: try! JSONSerialization.data(withJSONObject: body))
    }

    private func token(_ request: WebRequest) throws -> WebResponse {
        let text = String(decoding: request.body!, as: UTF8.self)
        let form = fields(of: URL(string: "x://y?" + text)!)
        try must(form["client_secret"] == nil && form["client_id"] == Self.clientID(service))
        let refused = json(["error": "invalid_grant"], 400)
        var fresh = service == .oneDrive
        switch form["grant_type"] {
        case "authorization_code":
            let hash = Data(SHA256.hash(data: Data(form["code_verifier"]!.utf8))).base64EncodedString()
                .replacing("+", with: "-").replacing("/", with: "_").replacing("=", with: "")
            guard form["code"] == "the-code", hash == challenge,
                form["redirect_uri"] == Self.redirect(service)
            else { return refused }
            signedOut = false
            fresh = true
        case "refresh_token":
            guard !signedOut, form["refresh_token"] == refresh else { return refused }
        default: return refused
        }
        issued += 1
        access = "access-\(issued)"
        var answer: [String: Any] = ["access_token": access, "expires_in": 3600]
        if fresh {
            refresh = "refresh-\(issued)"
            answer["refresh_token"] = refresh
        }
        return json(answer)
    }

    private func take(_ id: String, _ data: Data) throws {
        change(id, keepsOtherBytes ? data + [0] : data)
        if losesLastAnswer {
            losesLastAnswer = false
            throw CloudProblem.offline
        }
    }

    private func content(_ node: Node) -> WebResponse {
        guard let data = node.data else { return json([:], 404) }
        if shortDownloads > 0 {
            shortDownloads -= 1
            return WebResponse(code: 200, body: data.prefix(data.count / 2))
        }
        return WebResponse(code: 200, body: data)
    }

    /// Bytes going to, or coming from, an address handed out before.
    private func session(_ request: WebRequest) throws -> WebResponse {
        if request.url.hasPrefix("https://files.example/down/") {
            return content(nodes.first { encoded($0.id) == request.url.dropFirst(27) }!)
        }
        guard var open = sessions[request.url] else { return json([:], 404) }
        if request.method == "DELETE" {
            sessions[request.url] = nil
            return json([:], 204)
        }
        let range = request.headers["Content-Range"]!.dropFirst(6).split { "-/".contains($0) }.map { Int($0)! }
        try must(range[0] == open.data.count && request.body!.count == range[1] - range[0] + 1)
        let isLast = range[1] + 1 == range[2]
        try must(isLast || request.body!.count % (service == .oneDrive ? 320 << 10 : 256 << 10) == 0)
        open.data += request.body!
        sessions[request.url] = isLast ? nil : open
        if isLast {
            try take(open.id, open.data)
            return json([:], 201)
        }
        return service == .oneDrive ? json([:], 202) : json([:], 308, ["range": "bytes=0-\(range[1])"])
    }

    // MARK: OneDrive

    private func graph(_ request: WebRequest) throws -> WebResponse {
        let base = "https://graph.microsoft.com/v1.0/"
        try must(request.url.hasPrefix(base))
        var path = String(request.url.dropFirst(base.count))
        let asksOther = path.hasPrefix("drives/drive-2/")
        path = String(path.dropFirst(asksOther ? 14 : 8))
        let query = path.split(separator: "?", maxSplits: 1).last.map { fields(of: URL(string: "x://y?\($0)")!) } ?? [:]
        path = String(path.split(separator: "?", maxSplits: 1, omittingEmptySubsequences: false)[0])
        if path.isEmpty { return json(["id": "Drive-1", "owner": ["user": ["displayName": "Test Person"]]]) }
        func page(_ all: [Node]) -> WebResponse {
            let from = Int(query["$skiptoken"] ?? "0")!
            var body: [String: Any] = ["value": all.dropFirst(from).prefix(pageSize).map(listed)]
            if from + pageSize < all.count {
                body["@odata.nextLink"] = base + "me/drive\(path)?$skiptoken=\(from + pageSize)"
            }
            return json(body)
        }
        if path == "/root/children" { return page(nodes.filter { $0.parent == "root" }) }
        if path == "/root/search(q='kdbx')" {
            let hits = nodes.filter { $0.name.contains("kdbx") }
            return page(hits + hits.prefix(1))  // as seen on the real one
        }
        let parts = path.dropFirst("/items/".count).split(separator: "/")
        guard let node = nodes.first(where: { encoded($0.id) == parts[0] }) else { return json([:], 404) }
        guard node.isShared == asksOther else { return json([:], 400) }
        switch (request.method, parts.count > 1 ? parts[1] : "") {
        case ("GET", ""): return json(described(node))
        case ("GET", "children"): return page(nodes.filter { $0.parent == node.id })
        case ("GET", "content"):
            return json([:], 302, ["location": "https://files.example/down/" + encoded(node.id)])
        case ("POST", "createUploadSession"):
            guard request.headers["If-Match"] == node.tag else { return json([:], 412) }
            let url = "https://files.example/up/\(log.count)"
            sessions[url] = (node.id, Data())
            return json(["uploadUrl": url])
        default: return json([:], 400)
        }
    }

    private func listed(_ node: Node) -> [String: Any] {
        guard node.isShared else { return described(node) }
        return [
            "id": "LINK!" + node.id, "name": node.name, "parentReference": ["driveId": "drive-1"],
            "remoteItem": described(node),
        ]
    }

    private func described(_ node: Node) -> [String: Any] {
        var item: [String: Any] = [
            "id": node.id, "name": node.name, "cTag": node.tag, "size": node.data?.count ?? 0,
            "lastModifiedDateTime": "2026-12-22T10:00:00.12Z",
            "parentReference": ["driveId": node.isShared ? "drive-2" : "drive-1", "name": "Folder"],
        ]
        if let data = node.data {
            item["file"] = hasHashes ? ["hashes": ["quickXorHash": (data.count > 1 << 16 ? quickXorHash(data) : slowHash(data)).base64EncodedString()]] : [:]
        } else {
            item["folder"] = [String: Any]()
        }
        return item
    }

    // MARK: Dropbox

    private func dropbox(_ request: WebRequest) throws -> WebResponse {
        try must(request.method == "POST" && request.headers["Dropbox-API-Path-Root"] == #"{".tag":"root","root":"7"}"#
            || request.url.hasSuffix("get_current_account"))
        let path = request.url.replacing(/https:\/\/(api|content)\.dropboxapi\.com\/2\//, with: "")
        let isContent = request.url.hasPrefix("https://content.")
        let argument = isContent ? Data(request.headers["Dropbox-API-Arg"]!.utf8) : request.body!
        let ask = (try? JSONSerialization.jsonObject(with: argument) as? [String: Any]) ?? [:]
        func error(_ text: String) -> WebResponse { json(["error_summary": text], 409) }
        func page(_ all: [Node], _ key: String, _ wrap: (Node) -> [String: Any]) -> WebResponse {
            let from = Int(ask["cursor"] as? String ?? "0")!
            return json([
                key: all.dropFirst(from).prefix(pageSize).map(wrap), "cursor": "\(from + pageSize)",
                "has_more": from + pageSize < all.count,
            ])
        }
        func commit(_ commit: [String: Any], _ data: Data) throws -> WebResponse {
            let mode = commit["mode"] as! [String: String]
            try must(mode[".tag"] == "update" && commit["autorename"] as? Bool == false)
            try must(commit["strict_conflict"] as? Bool == true)
            if let hash = commit["content_hash"] as? String { try must(hash == dropboxHash(data)) }
            guard let node = nodes.first(where: { $0.id == commit["path"] as? String }) else {
                return error("path/not_found/..")
            }
            guard mode["update"] == node.tag else { return error("path/conflict/file/..") }
            try take(node.id, data)
            return json(entry(nodes.first { $0.id == node.id }!))
        }
        switch path {
        case "users/get_current_account":
            return json([
                "account_id": "dbid:1", "email": "test@example.com",
                "root_info": ["root_namespace_id": "7", "home_namespace_id": "8"],
            ])
        case "files/list_folder", "files/list_folder/continue":
            let parent = (ask["path"] as? String).map { $0.isEmpty ? "root" : $0 } ?? "root"
            return page(nodes.filter { $0.parent == parent }, "entries", entry)
        case "files/search_v2", "files/search/continue_v2":
            return page(nodes.filter { $0.name.contains("kdbx") }, "matches") {
                ["metadata": [".tag": "metadata", "metadata": entry($0)]]
            }
        case "files/get_metadata", "files/download":
            guard let node = nodes.first(where: { $0.id == ask["path"] as? String }) else {
                return error("path/not_found/..")
            }
            return isContent ? content(node) : json(entry(node))
        case "files/upload": return try commit(ask, request.body!)
        case "files/upload_session/start":
            sessions["s"] = ("", request.body!)
            return json(["session_id": "s"])
        case "files/upload_session/append_v2", "files/upload_session/finish":
            let cursor = ask["cursor"] as! [String: Any]
            try must(cursor["offset"] as? Int == sessions["s"]!.data.count)
            sessions["s"]!.data += request.body!
            guard path.hasSuffix("finish") else { return json([:]) }
            return try commit(ask["commit"] as! [String: Any], sessions["s"]!.data)
        case "auth/token/revoke":
            revoked = true
            return json([:])
        default: return json([:], 400)
        }
    }

    private func entry(_ node: Node) -> [String: Any] {
        var item: [String: Any] = [
            ".tag": node.data == nil ? "folder" : "file", "id": node.id, "name": node.name,
            "path_display": "/Folder/" + node.name,
        ]
        if let data = node.data {
            item["size"] = data.count
            item["rev"] = node.tag
            item["server_modified"] = "2026-12-22T10:00:00Z"
            if hasHashes { item["content_hash"] = dropboxHash(data) }
        }
        return item
    }

    // MARK: Google Drive

    private func drive(_ request: WebRequest) throws -> WebResponse {
        let url = URL(string: request.url)!
        let query = fields(of: url)
        try must(query["supportsAllDrives"] == "true" || url.path().hasSuffix("/about"))
        if url.path() == "/drive/v3/about" {
            return json(["user": ["permissionId": "9", "emailAddress": "test@example.com"]])
        }
        if url.path() == "/drive/v3/files" {
            let all = nodes.filter { !$0.trashed && $0.data != nil }
            let from = Int(query["pageToken"] ?? "0")!
            var body: [String: Any] = ["files": all.dropFirst(from).prefix(pageSize).map(facts)]
            if from + pageSize < all.count { body["nextPageToken"] = "\(from + pageSize)" }
            return json(body)
        }
        guard let node = nodes.first(where: { $0.id == url.lastPathComponent }) else { return json([:], 404) }
        if url.path().hasPrefix("/drive/v3/files/") {
            return query["alt"] == "media" ? content(node) : json(facts(node))
        }
        let etag = "\"" + node.tag + "\""
        if url.path().hasPrefix("/drive/v2/files/") {
            return json(["etag": etag, "headRevisionId": node.tag, "labels": ["trashed": node.trashed]])
        }
        try must(url.path().hasPrefix("/upload/drive/v2/files/") && request.method == "PUT")
        guard request.headers["If-Match"] == etag else { return json([:], 412) }
        if query["uploadType"] == "media" {
            try must(request.body!.count <= 5_000_000)
            try take(node.id, request.body!)
            return json(["id": node.id])
        }
        let session = "https://www.googleapis.com/upload/drive/v2/files?upload_id=\(log.count)"
        sessions[session] = (node.id, Data())
        return json([:], 200, ["location": session])
    }

    private func facts(_ node: Node) -> [String: Any] {
        var item: [String: Any] = [
            "id": node.id, "name": node.name, "mimeType": "application/octet-stream",
            "size": "\(node.data?.count ?? 0)", "modifiedTime": "2026-12-22T10:00:00.000Z",
            "headRevisionId": node.tag, "trashed": node.trashed,
        ]
        if hasHashes, let data = node.data { item["sha256Checksum"] = hex(SHA256.hash(data: data)) }
        return item
    }
}

/// OneDrive's checksum the slow way, bit by bit, to check ours against.
func slowHash(_ data: Data) -> Data {
    var bits = [Bool](repeating: false, count: 160)
    for (i, byte) in data.enumerated() {
        for b in 0..<8 where byte >> b & 1 == 1 { bits[(i * 11 + b) % 160].toggle() }
    }
    for b in 0..<64 where data.count >> b & 1 == 1 { bits[96 + b].toggle() }
    return Data((0..<20).map { i in (0..<8).reduce(UInt8(0)) { $0 | (bits[i * 8 + $1] ? 1 << $1 : 0) } })
}
