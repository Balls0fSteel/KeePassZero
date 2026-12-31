// One-time-code setup links (`otpauth://`): a web page, a QR code or another app hands one
// over when VaultBadger is chosen under "Set Up Codes In" in the system's AutoFill settings.
// The link holds a secret and comes from outside: it is checked by the core, kept in memory
// only, dropped after a while, and stored only when the user picks an entry and says so.

import Foundation
import KPZCore
import Observation

/// A setup link waiting for the user to say where its code goes.
public struct CodeSetupRequest: Identifiable, Equatable, Sendable, CustomStringConvertible,
    CustomDebugStringConvertible
{
    public let id = UUID()
    /// The link itself: a secret.
    let uri: String
    /// The service the link names, if any.
    public let issuer: String?
    public let account: String?

    /// Checks `link`; throws the core's error when it is no usable setup link.
    init(link: String) throws {
        let setup = try oneTimeCodeSetup(uri: link)
        uri = link
        issuer = setup.issuer
        account = setup.account
    }

    /// The name to show for it; nil when the link names nothing.
    public var name: String? { issuer ?? account }

    public var description: String { "CodeSetupRequest(<redacted>)" }
    public var debugDescription: String { description }
}

/// Why a link was refused.
public enum CodeSetupProblem: Sendable, Equatable {
    /// Not a readable setup link.
    case unreadable
    /// A kind of code VaultBadger does not make.
    case unsupported
}

extension AppModel {
    /// The scheme of setup links; the apps declare it in their Info.plist.
    public nonisolated static let codeSetupScheme = "otpauth"
    /// How long a link waits for a database to be unlocked and an entry to be chosen.
    static let codeSetupLifetime: Duration = .seconds(600)

    /// Takes a setup link. True when `url` is one, usable or not (`codeSetupProblem` then
    /// says why); a newer link replaces one still waiting.
    @discardableResult
    public func receiveCodeSetup(_ url: URL, lifetime: Duration? = nil) -> Bool {
        guard url.scheme?.lowercased() == Self.codeSetupScheme else { return false }
        endCodeSetup()
        do {
            codeSetup = try CodeSetupRequest(link: url.absoluteString)
        } catch VaultError.Unsupported {
            codeSetupProblem = .unsupported
        } catch {
            codeSetupProblem = .unreadable
        }
        let lifetime = lifetime ?? Self.codeSetupLifetime
        codeSetupTimer = Task { [weak self] in
            try? await Task.sleep(for: lifetime)
            guard !Task.isCancelled else { return }
            self?.endCodeSetup()
        }
        return true
    }

    /// Drops the waiting link (stored, cancelled, expired) or the refusal shown.
    public func endCodeSetup() {
        codeSetupTimer?.cancel()
        codeSetupTimer = nil
        if codeSetup != nil { codeSetup = nil }
        if codeSetupProblem != nil { codeSetupProblem = nil }
    }
}

/// The sheet that stores a setup link's code: which database, which entry.
@MainActor
@Observable
public final class CodeSetupModel {
    /// Where the code goes.
    public enum Choice: Hashable, Sendable {
        case newEntry
        case entry(EntryRow.ID)
    }

    public let request: CodeSetupRequest
    /// The database the code goes into.
    public var session: DatabaseSession {
        didSet {
            guard session !== oldValue else { return }
            preselect()
        }
    }
    public var query = "" {
        didSet {
            // A choice the list no longer shows must not be what the button acts on.
            guard query != oldValue, case .entry(let id) = choice,
                !(suggested + others).contains(where: { $0.id == id })
            else { return }
            choice = nil
        }
    }
    public var choice: Choice?
    /// The database refused the edit (closing, or the entry is gone).
    public private(set) var failed = false

    @ObservationIgnored private let app: AppModel

    public init(app: AppModel, request: CodeSetupRequest, session: DatabaseSession) {
        self.app = app
        self.request = request
        self.session = session
        preselect()
    }

