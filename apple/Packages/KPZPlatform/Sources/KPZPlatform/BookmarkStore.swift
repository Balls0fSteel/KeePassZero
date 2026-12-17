// Security-scoped bookmarks: how a sandboxed app keeps access to a file the user picked
// (D10). A bookmark is stored in the recent list; resolving it later gives the URL back and
// access is opened with startAccess / stopAccess around each use.

import Foundation

/// A bookmark resolved to a URL.
public struct ResolvedBookmark: Sendable, Equatable {
    /// The file's current URL (it follows renames and moves).
    public var url: URL
    /// True when the system says the bookmark should be recreated; the caller makes a new
    /// one from `url` while it has access and replaces the stored copy.
    public var isStale: Bool

    public init(url: URL, isStale: Bool) {
        self.url = url
        self.isStale = isStale
    }
}

/// Creates and resolves security-scoped bookmarks and opens access to them.
public struct BookmarkStore: Sendable {
    public init() {}

    /// A security-scoped, read-only bookmark for a file the user picked (open panel, drop).
    /// The caller must have access to `url` while this runs.
    public func makeBookmark(for url: URL) throws -> Data {
        // TODO(wave1): options (.withSecurityScope, .securityScopeAllowOnlyReadAccess on
        // macOS; plain minimal bookmark on iOS), map errors to PlatformError.bookmarkFailed.
        throw PlatformError.notImplemented
    }

    /// Resolves a bookmark made by `makeBookmark(for:)`.
    public func resolve(_ bookmark: Data) throws -> ResolvedBookmark {
        // TODO(wave1): URL(resolvingBookmarkData:options: .withSecurityScope ...).
        throw PlatformError.notImplemented
    }

    /// Opens access to a security-scoped URL. Returns false when the system refuses; every
    /// `true` must be balanced by one `stopAccess(_:)`.
    public func startAccess(_ url: URL) -> Bool {
        // TODO(wave1): url.startAccessingSecurityScopedResource().
        false
    }

    /// Closes access opened by `startAccess(_:)`.
    public func stopAccess(_ url: URL) {
        // TODO(wave1): url.stopAccessingSecurityScopedResource().
    }

    /// Runs `body` with access to `url` open, and closes it afterwards.
    public func withAccess<T>(to url: URL, _ body: () throws -> T) throws -> T {
        guard startAccess(url) else { throw PlatformError.accessDenied }
        defer { stopAccess(url) }
        return try body()
    }
}
