// OAuth 2.0 authorization code flow with PKCE for an app without a secret. The page runs in
// the system's sign-in window; the app never sees the password. A code that comes back is
// worthless to anyone else: only we have the verifier.

import CryptoKit
import Foundation
import KPZPlatform

struct Tokens: Sendable {
    var access: String
    var seconds: Double
    /// The lasting one, when the service gave a new one.
    var refresh: String?
}

/// A sign-in under way: open `url`, wait for an address with `callbackScheme`, and hand it to
/// `CloudStorage.finish`.
public struct CloudSignIn: Sendable {
    public let service: CloudService
    public let url: URL
    public let callbackScheme: String
    let state: String
    let verifier: String
}

struct SignInRules: Sendable {
    var page: String
    var tokens: String
    var scope: String
    /// Whether to name the rights again for a token.
    var repeatsScope: Bool
    var extra: [(String, String)]
    /// Instead of `extra`, where the page can also let the user choose a file.
    var picking: [(String, String)]?
    var clientID: String
    var redirect: String

    static func oneDrive(clientID: String, bundleID: String) -> SignInRules {
        let host = "https://login.microsoftonline.com/common/oauth2/v2.0"
        return SignInRules(
            page: "\(host)/authorize", tokens: "\(host)/token",
            scope: "https://graph.microsoft.com/Files.ReadWrite offline_access", repeatsScope: true,
            extra: [("response_mode", "query"), ("prompt", "select_account")],
            clientID: clientID, redirect: "msauth.\(bundleID)://auth")
    }

    static func dropbox(appKey: String, bundleID: String) -> SignInRules {
        SignInRules(
            page: "https://www.dropbox.com/oauth2/authorize",
            tokens: "https://api.dropboxapi.com/oauth2/token",
            scope: "account_info.read files.metadata.read files.content.read files.content.write",
            repeatsScope: false, extra: [("token_access_type", "offline")],
            clientID: appKey, redirect: "\(bundleID)://dropbox")
    }

    /// Only this right goes together with choosing a file, and it reaches no other file.
    static func googleDrive(clientID: String) -> SignInRules {
        let name = clientID.replacing(".apps.googleusercontent.com", with: "")
        return SignInRules(
            page: "https://accounts.google.com/o/oauth2/v2/auth",
            tokens: "https://oauth2.googleapis.com/token",
            scope: "https://www.googleapis.com/auth/drive.file", repeatsScope: false,
            extra: [("access_type", "offline"), ("prompt", "select_account consent")],
            picking: [("access_type", "offline"), ("prompt", "consent"), ("trigger_onepick", "true")],
            clientID: clientID, redirect: "com.googleusercontent.apps.\(name):/oauth2redirect")
    }

    /// `who`: the account to suggest.
    func start(_ service: CloudService, picking wantsPicking: Bool, who: String?) throws -> CloudSignIn {
        let state = Self.random()
        let verifier = Self.random()
        let challenge = Self.base64(Data(SHA256.hash(data: Data(verifier.utf8))))
        var fields = [
            ("client_id", clientID), ("response_type", "code"), ("redirect_uri", redirect),
            ("scope", scope), ("state", state),
            ("code_challenge", challenge), ("code_challenge_method", "S256"),
        ]
        fields += (wantsPicking ? picking : nil) ?? extra
        if let who { fields.append(("login_hint", who)) }
        guard let url = URL(string: "\(page)?\(form(fields))"),
            let scheme = redirect.split(separator: ":").first
        else { throw CloudProblem.unexpected }
        return CloudSignIn(
            service: service, url: url, callbackScheme: String(scheme), state: state,
            verifier: verifier)
    }

    /// Exchanges the answer. Nil: the user turned back.
    func finish(_ asked: CloudSignIn, answer: [String: String], web: any Web) async throws -> Tokens? {
        guard answer["state"] == asked.state else { throw CloudProblem.unexpected }
        guard let code = answer["code"] else {
            if answer["error"] == "access_denied" { return nil }
            throw CloudProblem.signIn
        }
        return try await request(
            [
                ("client_id", clientID), ("grant_type", "authorization_code"), ("code", code),
                ("redirect_uri", redirect), ("code_verifier", asked.verifier),
            ], web: web)
    }

    func refresh(_ token: String, web: any Web) async throws -> Tokens {
        try await request(
            [("client_id", clientID), ("grant_type", "refresh_token"), ("refresh_token", token)],
            web: web)
    }

    private struct Answer: Decodable {
        var access_token: String?
        var refresh_token: String?
        var expires_in: Double?
        var error: String?
    }

    private func request(_ fields: [(String, String)], web: any Web) async throws -> Tokens {
        let all = fields + (repeatsScope ? [("scope", scope)] : [])
        let response = try await web.send(
            WebRequest(
                method: "POST", url: tokens,
                headers: [
                    "Content-Type": "application/x-www-form-urlencoded", "Accept": "application/json",
                ], body: Data(form(all).utf8)))
        let answer = try? response.json(Answer.self)
        guard response.code == 200, let answer else {
            // Only a clear no ends the sign-in; a service in trouble is like no connection.
            let refused = (400...401).contains(response.code) && answer?.error != "temporarily_unavailable"
            throw refused ? CloudProblem.signIn : CloudProblem.offline
        }
        guard let access = answer.access_token, !access.isEmpty else { throw CloudProblem.signIn }
        return Tokens(access: access, seconds: answer.expires_in ?? 300, refresh: answer.refresh_token)
    }

    private static func random() -> String {
        base64(SymmetricKey(size: .bits256).withUnsafeBytes { Data($0) })
    }

    private static func base64(_ data: Data) -> String {
        data.base64EncodedString().replacing("+", with: "-").replacing("/", with: "_")
            .replacing("=", with: "")
    }
}

/// The fields of an address the browser came back with; the first of each name counts.
func fields(of answer: URL) -> [String: String] {
    let items = URLComponents(url: answer, resolvingAgainstBaseURL: false)?.queryItems ?? []
    return Dictionary(items.map { ($0.name, $0.value ?? "") }, uniquingKeysWith: { first, _ in first })
}
