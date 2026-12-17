// One open database: one tab (D8). Locked, unlocking (KDF running) or unlocked.

import Foundation
import KPZCore
import Observation

/// The state of one database tab.
public enum SessionState: Sendable, Equatable {
    /// Shows the unlock form.
    case locked
    /// The key derivation is running; can be cancelled.
    case unlocking
    /// Shows the library.
    case unlocked
}

/// One database in one tab. Locking never closes the tab (UX.md).
@MainActor
@Observable
public final class DatabaseSession: Identifiable {
    /// Same as the recent-list id for this file.
    public let id: UUID
    /// Tab title: the database name or the file name.
    public var displayName: String
    public private(set) var state: SessionState = .locked
    /// The unlock form's state.
    public let unlockForm: UnlockModel
    /// The library while unlocked; nil while locked.
    public private(set) var library: LibraryModel?

    public init(id: UUID = UUID(), displayName: String) {
        self.id = id
        self.displayName = displayName
        self.unlockForm = UnlockModel()
    }

    /// Opens the database with a password and optional key file. Runs the KDF off the main
    /// actor; state goes locked -> unlocking -> unlocked, or back to locked with an error in
    /// `unlockForm.errorMessage`.
    public func unlock(password: String, keyFile: URL?) async {
        // TODO(wave1): read the file (FileReader), read the key file, Vault.open on a
        // background actor with a CancelToken, build LibraryModel; map VaultError to text.
        state = .unlocking
        state = .locked
    }

    /// Cancels a running unlock (the CancelToken).
    public func cancelUnlock() {
        // TODO(wave1): cancel the token; state back to locked.
        if state == .unlocking { state = .locked }
    }

    /// Drops the vault and every decrypted value; shows the unlock form again.
    public func lock() {
        // TODO(wave1): vault.lock(), clear clipboard if ours.
        library = nil
        state = .locked
    }
}
