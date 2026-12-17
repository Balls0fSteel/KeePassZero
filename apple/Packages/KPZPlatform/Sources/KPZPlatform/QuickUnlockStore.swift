// Quick unlock storage (D13, D20). The blob is produced and consumed by the core; this
// layer only keeps it, encrypted to a Secure Enclave key bound to the current biometric
// set, and gives it back after Touch ID.

import Foundation
import Synchronization

/// Keeps one opaque quick-unlock blob per database id.
public protocol QuickUnlockStore: Sendable {
    /// False when quick unlock cannot work here: no Secure Enclave, no biometrics enrolled,
    /// or a build without a signing team (the keychain refuses).
    var isAvailable: Bool { get }

    /// Stores (or replaces) the blob for `id`. Throws `PlatformError.unavailable` when
    /// `isAvailable` is false.
    func store(blob: Data, for id: UUID) throws

    /// Asks for biometrics with `reason` shown in the prompt, then returns the blob.
    /// Throws `PlatformError.notFound` (nothing stored, or the biometric set changed and
    /// the key is gone), `.cancelled`, `.authenticationFailed` or `.unavailable`.
    func load(for id: UUID, reason: String) async throws -> Data

    /// Removes the blob for `id`; no error when there is none.
    func remove(for id: UUID) throws

    /// When the blob for `id` was stored, or nil when there is none. No prompt. Callers
    /// enforce the expiry with it (D20: `AppSettings.quickUnlockMaxAge` after the last full
    /// unlock, which is when the blob is stored).
    func storedDate(for id: UUID) throws -> Date?
}

extension QuickUnlockStore {
    /// True when the blob for `id` is older than `maxAge` at `now`, or its date cannot be
    /// read. False when nothing is stored.
    public func isExpired(for id: UUID, maxAge: TimeInterval, now: Date = .now) -> Bool {
        do {
            guard let stored = try storedDate(for: id) else { return false }
            // A date in the future (clock turned back) counts as expired too.
            return now.timeIntervalSince(stored) > maxAge || stored > now.addingTimeInterval(300)
        } catch {
            return true
        }
    }
}

/// Why quick unlock is or is not available (for the settings and the hand check).
public enum QuickUnlockAvailability: Sendable, Equatable {
    case available
    /// No Secure Enclave on this device.
    case noSecureEnclave
    /// No biometric sensor, none paired, or none enrolled, or biometrics locked out.
    case noBiometrics
    /// The keychain refuses this build: it was signed without a team
    /// (errSecMissingEntitlement). Set the team in `apple/Config/Local.xcconfig`.
    case missingEntitlement
    /// The keychain reported another error.
    case keychainError
}

