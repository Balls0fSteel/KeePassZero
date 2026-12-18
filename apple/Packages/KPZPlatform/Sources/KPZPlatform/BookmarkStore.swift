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
