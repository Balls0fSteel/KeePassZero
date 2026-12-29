// Security-scoped bookmarks: how a sandboxed app keeps access to a file the user picked
// (D10). A bookmark is stored in the recent list; resolving it later gives the URL back and
// access is opened with startAccess / stopAccess around each use.

import Foundation

/// A bookmark resolved to a URL.
public struct ResolvedBookmark: Sendable, Equatable {
    /// The file's current URL (it follows renames and moves).
    public var url: URL
    /// True when the system says the bookmark should be recreated; the caller makes a new
    /// one from `url` while it has access and replaces the stored copy
    /// (`BookmarkStore.refreshIfStale(_:)` does both).
    public var isStale: Bool

    public init(url: URL, isStale: Bool) {
        self.url = url
        self.isStale = isStale
    }
}

/// Bookmarks of one file that another process of the app can resolve (`BookmarkStore.
/// makeSharedReference`). Not secret, but they name a file: never logged.
public struct SharedFileReference: Codable, Sendable, Equatable {
    /// Document-scoped security-scoped bookmark relative to the app group's owner file
    /// (`SharedContainer.bookmarkOwnerFile()`); lasts across restarts.
    public var documentScoped: Data?
    /// Plain bookmark carrying the app's access; lasts until the Mac restarts.
    public var plain: Data?
    /// Instead of both: the `CloudAddress` of a file the extension fetches itself (D39).
    public var cloud: URL?

    public init(documentScoped: Data? = nil, plain: Data? = nil, cloud: URL? = nil) {
        self.documentScoped = documentScoped
        self.plain = plain
        self.cloud = cloud
    }

    public var isEmpty: Bool { documentScoped == nil && plain == nil && cloud == nil }
}

/// Creates and resolves security-scoped bookmarks and opens access to them.
public struct BookmarkStore: Sendable {
    public init() {}

    #if os(macOS)
        private static func creationOptions(readWrite: Bool) -> URL.BookmarkCreationOptions {
            readWrite
                ? [.withSecurityScope] : [.withSecurityScope, .securityScopeAllowOnlyReadAccess]
        }
        private static let resolutionOptions: URL.BookmarkResolutionOptions = [
            .withSecurityScope, .withoutUI, .withoutMounting,
        ]
    #else
        private static func creationOptions(readWrite: Bool) -> URL.BookmarkCreationOptions {
            [.minimalBookmark]
        }
        private static let resolutionOptions: URL.BookmarkResolutionOptions = [.withoutUI]
    #endif

    /// A security-scoped bookmark for a file the user picked (open panel, drop), read-only
    /// unless `readWrite` (databases that are saved need it; key files never do). The
    /// caller must have access to `url` while this runs, with write access for `readWrite`.
    public func makeBookmark(for url: URL, readWrite: Bool = false) throws -> Data {
        do {
            return try url.bookmarkData(
                options: Self.creationOptions(readWrite: readWrite),
                includingResourceValuesForKeys: nil,
                relativeTo: nil)
        } catch {
            throw PlatformError.bookmarkFailed
        }
    }

    /// Resolves a bookmark made by `makeBookmark(for:)`.
    public func resolve(_ bookmark: Data) throws -> ResolvedBookmark {
        var stale = false
        do {
            let url = try URL(
                resolvingBookmarkData: bookmark, options: Self.resolutionOptions,
                relativeTo: nil, bookmarkDataIsStale: &stale)
            return ResolvedBookmark(url: url, isStale: stale)
        } catch {
            throw PlatformError.bookmarkFailed
        }
    }

    /// The path a bookmark was made for, read without looking for the file.
    public static func storedPath(_ bookmark: Data) -> String? {
        URL.resourceValues(forKeys: [.pathKey], fromBookmarkData: bookmark)?.path
    }

    /// Resolves `bookmark`; when the system marks it stale, makes a fresh one while access
    /// is open. Returns the URL and the bookmark to keep (the new one, or nil when the
    /// stored one is still good). A failed refresh keeps the old bookmark: it still resolved.
    /// `readWrite` must match the stored bookmark's kind.
    public func refreshIfStale(
        _ bookmark: Data, readWrite: Bool = false
    ) throws -> (url: URL, newBookmark: Data?) {
        let resolved = try resolve(bookmark)
        guard resolved.isStale else { return (resolved.url, nil) }
        let fresh = try? withAccess(to: resolved.url) {
            try makeBookmark(for: resolved.url, readWrite: readWrite)
        }
        return (resolved.url, fresh)
    }

    /// Opens access to a security-scoped URL. Returns false when the system refuses; every
    /// `true` must be balanced by one `stopAccess(_:)`.
    ///
    /// A URL that is not security-scoped (outside the sandbox, or in tests) returns false
    /// although it may still be readable; `withAccess` treats that as readable and goes on.
    public func startAccess(_ url: URL) -> Bool {
        url.startAccessingSecurityScopedResource()
    }