#if canImport(LocalAuthentication) && canImport(CryptoKit)
    import CryptoKit
    import LocalAuthentication
    import Security

    /// The real store: ECIES to a Secure Enclave P-256 key (biometry current set), blob in
    /// the data-protection keychain, this device only.
    ///
    /// Per database id there are two keychain items: the private key (tag
    /// `<service>.key.<id>`, in the Secure Enclave, usable only after biometrics) and a
    /// generic password (service `<service>`, account `<id>`) holding the ciphertext and,
    /// in its generic attribute, the date it was stored.
    public final class SecureEnclaveQuickUnlockStore: QuickUnlockStore {
        /// Keychain service name for the items.
        public let service: String
        private let now: @Sendable () -> Date
        /// The entitlement probe, once per instance (the entitlement does not change while
        /// the process runs).
        private let entitlementProbe = Mutex<QuickUnlockAvailability?>(nil)

        static let algorithm = SecKeyAlgorithm.eciesEncryptionCofactorVariableIVX963SHA256AESGCM

        public init(
            service: String = "KeePassZero.QuickUnlock", now: @escaping @Sendable () -> Date = {
                .now
            }
        ) {
            self.service = service
            self.now = now
        }

        public var isAvailable: Bool { availability == .available }

        /// The reason behind `isAvailable`.
        public var availability: QuickUnlockAvailability {
            guard SecureEnclave.isAvailable else { return .noSecureEnclave }
            var error: NSError?
            guard
                LAContext().canEvaluatePolicy(
                    .deviceOwnerAuthenticationWithBiometrics, error: &error)
            else { return .noBiometrics }
            return keychainAvailability()
        }

        public func store(blob: Data, for id: UUID) throws {
            guard isAvailable else { throw PlatformError.unavailable }
            try remove(for: id)
            let privateKey = try createKey(for: id)
            do {
                guard let publicKey = SecKeyCopyPublicKey(privateKey),
                    SecKeyIsAlgorithmSupported(publicKey, .encrypt, Self.algorithm)
                else { throw PlatformError.keychainFailed }
                var cfError: Unmanaged<CFError>?
                guard
                    let sealed = SecKeyCreateEncryptedData(
                        publicKey, Self.algorithm, blob as CFData, &cfError) as Data?
                else { throw Self.map(cfError) }
                let metadata = try Self.encodeMetadata(StoredMetadata(storedAt: now()))
                var item = blobQuery(for: id)
                item[kSecAttrAccessible as String] = kSecAttrAccessibleWhenUnlockedThisDeviceOnly
                item[kSecAttrSynchronizable as String] = kCFBooleanFalse
                item[kSecAttrLabel as String] = "KeePassZero quick unlock"
                item[kSecAttrGeneric as String] = metadata
                item[kSecValueData as String] = sealed
                let status = SecItemAdd(item as CFDictionary, nil)
                guard status == errSecSuccess else { throw Self.map(status) }
            } catch {
                try? remove(for: id)
                throw error
            }
        }

        public func load(for id: UUID, reason: String) async throws -> Data {
            guard isAvailable else { throw PlatformError.unavailable }
            let sealed = try readSealed(for: id)
            // The prompt blocks the calling thread until the user answers: keep it off the
            // main actor.
            return try await withCheckedThrowingContinuation { continuation in
                DispatchQueue.global(qos: .userInitiated).async {
                    continuation.resume(
                        with: Result {
                            try self.decrypt(sealed, for: id, reason: reason)
                        }.mapError { $0 as? PlatformError ?? .keychainFailed })
                }
            }
        }

        public func remove(for id: UUID) throws {
            let statuses = [
                SecItemDelete(blobQuery(for: id) as CFDictionary),
                SecItemDelete(keyQuery(for: id) as CFDictionary),
            ]
            // Without the entitlement nothing can have been stored: nothing to remove.
            let harmless = [errSecSuccess, errSecItemNotFound, errSecMissingEntitlement]
            for status in statuses where !harmless.contains(status) {
                throw Self.map(status)
            }
        }

        public func storedDate(for id: UUID) throws -> Date? {
            var query = blobQuery(for: id)
            query[kSecMatchLimit as String] = kSecMatchLimitOne
            query[kSecReturnAttributes as String] = true
            var result: CFTypeRef?
            let status = SecItemCopyMatching(query as CFDictionary, &result)
            if status == errSecItemNotFound || status == errSecMissingEntitlement { return nil }
            guard status == errSecSuccess else { throw Self.map(status) }
            guard let attributes = result as? [String: Any],
                let data = attributes[kSecAttrGeneric as String] as? Data
            else { throw PlatformError.keychainFailed }
            return try Self.decodeMetadata(data).storedAt
        }

        // MARK: - Keychain items

        private func keyTag(for id: UUID) -> Data {
            Data("\(service).key.\(id.uuidString)".utf8)
        }

        private func keyQuery(for id: UUID) -> [String: Any] {
            [
                kSecClass as String: kSecClassKey,
                kSecAttrKeyClass as String: kSecAttrKeyClassPrivate,
                kSecAttrApplicationTag as String: keyTag(for: id),
                kSecUseDataProtectionKeychain as String: true,
            ]
        }

        private func blobQuery(for id: UUID) -> [String: Any] {
            [
                kSecClass as String: kSecClassGenericPassword,
                kSecAttrService as String: service,
                kSecAttrAccount as String: id.uuidString,
                kSecUseDataProtectionKeychain as String: true,
            ]
        }

        private func createKey(for id: UUID) throws -> SecKey {
            var cfError: Unmanaged<CFError>?
            guard
                let access = SecAccessControlCreateWithFlags(
                    nil, kSecAttrAccessibleWhenUnlockedThisDeviceOnly,
                    [.privateKeyUsage, .biometryCurrentSet], &cfError)
            else { throw Self.map(cfError) }
            let attributes: [String: Any] = [
                kSecAttrKeyType as String: kSecAttrKeyTypeECSECPrimeRandom,
                kSecAttrKeySizeInBits as String: 256,
                kSecAttrTokenID as String: kSecAttrTokenIDSecureEnclave,
                kSecUseDataProtectionKeychain as String: true,
                kSecPrivateKeyAttrs as String: [
                    kSecAttrIsPermanent as String: true,
                    kSecAttrApplicationTag as String: keyTag(for: id),
                    kSecAttrAccessControl as String: access,
                    kSecAttrLabel as String: "KeePassZero quick unlock key",
                ] as [String: Any],
            ]
            guard let key = SecKeyCreateRandomKey(attributes as CFDictionary, &cfError) else {
                throw Self.map(cfError)
            }
            return key
        }

        private func readSealed(for id: UUID) throws -> Data {
            var query = blobQuery(for: id)
            query[kSecMatchLimit as String] = kSecMatchLimitOne
            query[kSecReturnData as String] = true
            var result: CFTypeRef?
            let status = SecItemCopyMatching(query as CFDictionary, &result)
            guard status == errSecSuccess else { throw Self.map(status) }
            guard let data = result as? Data else { throw PlatformError.keychainFailed }
            return data
        }

        /// Finds the key with a context carrying `reason`, then decrypts; the Secure
        /// Enclave asks for biometrics during the decryption.
        private func decrypt(_ sealed: Data, for id: UUID, reason: String) throws -> Data {
            let algorithm = Self.algorithm
            let context = LAContext()
            context.localizedReason = reason
            var query = keyQuery(for: id)
            query[kSecMatchLimit as String] = kSecMatchLimitOne
            query[kSecReturnRef as String] = true
            query[kSecUseAuthenticationContext as String] = context
            var result: CFTypeRef?
            let status = SecItemCopyMatching(query as CFDictionary, &result)
            guard status == errSecSuccess else { throw Self.map(status) }
            guard let result, CFGetTypeID(result) == SecKeyGetTypeID() else {
                throw PlatformError.keychainFailed
            }
            let key = result as! SecKey  // The type ID was checked above.
            guard SecKeyIsAlgorithmSupported(key, .decrypt, algorithm) else {
                throw PlatformError.keychainFailed
            }
            var cfError: Unmanaged<CFError>?
            guard
                let plain = SecKeyCreateDecryptedData(key, algorithm, sealed as CFData, &cfError)
                    as Data?
            else { throw Self.map(cfError) }
            return plain
        }

        /// Whether the data-protection keychain accepts this process. Deleting an item that
        /// does not exist answers "not found" when it does and errSecMissingEntitlement when
        /// the build has no team; nothing is written either way.
        private func keychainAvailability() -> QuickUnlockAvailability {
            if let known = entitlementProbe.withLock({ $0 }) { return known }
            let probe: [String: Any] = [
                kSecClass as String: kSecClassGenericPassword,
                kSecAttrService as String: service + ".probe",
                kSecAttrAccount as String: "probe",
                kSecUseDataProtectionKeychain as String: true,
            ]
            let answer = Self.availability(probeStatus: SecItemDelete(probe as CFDictionary))
            entitlementProbe.withLock { $0 = answer }
            return answer
        }

        // MARK: - Mapping (internal for tests)

        /// What a probe's status says about the keychain.
        static func availability(probeStatus status: OSStatus) -> QuickUnlockAvailability {
            switch status {
            case errSecSuccess, errSecItemNotFound: .available
            case errSecMissingEntitlement: .missingEntitlement
            default: .keychainError
            }
        }

        /// Maps a keychain status to a PlatformError. No data from the call is kept.
        static func map(_ status: OSStatus) -> PlatformError {
            switch status {
            case errSecItemNotFound: .notFound
            case errSecUserCanceled: .cancelled
            case errSecAuthFailed: .authenticationFailed
            case errSecMissingEntitlement, errSecNotAvailable, errSecInteractionNotAllowed:
                .unavailable
            default: .keychainFailed
            }
        }

        /// Maps a CFError from Security or LocalAuthentication to a PlatformError.
        static func map(_ error: Unmanaged<CFError>?) -> PlatformError {
            guard let error = error?.takeRetainedValue() else { return .keychainFailed }
            return map(error as Error)
        }

        static func map(_ error: any Error) -> PlatformError {
            let nsError = error as NSError
            switch nsError.domain {
            case NSOSStatusErrorDomain:
                return map(OSStatus(truncatingIfNeeded: nsError.code))
            case LAError.errorDomain:
                switch LAError.Code(rawValue: nsError.code) {
                case .userCancel, .appCancel, .systemCancel, .userFallback:
                    return .cancelled
                case .authenticationFailed:
                    return .authenticationFailed
                case .biometryNotAvailable, .biometryNotEnrolled, .biometryLockout,
                    .passcodeNotSet, .notInteractive:
                    return .unavailable
                default:
                    return .keychainFailed
                }
            default:
                return .keychainFailed
            }
        }

        // MARK: - Metadata

        struct StoredMetadata: Codable, Equatable {
            var version = 1
            var storedAt: Date
        }

        static func encodeMetadata(_ metadata: StoredMetadata) throws -> Data {
            let encoder = JSONEncoder()
            encoder.dateEncodingStrategy = .secondsSince1970
            guard let data = try? encoder.encode(metadata) else {
                throw PlatformError.keychainFailed
            }
            return data
        }

        static func decodeMetadata(_ data: Data) throws -> StoredMetadata {
            let decoder = JSONDecoder()
            decoder.dateDecodingStrategy = .secondsSince1970
            guard let metadata = try? decoder.decode(StoredMetadata.self, from: data) else {
                throw PlatformError.keychainFailed
            }
            return metadata
        }
    }