    /// The databases that can take the code now.
    public var databases: [DatabaseSession] {
        app.sessions.filter { $0.state == .unlocked && $0.editor != nil }
    }

    /// Entries that look like the account the link names, best first.
    public var suggested: [EntryRow] {
        rows.compactMap { row in Self.score(row, for: request).map { (row, $0) } }
            .sorted { a, b in a.1 != b.1 ? a.1 > b.1 : Self.inOrder(a.0, b.0) }
            .map(\.0)
    }

    /// The other entries, by title.
    public var others: [EntryRow] {
        rows.filter { Self.score($0, for: request) == nil }.sorted(by: Self.inOrder)
    }

    /// The chosen entry has a code, which this one would replace.
    public var replacesCode: Bool {
        guard case .entry(let id) = choice else { return false }
        return session.library?.entriesInUse.first { $0.id == id }?.hasOneTimeCode ?? false
    }

    public var canStore: Bool { choice != nil && session.state == .unlocked && session.editor != nil }

    /// Stores the code as one edit (auto-save writes it) and selects its entry, which shows
    /// the code the site asks for next. False when the database refused.
    @discardableResult
    public func store() -> Bool {
        failed = false
        guard canStore, let choice, let library = session.library, let editor = session.editor
        else { return false }
        do {
            switch choice {
            case .newEntry:
                let group = SessionActions(library: library, editor: editor, ui: SessionUIState())
                    .targetGroupID
                let result = try editor.apply(
                    .setUpOneTimeCode(groupId: group, entryId: nil, uri: request.uri))
                if let id = result.createdId { library.reveal(entry: id, in: group) }
            case .entry(let id):
                try editor.apply(.setUpOneTimeCode(groupId: nil, entryId: id, uri: request.uri))
                library.reveal(entry: id, in: nil)
            }
        } catch {
            failed = true
            return false
        }
        // A screenshot has its own request. Leave a separate setup link alone.
        if app.codeSetup?.id == request.id { app.endCodeSetup() }
        return true
    }

    /// The entries the search leaves (all of them without one).
    private var rows: [EntryRow] {
        let all = session.library?.entriesInUse ?? []
        let text = query.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !text.isEmpty else { return all }
        let matches = LibraryFilter.localMatches(all, query: text)
        return all.filter { matches.contains($0.id) }
    }

    /// One clear match without a code is chosen already; anything else is the user's call.
    private func preselect() {
        failed = false
        let found = suggested
        choice = found.count == 1 && !found[0].hasOneTimeCode ? .entry(found[0].id) : nil
    }

    private static func inOrder(_ a: EntryRow, _ b: EntryRow) -> Bool {
        a.title.localizedStandardCompare(b.title) == .orderedAscending
    }

    /// How well `row` fits the link: its service by title or address, then the account.
    /// nil when it does not. An account name alone counts only when the link names no
    /// service: one e-mail address is the user name of many entries.
    static func score(_ row: EntryRow, for request: CodeSetupRequest) -> Int? {
        let sameAccount =
            request.account.map { $0.compare(row.userName, options: .caseInsensitive) == .orderedSame } ?? false
        guard let issuer = request.issuer.map(plain), !issuer.isEmpty else { return sameAccount ? 1 : nil }
        let title = plain(row.title)
        let host = plain(siteHost(row.url))
        let sameService =
            title == issuer
            || (issuer.count >= 3 && (title.contains(issuer) || host.contains(issuer)))
            || (title.count >= 3 && issuer.contains(title))
        guard sameService else { return nil }
        return sameAccount ? 2 : 1
    }

    /// Letters and digits only, without case or accents ("Git Hub" fits "github.com").
    private static func plain(_ text: String) -> String {
        String(
            text.folding(options: [.caseInsensitive, .diacriticInsensitive], locale: nil)
                .unicodeScalars.filter(CharacterSet.alphanumerics.contains).map(Character.init))
    }

    private static func siteHost(_ url: String) -> String {
        URL(string: url)?.host() ?? URL(string: "https://" + url)?.host() ?? ""
    }
}
