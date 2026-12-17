// Errors from the platform layer. Static cases only: no paths, names or values (hard rule 4).

import Foundation

/// A failure in an operating-system service. The cases carry no data, so an error can be
/// logged or shown without exposing a path, a name or a secret.
public enum PlatformError: Error, Sendable, Equatable {
    /// The bookmark could not be created or resolved.
    case bookmarkFailed
    /// The system refused access to a security-scoped resource.
    case accessDenied
    /// The file could not be read.
    case readFailed
    /// The service is not available on this device or in this build (for example quick
    /// unlock without a signing team, or without biometrics).
    case unavailable
    /// No stored item for the given id.
    case notFound
    /// The user cancelled (for example the Touch ID prompt).
    case cancelled
    /// Biometric authentication failed (the prompt gave up after failed attempts).
    case authenticationFailed
    /// The keychain or the Secure Enclave reported an error.
    case keychainFailed
    /// Not built yet (wave-0 stub).
    case notImplemented
}
