# KeePassZero plan

[Roadmap](docs/ROADMAP.md) · [Decisions](docs/DECISIONS.md) · [Backlog](docs/BACKLOG.md) · [Architecture](docs/ARCHITECTURE.md)

## Now

Updated: 2026-12-21_101407_1797844447

**Road to 1.0:** the gap list and worker waves are in [road-to-1.0](docs/work/road-to-1.0.md).
The owner wants Windows in 1.0 too; the Mac mostly needs hand checks. Since this
morning: `kpz-hwkey` with FFI (M7 Rust half), `kpz-browser` with FFI and proxy (M8
engine half and Mac wiring), engine budgets and indexed merge (M9), a security review
with its fixes, and on Windows groups, generator, attachments, tags, custom fields and
history. Wave 7 (D22-D24) added on Windows: new database, master key and database
settings, app settings and recent files, separate windows, Windows Hello quick unlock,
browser support in the UI, and packaging (portable exe and proxy with `SHA256SUMS`, Store
MSIX); a security review and its fixes followed. Wave 8 (D27) added hardware keys (YubiKey over USB HID) on the Mac and Windows, the whole-app security review with its fixes, Windows settings in
`%LOCALAPPDATA%`, release notices and user guides. Windows now needs the owner's hand checks
(`docs/WINDOWS-MANUAL-TESTS.md`), answers to question 0a, the Store account, and a look at
what [road-to-1.0](docs/work/road-to-1.0.md) still lists.

**Next checkpoint:** reliable Mac daily use with OneDrive. Use the
[manual checklist](docs/MANUAL-TESTS.md), [provider trials](docs/work/mac-daily-use.md)
and [release checklist](docs/work/mac-release.md). Local checks pass
(489 Rust plus 8 release, 14 + 61 + 166 Swift, eight fuzz targets, ad-hoc
universal Release archive). Hosted CI awaits an authorized push.

The [history privacy review](docs/work/done/release-privacy.md) covered the local
1.0 source history. Check all later changes, the release tag and the exact packages
before publication. Keep the website branch independent. A push needs approval.

