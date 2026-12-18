// Why a file may not be written: the file itself refuses (locked in Finder, no write
// permission) or only this process was given read access (a sandbox grant made read-only,
// as the M4 app's bookmarks were). The second is fixed by choosing the file again; the
// first is not.

import Foundation

/// What this process may do with a file, as far as writing goes.
public enum FileWriteAccess: Sendable, Equatable {
    /// The file may be written.
    case writable
    /// The file refuses writes for everyone: locked (Finder's Locked, `uchg`/`schg`) or
    /// without write permission for this user.
    case lockedFile
    /// The file accepts writes, but this process was given read access only.
    case readOnlyGrant

    /// Looks at the file at `url`; call with its security-scoped access open. A file that
    /// cannot be looked at counts as `.lockedFile` (choosing it again would not help).
    public static func of(_ url: URL) -> FileWriteAccess {
        let path = url.path
        if FileManager.default.isWritableFile(atPath: path) { return .writable }
        var info = stat()
        guard stat(path, &info) == 0 else { return .lockedFile }
        if info.st_flags & UInt32(UF_IMMUTABLE | SF_IMMUTABLE) != 0 { return .lockedFile }
        let mode = info.st_mode
        let writableByPermissions: Bool
        if info.st_uid == getuid() {
            writableByPermissions = mode & S_IWUSR != 0
        } else if info.st_gid == getgid() {
            writableByPermissions = mode & S_IWGRP != 0
        } else {
            writableByPermissions = mode & S_IWOTH != 0
        }
        return writableByPermissions ? .readOnlyGrant : .lockedFile
    }
}