    /// Closes access opened by `startAccess(_:)`.
    public func stopAccess(_ url: URL) {
        url.stopAccessingSecurityScopedResource()
    }

    /// Runs `body` with access to `url` open, and closes it afterwards (also on throw).
    ///
    /// When the system does not open a scope (a plain URL, an unsandboxed process), `body`
    /// still runs: the file system decides, and a refused read fails inside `body`. Throws
    /// `PlatformError.accessDenied` only when the file is not reachable at all.
    public func withAccess<T>(to url: URL, _ body: () throws -> T) throws -> T {
        let opened = startAccess(url)
        defer { if opened { stopAccess(url) } }
        guard opened || FileManager.default.isReadableFile(atPath: url.path) else {
            throw PlatformError.accessDenied
        }
        return try body()
    }

    // MARK: - Sharing with the AutoFill extension

    /// Bookmarks of a file that another process of the app (the AutoFill extension) can
    /// resolve. An app-scoped security-scoped bookmark resolves only in the process that
    /// made it, so the app makes these too, while it has access (M6).
    public func makeSharedReference(
        for url: URL, readWrite: Bool, owner: URL?
    ) -> SharedFileReference? {
        var reference = SharedFileReference()
        #if os(macOS)
            // Document-scoped: relative to a file in the app-group container; any sandboxed
            // process that can read that file resolves it, across relaunches and restarts.
            // Not possible for files inside ~/Library or for folders.
            if let owner {
                reference.documentScoped = try? url.bookmarkData(
                    options: Self.creationOptions(readWrite: readWrite),
                    includingResourceValuesForKeys: nil, relativeTo: owner)
            }
        #endif
        // A plain bookmark made while access is open carries that access to the process
        // that resolves it (Apple: "Share file access between processes with URL
        // bookmarks"). It does not survive a restart of the Mac; the app makes a fresh
        // one each launch.
        reference.plain = try? url.bookmarkData(
            options: [], includingResourceValuesForKeys: nil, relativeTo: nil)
        return reference.isEmpty ? nil : reference
    }

    /// Runs `body` with access to the file `reference` names: the document-scoped
    /// bookmark first, then the plain one. Throws `PlatformError.accessDenied` when
    /// neither gives a readable file (the app has to make them again: open it there once).
    public func withSharedAccess<T: Sendable>(
        to reference: SharedFileReference, owner: URL?, _ body: (URL) async throws -> T
    ) async throws -> T {
        try await withSharedAccess(to: reference, owner: owner, retryDenied: false, body)
    }

    /// `withSharedAccess` for a write (the AutoFill extension saving a new passkey): when
    /// `body` throws `PlatformError.accessDenied` with one bookmark (a scope that opened
    /// read-only), the next one is tried. Only a refusal moves on, so a write that started
    /// is never repeated through another URL.
    public func withSharedWriteAccess<T: Sendable>(
        to reference: SharedFileReference, owner: URL?, _ body: (URL) async throws -> T
    ) async throws -> T {
        try await withSharedAccess(to: reference, owner: owner, retryDenied: true, body)
    }

    private func withSharedAccess<T: Sendable>(
        to reference: SharedFileReference, owner: URL?, retryDenied: Bool,
        _ body: (URL) async throws -> T
    ) async throws -> T {
        for url in resolveShared(reference, owner: owner) {
            let opened = startAccess(url)
            defer { if opened { stopAccess(url) } }
            guard opened || FileManager.default.isReadableFile(atPath: url.path) else {
                continue
            }
            do {
                return try await body(url)
            } catch PlatformError.accessDenied where retryDenied {
                continue
            }
        }
        throw PlatformError.accessDenied
    }

    /// The URLs `reference` resolves to, best first; each may still lack access.
    func resolveShared(_ reference: SharedFileReference, owner: URL?) -> [URL] {
        var urls: [URL] = []
        var stale = false
        #if os(macOS)
            if let data = reference.documentScoped, let owner,
                let url = try? URL(
                    resolvingBookmarkData: data, options: Self.resolutionOptions,
                    relativeTo: owner, bookmarkDataIsStale: &stale)
            {
                urls.append(url)
            }
            let plainOptions: URL.BookmarkResolutionOptions = [
                .withoutUI, .withoutMounting, .withoutImplicitStartAccessing,
            ]
        #else
            let plainOptions: URL.BookmarkResolutionOptions = [.withoutUI]
        #endif
        if let data = reference.plain,
            let url = try? URL(
                resolvingBookmarkData: data, options: plainOptions, relativeTo: nil,
                bookmarkDataIsStale: &stale)
        {
            urls.append(url)
        }
        return urls
    }

    /// The async form of `withAccess(to:_:)`, for coordinated reads.
    public func withAccess<T: Sendable>(
        to url: URL, _ body: () async throws -> T
    ) async throws -> T {
        let opened = startAccess(url)
        defer { if opened { stopAccess(url) } }
        guard opened || FileManager.default.isReadableFile(atPath: url.path) else {
            throw PlatformError.accessDenied
        }
        return try await body()
    }
}
