// The Secure Enclave store's paths that need no enclave and no user: error mapping,
// metadata, and the clean "unavailable" path of a build without a signing team.

import Foundation
import Testing

@testable import KPZPlatform

#if canImport(LocalAuthentication)
    import LocalAuthentication
    import Security

    @Test func keychainStatusMapping() {
        typealias Store = SecureEnclaveQuickUnlockStore
        #expect(Store.map(errSecItemNotFound) == .notFound)
        #expect(Store.map(errSecUserCanceled) == .cancelled)
        #expect(Store.map(errSecAuthFailed) == .authenticationFailed)
        #expect(Store.map(errSecMissingEntitlement) == .unavailable)
        #expect(Store.map(errSecParam) == .keychainFailed)
        #expect(Store.availability(probeStatus: errSecItemNotFound) == .available)
        #expect(Store.availability(probeStatus: errSecSuccess) == .available)
        #expect(Store.availability(probeStatus: errSecMissingEntitlement) == .missingEntitlement)
        #expect(Store.availability(probeStatus: errSecIO) == .keychainError)
    }

    @Test func errorMapping() {
        typealias Store = SecureEnclaveQuickUnlockStore
        #expect(Store.map(LAError(.userCancel)) == .cancelled)
        #expect(Store.map(LAError(.systemCancel)) == .cancelled)
        #expect(Store.map(LAError(.authenticationFailed)) == .authenticationFailed)
        #expect(Store.map(LAError(.biometryLockout)) == .unavailable)
        #expect(Store.map(LAError(.biometryNotEnrolled)) == .unavailable)
        #expect(
            Store.map(NSError(domain: NSOSStatusErrorDomain, code: Int(errSecUserCanceled)))
                == .cancelled)
        #expect(Store.map(NSError(domain: "other", code: 1)) == .keychainFailed)
        #expect(Store.map(nil as Unmanaged<CFError>?) == .keychainFailed)
    }

    @Test func metadataRoundTrip() throws {
        typealias Store = SecureEnclaveQuickUnlockStore
        let metadata = Store.StoredMetadata(storedAt: Date(timeIntervalSince1970: 1_700_000_000))
        let data = try Store.encodeMetadata(metadata)
        #expect(try Store.decodeMetadata(data) == metadata)
        #expect(throws: PlatformError.keychainFailed) { try Store.decodeMetadata(Data("x".utf8)) }
    }

    /// On a Mac without Touch ID, or in a build without a team (the test runner has
    /// none), the store says so and every call fails cleanly. Where it is available (a
    /// signed build on a Mac with Touch ID) this only checks that nothing is stored.
    @Test func secureEnclaveStoreUnavailablePathIsClean() async throws {
        let store = SecureEnclaveQuickUnlockStore(service: "KeePassZero.Tests.\(UUID())")
        let id = UUID()
        #expect(try store.storedDate(for: id) == nil)
        try store.remove(for: id)
        guard !store.isAvailable else { return }
        #expect(store.availability != .available)
        #expect(throws: PlatformError.unavailable) {
            try store.store(blob: Data("sentinel".utf8), for: id)
        }
        await #expect(throws: PlatformError.unavailable) {
            try await store.load(for: id, reason: "test")
        }
        #expect(!store.isExpired(for: id, maxAge: 1))
    }
#endif