#endif

/// A store in memory for tests and previews. No prompt; `isAvailable` is settable.
public final class InMemoryQuickUnlockStore: QuickUnlockStore {
    private let state: Mutex<(available: Bool, blobs: [UUID: (blob: Data, storedAt: Date)])>
    private let now: @Sendable () -> Date

    public init(isAvailable: Bool = true, now: @escaping @Sendable () -> Date = { .now }) {
        state = Mutex((isAvailable, [:]))
        self.now = now
    }

    public var isAvailable: Bool {
        state.withLock { $0.available }
    }

    /// Changes availability (to test the "unavailable" paths).
    public func setAvailable(_ available: Bool) {
        state.withLock { $0.available = available }
    }

    public func store(blob: Data, for id: UUID) throws {
        let date = now()
        try state.withLock {
            guard $0.available else { throw PlatformError.unavailable }
            $0.blobs[id] = (blob, date)
        }
    }

    public func load(for id: UUID, reason: String) async throws -> Data {
        try state.withLock {
            guard $0.available else { throw PlatformError.unavailable }
            guard let entry = $0.blobs[id] else { throw PlatformError.notFound }
            return entry.blob
        }
    }

    public func remove(for id: UUID) throws {
        _ = state.withLock { $0.blobs.removeValue(forKey: id) }
    }

    public func storedDate(for id: UUID) throws -> Date? {
        state.withLock { $0.blobs[id]?.storedAt }
    }
}
