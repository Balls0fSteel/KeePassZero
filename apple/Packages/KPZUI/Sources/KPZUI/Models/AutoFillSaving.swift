// Saving from the AutoFill extension (M6; D11, SECURITY_DESIGN.md "Saving"): a new passkey
// is written with the same safe save the app uses (`DatabaseFileWriter`: coordinated,
// change check, temporary file flushed and read back, verified by the core, backup, atomic
// replace). A file changed since the extension read it is merged in and written once more.
//
// This mirrors `DatabaseEditor.runSave` without its bookkeeping: the extension makes one
// change, has no auto-save, no undo, no file watcher and no edits arriving during the save,
// so the loop needs no revision counting. The failures are the editor's `SaveFailure`.

import Foundation
import KPZCore
import KPZPlatform

/// How the extension reads and writes a database the app shared (`RecentDatabase.shared`).
protocol AutoFillFileAccess: Sendable {
    func read(_ reference: SharedFileReference) async throws -> FileSnapshot
    /// Safe save (D11) over the file `reference` names, which must still be `expected`;
    /// throws `PlatformError.fileChanged` with the newer file otherwise. On any failure the
    /// file is untouched.
    func save(
        _ data: Data, to reference: SharedFileReference, expected: FileIdentity,
        verify: @escaping @Sendable (Data) async throws -> Void, backups: BackupPolicy?
    ) async throws -> FileIdentity
}

/// The real access: the shared bookmarks, resolved relative to the app group's owner file.
/// The app makes the database's shared bookmarks read-write (`AppModel`), so the extension
/// can save through them.
struct SharedBookmarkFileAccess: AutoFillFileAccess {
    var bookmarks: BookmarkStore
    var reader: FileReader
    var owner: URL?

    func read(_ reference: SharedFileReference) async throws -> FileSnapshot {
        let reader = reader
        return try await bookmarks.withSharedAccess(to: reference, owner: owner) { url in
            try await reader.read(url)
        }
    }

    func save(
        _ data: Data, to reference: SharedFileReference, expected: FileIdentity,
        verify: @escaping @Sendable (Data) async throws -> Void, backups: BackupPolicy?
    ) async throws -> FileIdentity {
        let writer = DatabaseFileWriter(maximumSize: reader.maximumSize)
        return try await bookmarks.withSharedWriteAccess(to: reference, owner: owner) { url in
            try await writer.save(
                data: data, to: url, expected: expected, verify: verify, backups: backups)
        }
    }
}

/// Files at cloud services beside the shared bookmarks (D39).
struct CloudAutoFillAccess: AutoFillFileAccess {
    var base: any AutoFillFileAccess
    var cloud: any CloudFiles

    func read(_ reference: SharedFileReference) async throws -> FileSnapshot {
        if let url = reference.cloud { return try await cloud.read(url) }
        return try await base.read(reference)
    }

    func save(
        _ data: Data, to reference: SharedFileReference, expected: FileIdentity,
        verify: @escaping @Sendable (Data) async throws -> Void, backups: BackupPolicy?
    ) async throws -> FileIdentity {
        if let url = reference.cloud {
            return try await cloud.save(
                data, to: url, expected: expected, verify: verify, backups: backups)
        }
        return try await base.save(
            data, to: reference, expected: expected, verify: verify, backups: backups)
    }
}

/// A save failure, as the result of `AutoFillSaver.save`.
extension SaveFailure: Error {}

/// One safe save of an extension's vault.
enum AutoFillSaver {
    /// Writes `vault` over the file `reference` names, read at `identity`. When the file
    /// changed meanwhile, the newer file is merged in (refused when `mayMerge` says its key
    /// derivation is not to be run here, when it needs other credentials, or when the
    /// merge fails) and the write is tried once more. Returns the file's new identity.
    static func save(
        vault: Vault, identity: FileIdentity, reference: SharedFileReference,
        files: any AutoFillFileAccess, backups: BackupPolicy?, now: Date,
        mayMerge: @escaping @Sendable (Data) -> Bool
    ) async -> Result<FileIdentity, SaveFailure> {
        // Never upgrade a KDBX 3.1 file from here: the app asks for that (UX.md).
        // Keep the KDF seed: the app's stored Touch ID material (D20) holds the transformed
        // key for the current seed, and the extension cannot store new material (it never
        // renews what the app keeps). A new seed would make the next Touch ID unlock, here
        // and in the app, run the full KDF. The app's own saves renew the seed (D18) and
        // refresh the material.
        let options = SaveOptions(allowUpgrade: false, renewKdfSeed: false)
        var expected = identity
        for attempt in 0..<2 {
            let bytes: Data
            do {
                bytes = try await offMain { try vault.save(options: options, cancel: nil) }
            } catch VaultError.UpgradeRequired {
                return .failure(.needsUpgrade)
            } catch {
                return .failure(.writeFailed)
            }
            do {
                let saved = try await files.save(
                    bytes, to: reference, expected: expected,
                    verify: { read in
                        try await offMain { try vault.verifySaved(bytes: read, cancel: nil) }
                    },
                    backups: backups)
                return .success(saved)
            } catch PlatformError.fileChanged(let newer) {
                guard attempt == 0 else { return .failure(.writeFailed) }
                guard mayMerge(newer.data) else { return .failure(.cannotMerge) }
                let data = newer.data
                do {
                    _ = try await offMain {
                        try vault.reconcileFile(bytes: data, nowUnix: now.unixSeconds)
                    }
                } catch VaultError.WrongKey {
                    return .failure(.otherCredentials)
                } catch {
                    return .failure(.cannotMerge)  // MergeConflict, damaged, cancelled
                }
                expected = newer.identity
            } catch PlatformError.fileMissing {
                return .failure(.fileMissing)
            } catch PlatformError.accessDenied {
                return .failure(.readOnly)
            } catch let problem as CloudProblem {
                return .failure(.cloud(problem))
            } catch {
                return .failure(.writeFailed)
            }
        }
        return .failure(.writeFailed)
    }
}
