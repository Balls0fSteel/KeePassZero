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
    /// Touch ID button shown (quick unlock on and available for this database).
    public var canQuickUnlock: Bool = false

    public init() {}

    /// Clears the password and the error (after an attempt, and on lock).
    public func reset() {
        password = ""
        errorMessage = nil
        isBusy = false
    }

    /// Cancels a running unlock.
    public func cancel() {
        // TODO(wave1): forward to the session's cancelUnlock().
        isBusy = false
    }
}
