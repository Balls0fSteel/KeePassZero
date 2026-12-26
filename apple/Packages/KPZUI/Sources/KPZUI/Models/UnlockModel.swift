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
    /// Set when the file asks for an unusually expensive key derivation: the form asks the
    /// user before running it (`DatabaseSession.approveUnusualCost()` or
    /// `declineUnusualCost()`). A hostile file can ask for an hour or 4 GiB.
    public internal(set) var unusualCost: UnusualKdfCost?
    /// The confirmed attempt is a quick unlock.
    @ObservationIgnored var unusualCostIsQuick = false

    /// Set by the session: what `cancel()` does.
    @ObservationIgnored var cancelHandler: (@MainActor () -> Void)?

    /// "Use a hardware key" (M7): off by default, pre-set for a database remembered as
    /// using one.
    public let hardwareKey: HardwareKeyChoice
    /// True while the hardware key is being asked (the user may need to touch it).
    public internal(set) var isWaitingForKey = false

    /// The form lets the user choose a key file (and a hardware key on the Mac). AutoFill's does
    /// not: it uses the key file remembered in the app.
    private let choosesKeys: Bool

    public init(hardwareKeys: HardwareKeyService? = nil, choosesKeys: Bool = true) {
        self.choosesKeys = choosesKeys
        hardwareKey = HardwareKeyChoice(service: hardwareKeys)
    }

    /// Clears the password, the key file choice and the error (after an unlock, and on
    /// lock). The session fills a remembered key file in again; one the user chose not to
    /// remember has to be chosen again.
    public func reset() {
        password = ""
        keyFileURL = nil
        rememberKeyFile = false
        errorMessage = nil
        failure = nil
        unusualCost = nil
        isBusy = false
        isWaitingForKey = false
        hardwareKey.reset()
    }

    /// Shows `failure` (nil clears the message).
    func show(_ failure: UnlockFailure?) {
        self.failure = failure
        // Most databases have no key file: name one only when it was part of the attempt.
        guard failure == .wrongKey, choosesKeys, keyFileURL == nil, !hardwareKey.isOn else {
            errorMessage = failure?.message
            return
        }
        #if os(macOS)
            errorMessage = String(
                localized: "Wrong password. If this database needs a key file or a hardware key, choose it below.", bundle: .module)
        #else
            errorMessage = String(
                localized: "Wrong password. If this database needs a key file, choose it below.", bundle: .module)
        #endif
    }

    /// Cancels a running unlock.
    public func cancel() {
        if let cancelHandler { cancelHandler() } else { isBusy = false }
    }
}

/// An unusual KDF cost in words the unlock form shows (no secret: header parameters only).
public struct UnusualKdfCost: Sendable, Equatable {
    /// Argon2 memory in bytes; 0 for AES-KDF.
    public var memoryBytes: UInt64
    /// AES-KDF rounds or Argon2 passes.
    public var rounds: UInt64
    /// True for Argon2 (memory and passes), false for AES-KDF (rounds).
    public var isArgon2: Bool
    /// What the user approves; a different cost asks again.
    var key: String

    /// The explanation under the question.
    public var message: String {
        if isArgon2 {
            let memory = ByteCountFormatter.string(
                fromByteCount: Int64(clamping: memoryBytes), countStyle: .memory)
            return String(
                localized: "This database asks for \(memory) of memory and \(rounds) passes to unlock. That can take minutes and slow down this Mac. A database you made yourself may use such settings; a file from someone else may be trying to stall the app.",
                bundle: .module)
        }
        return String(
            localized: "This database asks for \(rounds) rounds of key derivation to unlock. That can take minutes. A database you made yourself may use such settings; a file from someone else may be trying to stall the app.",
            bundle: .module)
    }
}
