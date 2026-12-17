// Quick unlock storage (D13, D20 in docs/work/m4-mac-read.md). The blob is produced and
// consumed by the core; this layer only keeps it, encrypted to a Secure Enclave key bound to
// the current biometric set, and gives it back after Touch ID.

import Foundation
import Synchronization

/// Keeps one opaque quick-unlock blob per database id.
public protocol QuickUnlockStore: Sendable {
    /// False when quick unlock cannot work here: no Secure Enclave, no biometrics enrolled,
    /// or a build without a signing team (the keychain refuses).
    var isAvailable: Bool { get }

    /// Stores (or replaces) the blob for `id`.
    func store(blob: Data, for id: UUID) throws

    /// Asks for biometrics with `reason` shown in the prompt, then returns the blob.
    /// Throws `PlatformError.notFound`, `.cancelled` or `.unavailable`.
    func load(for id: UUID, reason: String) async throws -> Data

    /// Removes the blob for `id`; no error when there is none.
    func remove(for id: UUID) throws
}

/// The real store: ECIES to a Secure Enclave P-256 key (biometry current set), blob in the
/// data-protection keychain, this device only.
public final class SecureEnclaveQuickUnlockStore: QuickUnlockStore {
    /// Keychain service name for the items.
    public let service: String

    public init(service: String = "KeePassZero.QuickUnlock") {
        self.service = service
    }

    public var isAvailable: Bool {
        // TODO(wave1): Secure Enclave present, LAContext.canEvaluatePolicy(biometrics), and a
        // probe that the keychain accepts items (fails without a team: report false).
        false
    }

    public func store(blob: Data, for id: UUID) throws {
        // TODO(wave1): SecKeyCreateRandomKey in the Secure Enclave with .biometryCurrentSet,
        // SecKeyCreateEncryptedData(.eciesEncryptionCofactorVariableIVX963SHA256AESGCM),
        // kSecUseDataProtectionKeychain, kSecAttrAccessibleWhenUnlockedThisDeviceOnly.
        throw PlatformError.unavailable
    }

    public func load(for id: UUID, reason: String) async throws -> Data {
        // TODO(wave1): LAContext with reason, decrypt with the enclave key.
        throw PlatformError.unavailable
    }

    public func remove(for id: UUID) throws {
        // TODO(wave1): delete key and blob items.
    }
}

/// A store in memory for tests and previews. No prompt; `isAvailable` is settable.
public final class InMemoryQuickUnlockStore: QuickUnlockStore {
    private let state: Mutex<(available: Bool, blobs: [UUID: Data])>

    public init(isAvailable: Bool = true) {
        state = Mutex((isAvailable, [:]))
    }

    public var isAvailable: Bool {
        get { state.withLock { $0.available } }
    }

    /// Changes availability (to test the "unavailable" paths).
    public func setAvailable(_ available: Bool) {
        state.withLock { $0.available = available }
    }

    public func store(blob: Data, for id: UUID) throws {
        try state.withLock {
            guard $0.available else { throw PlatformError.unavailable }
            $0.blobs[id] = blob
        }
    }

    public func load(for id: UUID, reason: String) async throws -> Data {
        try state.withLock {
            guard $0.available else { throw PlatformError.unavailable }
            guard let blob = $0.blobs[id] else { throw PlatformError.notFound }
            return blob
        }
    }

    public func remove(for id: UUID) throws {
        _ = state.withLock { $0.blobs.removeValue(forKey: id) }
    }
}
