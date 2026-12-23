// The files of one account at one service, and how to ask for them safely. What a service
// does in its own way is in OneDrive.swift, Dropbox.swift and GoogleDrive.swift.

import Foundation
import KPZPlatform

/// A file as its service describes it. `tag` changes with the content.
struct RemoteFile: Sendable {
    var item: CloudItem
    var tag: String
    var hash: String?
}

/// Whoever signed in. `root`: the space to work in, where the service has more than one.
struct Person: Sendable {
    var id: String
    var label: String
    var root: String?
}

/// Someone else wrote the file after we read it. It is still theirs: read and merge again.
struct ChangedMeanwhile: Error {}

/// What every service needs to ask: the network, a token (true asks for a new one) and a
/// way to wait.
struct Caller: Sendable {
    var web: any Web
    var token: @Sendable (_ fresh: Bool) async throws -> String
    var pause: @Sendable (Duration) async throws -> Void = { try await Task.sleep(for: $0) }
}

protocol Service: Sendable {
    var caller: Caller { get }

    func person() async throws -> Person
    func list(_ folder: String?) async throws -> [CloudItem]
    /// Databases anywhere in the account; other files may be among them.
    func databases() async throws -> [CloudItem]
    func about(_ id: String) async throws -> RemoteFile
    /// The user signs out: ends the access at the service too, where that is possible.
    func signOut() async throws

    func fetch(_ id: String, limit: Int) async throws -> Data
    /// Replaces the version with this `tag` only, else throws `ChangedMeanwhile`. Nil: ask
    /// how it is now.
    func upload(_ id: String, _ data: Data, over tag: String) async throws -> RemoteFile?
    /// The service's own checksum, as it writes it.
    func hash(_ data: Data) -> String
    func problem(_ response: WebResponse) -> any Error
    func isBusy(_ response: WebResponse) -> Bool
}

extension Service {
    func signOut() async throws {}

    func isBusy(_ response: WebResponse) -> Bool { isInTrouble(response) }

    func isInTrouble(_ response: WebResponse) -> Bool {
        [429, 500, 502, 503, 504].contains(response.code)
    }

    /// The content that belongs to the description returned with it.
    func download(_ id: String, limit: Int, known: RemoteFile? = nil) async throws -> (RemoteFile, Data) {
        var file: RemoteFile
        if let known { file = known } else { file = try await about(id) }
        for _ in 0..<3 {
            guard file.item.size <= limit else { throw CloudProblem.tooLarge }
            if file.item.size == 0 { return (file, Data()) }
            let data = try await fetch(id, limit: limit)
            if file.hash != nil, holds(file, data) { return (file, data) }
            let now = try await about(id)
            // Not every file has a checksum; the same tag before and after will do then.
            if file.hash == nil, now.tag == file.tag, now.item.size == data.count { return (now, data) }
            file = now
        }
        // Cut short each time, or changed each time.
        throw CloudProblem.offline
    }

    /// Replaces the version with this `tag` only. Returns once the service describes exactly
    /// `data`.
    func replace(_ id: String, with data: Data, over tag: String) async throws -> RemoteFile {
        guard !data.isEmpty else { throw CloudProblem.unexpected }
        let now: RemoteFile
        do {
            if let described = try await upload(id, data, over: tag) {
                now = described
            } else {
                now = try await about(id)
            }
        } catch CloudProblem.offline {
            // The last answer may be what got lost.
            if let now = try? await about(id), now.tag != tag, try await isThere(id, now, data) {
                return now
            }
            throw CloudProblem.offline
        }
        guard try await isThere(id, now, data) else { throw CloudProblem.notKept }
        return now
    }

    private func holds(_ file: RemoteFile, _ data: Data) -> Bool {
        file.item.size == data.count && file.hash == hash(data)
    }

    private func isThere(_ id: String, _ now: RemoteFile, _ data: Data) async throws -> Bool {
        if now.hash != nil { return holds(now, data) }
        guard now.item.size == data.count else { return false }
        return try await download(id, limit: data.count, known: now).1 == data
    }

    /// Asks the service itself, with the token; a redirect is handed back.
    func call(
        _ method: String, _ url: String, headers: [String: String] = [:], body: Data? = nil,
        limit: Int = 4 << 20
    ) async throws -> WebResponse {
        func ask(fresh: Bool) async throws -> WebResponse {
            let token = try await caller.token(fresh)
            var request = WebRequest(method: method, url: url, headers: headers, body: body, limit: limit)
            request.headers["Authorization"] = "Bearer \(token)"
            return try await again(request)
        }
        var response = try await ask(fresh: false)
        if response.code == 401 { response = try await ask(fresh: true) }
        if response.code >= 400 { throw problem(response) }
        return response
    }

    /// Waits as told when the service is busy, a little and not for ever.
    func again(_ request: WebRequest) async throws -> WebResponse {
        var response = try await caller.web.send(request)
        for wait in [1.0, 3.0] {
            guard isBusy(response) else { break }
            let told = response.headers["retry-after"].flatMap(Double.init)
            if let told, told > 10 { break }
            try await caller.pause(.seconds(max(0, told ?? wait)))
            response = try await caller.web.send(request)
        }
        return response
    }
}

/// The first of each ID: a service may name an item twice.
func unique(_ items: [CloudItem]) -> [CloudItem] {
    var seen = Set<String>()
    return items.filter { seen.insert($0.id).inserted }
}

/// Folders with more than this are cut off.
let mostListed = 20_000
