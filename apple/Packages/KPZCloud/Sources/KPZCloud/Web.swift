// One HTTPS request and its answer. No cookies, no cache, no redirects by itself.

import Foundation
import KPZPlatform

struct WebRequest: Sendable {
    var method: String
    var url: String
    var headers: [String: String] = [:]
    var body: Data?
    /// The most bytes an answer may have.
    var limit = 4 << 20
}

struct WebResponse: Sendable {
    var code: Int
    /// Names in lower case.
    var headers: [String: String] = [:]
    var body = Data()

    /// Throws `.offline` for something that is no JSON (the sign-in page of a hotel network,
    /// say) and `.unexpected` for JSON of another shape.
    func json<T: Decodable>(_ type: T.Type) throws -> T {
        do {
            return try JSONDecoder().decode(type, from: body)
        } catch {
            let isJSON = (try? JSONSerialization.jsonObject(with: body)) != nil
            throw isJSON ? CloudProblem.unexpected : CloudProblem.offline
        }
    }
}

/// Throws `CloudProblem.offline` without an answer, and `CancellationError` when the task was
/// cancelled.
protocol Web: Sendable {
    func send(_ request: WebRequest) async throws -> WebResponse
}

/// The system's own HTTPS with its certificate checks.
struct SystemWeb: Web {
    /// For a test against a server on this computer.
    var allowsPlain = false

    private static let session: URLSession = {
        let settings = URLSessionConfiguration.ephemeral
        settings.httpCookieStorage = nil
        settings.httpShouldSetCookies = false
        settings.urlCredentialStorage = nil
        settings.urlCache = nil
        settings.requestCachePolicy = .reloadIgnoringLocalCacheData
        settings.waitsForConnectivity = false
        settings.timeoutIntervalForRequest = 30
        settings.timeoutIntervalForResource = 600
        return URLSession(configuration: settings)
    }()

    func send(_ request: WebRequest) async throws -> WebResponse {
        guard let url = URL(string: request.url), url.scheme == "https" || allowsPlain else {
            throw CloudProblem.unexpected
        }
        var asked = URLRequest(url: url)
        asked.httpMethod = request.method
        for (name, value) in request.headers { asked.setValue(value, forHTTPHeaderField: name) }
        // Without a body a POST must still say so.
        let body = request.body ?? (request.method == "POST" ? Data() : nil)
        let task = body.map { Self.session.uploadTask(with: asked, from: $0) }
            ?? Self.session.dataTask(with: asked)
        let collector = Collector(limit: request.limit)
        task.delegate = collector
        return try await withTaskCancellationHandler {
            try await withCheckedThrowingContinuation { continuation in
                collector.start(continuation)
                task.resume()
            }
        } onCancel: {
            task.cancel()
        }
    }

    /// Gathers one answer and stops at the limit. The session calls it on one serial queue.
    private final class Collector: NSObject, URLSessionDataDelegate, @unchecked Sendable {
        private let limit: Int
        private var continuation: CheckedContinuation<WebResponse, any Error>?
        private var body = Data()
        private var isTooLarge = false

        init(limit: Int) { self.limit = limit }

        func start(_ continuation: CheckedContinuation<WebResponse, any Error>) {
            self.continuation = continuation
        }

        func urlSession(
            _ session: URLSession, task: URLSessionTask,
            willPerformHTTPRedirection response: HTTPURLResponse, newRequest request: URLRequest,
            completionHandler: @escaping (URLRequest?) -> Void
        ) {
            completionHandler(nil)
        }

        func urlSession(_ session: URLSession, dataTask: URLSessionDataTask, didReceive data: Data) {
            guard !isTooLarge else { return }
            if body.count + data.count > limit {
                isTooLarge = true
                dataTask.cancel()
            } else {
                body.append(data)
            }
        }

        func urlSession(
            _ session: URLSession, task: URLSessionTask, didCompleteWithError error: (any Error)?
        ) {
            let continuation = continuation
            self.continuation = nil
            if isTooLarge {
                continuation?.resume(throwing: CloudProblem.tooLarge)
            } else if let error {
                let cancelled = (error as? URLError)?.code == .cancelled
                continuation?.resume(
                    throwing: cancelled ? CancellationError() : CloudProblem.offline)
            } else if let answer = task.response as? HTTPURLResponse {
                var headers: [String: String] = [:]
                for (name, value) in answer.allHeaderFields {
                    if let name = name as? String, let value = value as? String {
                        headers[name.lowercased()] = value
                    }
                }
                continuation?.resume(
                    returning: WebResponse(code: answer.statusCode, headers: headers, body: body))
            } else {
                continuation?.resume(throwing: CloudProblem.offline)
            }
        }
    }
}

func encoded(_ text: String) -> String { CloudAddress.encoded(text) }

/// `name=value&...` for an address or a form.
func form(_ fields: [(String, String)]) -> String {
    fields.map { "\($0.0)=\(encoded($0.1))" }.joined(separator: "&")
}

func moment(_ text: String?) -> Date? {
    guard let text else { return nil }
    return (try? Date(text, strategy: .iso8601))
        ?? (try? Date(text, strategy: Date.ISO8601FormatStyle(includingFractionalSeconds: true)))
}
