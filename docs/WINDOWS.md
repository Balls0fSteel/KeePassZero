# KeePassZero for Windows • editing preview

Use a disposable copy of a [synthetic test database](../tests/fixtures/MANIFEST.md).
This is an unsigned development executable. Use ARM64 on Windows on Arm and x64
on Intel or AMD machines. The app edits one database at a time.
Start with the [Windows manual checklist](WINDOWS-MANUAL-TESTS.md). The Mac release process is unchanged.

## Try it

1. Choose **Open database…** (Ctrl+O) and select a KDBX file.
2. Enter the master password, add a key file if required, and choose **Unlock**
   or press Enter in the password field. A blank password with a key file means
   key-file-only access. Cancel stops waiting for an unlock.
3. Choose a group on the left. The entry list includes its subgroups. Use
   Ctrl+F to search. Select an entry to see its username and website.
4. Use the copy buttons for a username, password or time-based code. A password
   is fetched on demand. Copied text expires after 30 seconds if still owned by
   this window. Windows history and sync exclusion is requested before copying.
   Other clipboard utilities may still capture text.
5. Press Ctrl+L or Escape to lock. Minimizing, session lock or disconnect,
   suspend and five minutes without input also trigger locking. Lock before
   opening another file. Unlock again to reload changes made elsewhere.

## Editing

Choose **New entry** (Ctrl+N) in the selected group or **Edit** (Ctrl+E).
Edit the title, username, website, password and notes. Protected non-password
fields are disabled. The masked password box accepts a replacement only.
Leave it blank to keep the current password. **Cancel edit** discards changes.
Ctrl+S saves to the open file. Writing uses KDBX 4.1 and editing a 3.1 file
requires upgrade consent. Declining leaves it untouched.

Saving encrypts a snapshot, stages a verified pending file, checks the
source version, verifies the temporary file and previous-version backup,
and calls ReplaceFileW. The client checks the resulting contents before
retiring the pending file. A successful save confirms local storage only.

## Automatic merging on save

If the file changed on disk, Windows opens that revision with the current
credentials and checks the database root and key derivation limits. It merges
the local snapshot into the disk version, preserving disk encryption settings,
then verifies the result and retries replacement once against that exact revision.
Independent entries combine. The latest whole entry wins and equal timestamps
favor the disk version. History limits apply. Moves and recorded deletions
follow the [core merge rules](SECURITY_DESIGN.md#saving-d11).

When the merged entry lacks the edited values, a separate local draft stays
in **Recover…**. If the file is missing, credentials or identity differ, merging
is unsafe or the file changes again, inspect the pending draft and the disk
copy. Windows waits up to two seconds for a cooperating writer. Another
program can race the last check.

## Changes arriving after a save

After a successful save, keep the database open and unlocked on the entry
list. KeePassZero watches that file in the local OneDrive folder or any
other folder. The provider handles syncing. No account connection is used
by KeePassZero. The monitor checks file metadata every two seconds and
content at least every 30 seconds. It waits for the same changed contents
twice before merging. A byte-identical download causes no update.

- **Updated from disk** means the incoming database already contained the
  local changes. The view refreshes without writing another file.
- **Merged changes from disk** means the incoming file was missing local
  data. Windows backed up the incoming version and verified the combined save.
- If the last edited entry loses values, **Recover…** retains the preceding
  encrypted local file. If the file stays unavailable for three checks, or
  merging fails, Windows tries to preserve the local copy and locks. Check
  the recovery notice before continuing.

A change detected while editing waits for Save or Cancel edit. Saving uses
the latest disk revision. Cancel resumes the check. A lock stops monitoring
and lets an in-progress merge finish without reopening the session. A new
unlock reads disk and monitoring starts again after the next save. No
monitor runs in recovery, while locked, or after exit. Separate provider
conflict files require manual comparison.

## Recovery

Lock and choose **Recover…**. The default folder is
`%LOCALAPPDATA%\KeePassZero\Backups`. Sort by modification time.

- `kpz-backup-*.bak` holds previous encrypted versions. Successful replacement
  triggers rotation to ten per source path. A failed replacement can leave an
  extra backup.
- `pending-*.bak` holds encrypted edits from a conflict, interrupted save or
  unfinished edit on lock or close. Lock clears the interface immediately
  while a private worker finishes staging. Closing waits for that work. The app
  does not save every keystroke. A crash before staging can lose changes.

Unlock a copy with its original password and key file as applicable.
Browse it read-only and use **Save recovered copy…** with a fresh .kdbx
name on local NTFS. New files require hard links. Reopen the export and
compare with the current database before reconciling changes. Export leaves
the backup in place. Remove stale pending files manually only after verification.

If backup storage fails, a verified draft may be available only in memory.
Export it before quitting. If preparation or encryption fails before a
verified draft exists, the app still locks and clears the edit. **Draft may
be lost** means you should check the last saved file and **Recover…**.
There is no plaintext fallback.

## Build and test

Use the Windows MSVC Rust toolchain with the Visual C++ build tools and Windows
SDK. Run from the repository root in PowerShell.

```powershell
$env:CARGO_INCREMENTAL = "0"
cargo build --locked --release -p kpz-ffi --features windows-ui --bin keepasszero-windows
cargo test --locked -p kpz-ffi --features windows-ui --bin keepasszero-windows
.\target\release\keepasszero-windows.exe
```

For a build intended to leave the machine, use a fresh PowerShell session and
set `$env:CARGO_ENCODED_RUSTFLAGS = "--remap-path-prefix=$env:USERPROFILE=build"`
before compiling. Inspect the resulting binaries for personal paths. Keep
debug symbols private.

The native control test requires a logged-in Windows desktop. It creates a
hidden window without sending input to another app or changing the clipboard.
CI runs noninteractive session, store, crash policy and save tests and builds
the executable. Run the full client tests on a logged-in desktop as above.

## Boundaries

Databases are limited to 512 MiB and key files to 16 MiB. The preview refuses
unusual KDF costs and Argon2 above 512 MiB. Native edit controls and the OS
clipboard can retain copies outside Rust's wiping guarantees. Clearing the
clipboard is best effort when another program holds it open. Use test data.

Group management, deletion, attachment editing, multiple tabs, Windows Hello,
browser integration and signed packaging remain open. No Windows release
date or distribution channel has been selected.
