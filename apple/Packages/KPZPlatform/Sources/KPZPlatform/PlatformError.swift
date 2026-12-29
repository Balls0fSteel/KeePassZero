// Errors from the platform layer. Static cases only: no paths, names or values (hard rule 4).

import Foundation

/// A failure in an operating-system service. The cases carry no paths, names or values, so
/// an error can be logged or shown without exposing a secret. The one payload,
/// `fileChanged`'s snapshot, holds encrypted file bytes and prints as redacted.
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
    /// A save found that the file changed since it was read. Nothing was written; the
    /// snapshot holds the newer bytes and identity (read in the same coordinated write), so
    /// the caller can merge them and save again with `snapshot.identity` as expected.
    case fileChanged(FileSnapshot)
    /// The file to save over is gone (deleted or moved away since it was read).
    case fileMissing
    /// `DatabaseFileWriter.create` found a file already at the target; nothing replaced it.
    case fileExists
    /// A save failed at `step`; the original file is untouched unless the step is
    /// `.replace`, which the system performs atomically.
    case writeFailed(SaveStep)
    /// A save or its backup found no room on the disk; the original file is untouched.
    case diskFull
    /// The bytes read back from disk did not pass the caller's verification; nothing was
    /// replaced.
    case verifyFailed
}
