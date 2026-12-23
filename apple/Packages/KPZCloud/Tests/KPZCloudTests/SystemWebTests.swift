import Foundation
import KPZPlatform
import Network
import Testing

@testable import KPZCloud

/// Answers every connection on this computer with one canned text; keeps what was asked.
private final class Echo: @unchecked Sendable {
    let listener: NWListener
    private let lock = NSLock()
    private var heard = ""
    var asked: String { lock.withLock { heard } }

    init(_ answer: String?) async throws {
        listener = try NWListener(using: .tcp, on: .any)
        listener.newConnectionHandler = { [weak self] connection in
            connection.start(queue: .global())
            connection.receive(minimumIncompleteLength: 1, maximumLength: 1 << 16) { [weak self] data, _, _, _ in
                self?.lock.withLock { self?.heard += String(decoding: data ?? Data(), as: UTF8.self) }
                guard let answer else { return }
                connection.send(content: Data(answer.utf8), completion: .contentProcessed { _ in connection.cancel() })
            }
        }
        let listener = listener
        listener.parameters.requiredInterfaceType = .loopback
        await withCheckedContinuation { ready in
            listener.stateUpdateHandler = { if case .ready = $0 { ready.resume() } }
            listener.start(queue: .global())
        }
    }
    var url: String { "http://127.0.0.1:\(listener.port!.rawValue)/x" }
    deinit { listener.cancel() }
}

@Suite struct SystemWebTests {
    private let web = SystemWeb(allowsPlain: true)

    @Test func asksExactlyAndFollowsNothing() async throws {
        let echo = try await Echo("HTTP/1.1 302 Found\r\nLocation: http://127.0.0.1:1/\r\nSet-Cookie: a=b\r\nContent-Length: 2\r\n\r\nhi")
        let answer = try await web.send(
            WebRequest(method: "PUT", url: echo.url, headers: ["If-Match": "\"t\"", "Authorization": "Bearer x"], body: Data("body".utf8)))
        #expect(answer.code == 302 && answer.headers["location"] == "http://127.0.0.1:1/")
        #expect(echo.asked.hasPrefix("PUT /x "))
        #expect(echo.asked.contains("If-Match: \"t\"\r\n") && echo.asked.contains("Authorization: Bearer x\r\n"))
        _ = try await web.send(WebRequest(method: "GET", url: echo.url))
        #expect(!echo.asked.contains("Cookie"))
    }

    @Test func stopsAtTheLimit() async throws {
        let echo = try await Echo("HTTP/1.1 200 OK\r\nContent-Length: 5000\r\n\r\n" + String(repeating: "x", count: 5000))
        #expect(try await web.send(WebRequest(method: "GET", url: echo.url, limit: 5000)).body.count == 5000)
        await #expect(throws: CloudProblem.tooLarge) {
            try await web.send(WebRequest(method: "GET", url: echo.url, limit: 4999))
        }
    }

    @Test func refusesPlainAddressesAndReportsNoConnection() async throws {
        await #expect(throws: CloudProblem.unexpected) {
            try await SystemWeb().send(WebRequest(method: "GET", url: "http://127.0.0.1:1/"))
        }
        await #expect(throws: CloudProblem.offline) {
            try await web.send(WebRequest(method: "GET", url: "http://127.0.0.1:1/"))
        }
    }

    @Test func canBeCancelled() async throws {
        let echo = try await Echo(nil)
        let url = echo.url
        let task = Task { try await web.send(WebRequest(method: "GET", url: url)) }
        try await Task.sleep(for: .milliseconds(200))
        task.cancel()
        await #expect(throws: CancellationError.self) { try await task.value }
        #expect(!echo.asked.isEmpty)
    }
}
