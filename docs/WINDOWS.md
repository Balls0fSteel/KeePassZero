# KeePassZero for Windows • read-only preview

Use a disposable copy of a [synthetic test database](../tests/fixtures/MANIFEST.md).
This is an unsigned development executable. Use ARM64 on Windows on Arm and x64
on Intel or AMD machines. The app opens a single database and does not write
to it. The Mac release process is unchanged.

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
CI runs the session tests and builds the executable. The Windows bindings and
Win32 calls are confined to the optional executable in the FFI package.

## Manual acceptance

- [ ] Check the two synthetic copies in the [Mac checklist](MANUAL-TESTS.md).
  Try a wrong password, cancel an unlock and retry. Confirm a password plus
  key file and a key-only file work with their matching test credentials.
- [ ] Resize the window, change system scaling, and check Tab, Shift+Tab,
  arrow keys, Enter, Narrator and high contrast. Check long and non-Latin names.
- [ ] Filter by group, search, clear the search and select a different entry.
  Check username, resolved password and time-based code against KeePassXC.
- [ ] Test expiry with synthetic text. Replace a copied value with unrelated
  text before expiry and confirm the replacement remains. Check Win+V history,
  lock and exit. Check again with clipboard sync enabled in a test account.
- [ ] Minimize, sleep, switch accounts and lock Windows during use and during
  unlock. Verify the list, search and password field clear. Idle for five
  minutes and confirm a fresh unlock is required.
- [ ] Compare the source file before and after the trial. A provider may
  download a cloud file. The database contents must remain unchanged.

## Boundaries

Databases are limited to 512 MiB and key files to 16 MiB. The preview refuses
unusual KDF costs and Argon2 above 512 MiB. Native edit controls and the OS
clipboard can retain copies outside Rust's wiping guarantees. Clearing the
clipboard is best effort when another program holds it open. Use test data.

Editing, verified replacement and recovery, multiple tabs, Windows Hello,
browser integration, signed packaging and Windows distribution remain open.
Do not enable writes until Windows replacement, backup, conflict and recovery
tests pass. No Windows release date or distribution channel has been selected.
