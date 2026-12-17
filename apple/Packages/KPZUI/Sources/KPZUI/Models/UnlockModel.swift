// The unlock form (UX.md, Unlock form): password, optional key file, error, busy.

import Foundation
import Observation

/// State of one tab's unlock form.
@MainActor
@Observable
public final class UnlockModel {
    /// The password as typed. Cleared after each attempt.
    public var password: String = ""
    /// The chosen key file, if any.
    public var keyFileURL: URL?
    /// Remember the key file for this database (as a bookmark, never its contents).
    public var rememberKeyFile: Bool = false
    /// What went wrong, in words the user can act on; nil when nothing did.
    public var errorMessage: String?
    /// True while the KDF runs.
    public var isBusy: Bool = false
    /// Touch ID button shown (quick unlock on and available for this database). Kept
    /// current by the session.
    public var canQuickUnlock: Bool = false
    /// Why the last attempt failed; nil when it did not (or was cancelled).
    public internal(set) var failure: UnlockFailure?

    /// Set by the session: what `cancel()` does.
    @ObservationIgnored var cancelHandler: (@MainActor () -> Void)?

    public init() {}

    /// Clears the password, the key file choice and the error (after an unlock, and on
    /// lock). The session fills a remembered key file in again; one the user chose not to
    /// remember has to be chosen again.
    public func reset() {
        password = ""
        keyFileURL = nil
        rememberKeyFile = false
        errorMessage = nil
        failure = nil
        isBusy = false
    }

    /// Shows `failure` (nil clears the message).
    func show(_ failure: UnlockFailure?) {
        self.failure = failure
        errorMessage = failure?.message
    }

    /// Cancels a running unlock.
    public func cancel() {
        if let cancelHandler { cancelHandler() } else { isBusy = false }
    }
}