1. Mac TestFlight 0.1 (3) is in beta testing in the private internal
   group. Test the upgrade from build 2. Keep France out of
   initial distribution. See the [internal beta checklist](docs/work/mac-release.md#first-mac-internal-beta).
   Enable AutoFill and run the [Finder and window checks](docs/MANUAL-TESTS.md#first-session--local-copies-only)
   with synthetic copies. Session restore and the new search layout need a
   later beta. See [desktop sessions](docs/work/done/desktop-sessions.md).
2. Run the signed [M4](docs/work/m4-mac-read.md#hand-checks-for-the-owner),
   [M5](docs/work/m5-mac-edit.md#hand-checks-for-the-owner) and
   [M6](docs/work/m6-autofill.md#hand-checks-for-the-owner) checks with synthetic files.
   Test OneDrive first. A community tester handles Touch ID.
3. Check Google Drive, Dropbox, two-device iCloud and self-hosted Nextcloud.
   Complete desktop KeePassXC fixtures for KDBX 4 defaults, custom icons and passkeys.
4. After the personal trial, tackle M7 hardware keys and M8 browser integration.
   M9 uses TestFlight and the Mac App Store only (D21).

**Windows preview.** The [native editor](docs/WINDOWS.md) reconciles encrypted
checkpoints and recognized conflict copies on unlock, during use and on save.
Both unsigned builds passed shared-folder trials with the Mac OneDrive client.
Run the [Windows checklist](docs/WINDOWS-MANUAL-TESTS.md) on hardware, especially
[locked and closed sessions](docs/WINDOWS-MANUAL-TESTS.md#locked-closed-and-conflict-copies)
with two independent clients and actual OneDrive-generated conflicts.
Mac 1.0 remains separate.

**Questions for the owner:**

0. **M8 for the Mac 1.0:** required before release, or can it follow? (Windows answers
   are D22 and D23.)
0b. **Before going public:** confirm the App Store seller identity and support
   contact plan. Keep [GitHub Pages](docs/WEBSITE.md) separate from the app
   source until an approved push. Decide whether to enable optional
   [support purchases](docs/work/support-purchase.md).
1. **Common-password list:** the strength estimate uses a hand-written list of about 700.
   A larger list from a permissively licensed source (for example SecLists, MIT) would
   catch more; it needs a download. Wanted?

## Milestones

| | Milestone | State |
|---|---|---|
| M0 | Foundation | done |
| M1 | Engine: read | built and fuzzed; CI at the first push |
| M2 | Engine: write and merge | done; CI at the first push |
| M3 | Core services and FFI | done; CI at the first push |
| M4 | Mac app: read | built; owner's hand checks pending |
| M5 | Mac app: edit | built; owner's hand checks pending |
| M6 | AutoFill extension (passwords, one-time codes, passkeys) | built (Mac); owner's hand checks pending |
| M7 | Hardware keys | Rust and FFI built with a software fake; Mac transport, UI and real-key check open |
| M8 | Browser support | built (Mac); hand checks with Chrome and Firefox open |
| M9 | 1.0 hardening and release | in progress, see [release checks](docs/work/mac-release.md) |

The [iPhone beta](docs/work/done/iphone-editing.md) is in internal TestFlight as 0.1 (5).
Run the [device checks](docs/IPHONE-MANUAL-TESTS.md) for saves, recovery, OneDrive, Face ID and AutoFill.
iPad and additional features remain in the [backlog](docs/BACKLOG.md#after-10).
The [Linux AppImage](docs/work/linux.md) and [static terminal](docs/work/static-terminal.md)
passed [continuous Nextcloud sharing](docs/work/done/linux-nextcloud-desktop.md) and
[shared-folder OneDrive](docs/work/done/linux-onedrive.md) trials. Check sleep,
screen lock, separate OneDrive clients and x86-64 FUSE in the [checklist](docs/LINUX-MANUAL-TESTS.md).

## Open design items

Each is described in [docs/BACKLOG.md](docs/BACKLOG.md) and must be settled by the
milestone named there:
the AutoFill extension's memory limit on iPhone (measured and set for the Mac in M6), cloud storage through file providers (built in
M5; the provider tests in the backlog item are the hand checks), installing the browser manifest from the
sandbox (before M8), the hardware-key transport on the Mac (before M7).

## Known problems

- Linux Clippy with the Windows UI enabled reports unused Win32-only helpers.
  Lint each native UI on its target. The portable Windows tests run on Linux.

- Investigate intermittent Windows browser pairing and named pipe timeouts in
  full VM runs. All passed in isolation. See [results](docs/work/done/desktop-sessions.md).

- Open security items from the M2 and M3 reviews (details there): KDF cost of a hostile file
  confirmed in the extension (M6; the app asks since M4). Model parse and serialize still
  recurse, bounded by the 128-level group limit; a tree built by hand can still overflow
  on drop.
- Hardware keys: where the response enters the composite key is a belief until checked
  against a KeePassXC YubiKey database (docs/work/m7-hwkey.md).
- Browser: 12 protocol details are guesses until checked against the real extension
  (docs/work/m8-browser.md). `crypto_box` 0.9 adds a second `cipher` generation.

- Merging stops for conflicting recycle bins, unsupported attachment references or
  extensions that cannot be preserved. Keep both files for manual resolution. Equal
  modification times favor the merge destination (disk on Windows).
- The gzip encoder's internal window is not wiped after a save (`flate2` keeps it).
- A group deleted in another app comes back after a merge if that app does not record
  the group's contents as deleted (safe by design). KeePassXC records them; KeePass 2.x
  is unchecked (needs Windows or Mono).
- Two copies that change one entry in the same second produce two versions with one
  time after a merge (a true tie; KeePassXC warns about such ties too).

- Conventions in [docs/KDBX.md](docs/KDBX.md) not yet checked in desktop apps: passkeys, extra
  URLs, browser-extension data, favourites (before M5/M6/M8), and the hardware-key
  challenge-response (before M7). One-time codes and references are verified.
- Recheck unmaintained build/test dependencies before release. Local checkers
  installed under the ignored `target/release-tools/bin` directory.
- A cancelled Argon2 run finishes in the background before its key copy is wiped
  (documented limit). A search in the core cannot be cancelled (a lock makes the vault
  refuse further reads).
- M6 gaps: no password saving from AutoFill on the Mac (no macOS API); the extension's
  bookmarks need one open of each database in a signed build; a passkey whose sheet
  closes mid-save stays in the file without the site knowing.
- M5 checks remain for sandboxed file replacement, backups and cloud providers.
  A writer that ignores file coordination can still change a file between the
  last check and replacement.
- Mac app gaps: package tests do not run
  through `xcodebuild test` (use `swift test` per package); headless snapshots cannot
  draw toolbars, the settings tab bar or the sidebar's vibrancy.
- Still plain in RAM: group names, tags, field names, snapshot strings, one-time codes on
  their way to Swift; UniFFI buffers and Swift copies are not wiped (SECURITY_DESIGN.md).
- Private vulnerability reporting may not be enabled on the GitHub repository yet;
  SECURITY.md points to it.

## Ideas

Kept in [docs/BACKLOG.md](docs/BACKLOG.md).
