# KeePassZero plan

[Roadmap](docs/ROADMAP.md) · [Decisions](docs/DECISIONS.md) · [Backlog](docs/BACKLOG.md) · [Architecture](docs/ARCHITECTURE.md)

## Now

Updated: 2026-12-18_095314_1797583994

**State:** M6 (AutoFill extension, Mac) is built; it is done once the owner's hand checks
pass in a team-signed build. The extension fills passwords and one-time codes, signs in
with passkeys and makes new ones (stored in KeePassXC's fields, saved through the D11
path before the site hears of them), unlocks with the password or Touch ID inside a
measured memory budget, and can hand macOS the site and user names for suggestions
before unlock (opt-in). Reviews: Codex on the passkey engine (4), a blind Opus review of
the extension (8), Gemini on usability (16); all fixed. 483 Rust tests (7 more in
release), 14 + 59 + 157 Swift tests pass; the app builds headless with the extension
embedded. Details: [M6 work file](docs/work/m6-autofill.md). M5 is built too; its hand
checks and M4's are still open.

**Next steps:**

1. **Owner:** a team-signed build for M6 (unlock the development keychain when asked),
   then the M6 hand checks in the [work file](docs/work/m6-autofill.md#hand-checks-for-the-owner).
   The M5 and M4 hand checks are open too ([M5](docs/work/m5-mac-edit.md#hand-checks-for-the-owner),
   [M4](docs/work/m4-mac-read.md#hand-checks-for-the-owner)); Touch ID waits for a
   community tester.
2. Then M7, hardware keys (the transport on the Mac is its first design item).
3. Make fixtures with KeePassXC's desktop app: KDBX 4 defaults, custom icons, passkeys.

**Questions for the owner:**

1. **Distribution:** Mac App Store and TestFlight, signed direct download, or both? The
   store needs no notarization and iOS needs the store anyway. Needed by M9. Settled
   (2026-12-18): releases use a designated developer team. The account
   holder appears as seller. The team ID stays in the untracked `Local.xcconfig`. Pick that team before the first release: quick-unlock keychain
   items belong to the signing team, so changing it later turns Touch ID off for users
   until they unlock with the password again.
2. **Commit dates** carry the local UTC offset. Keep that, or commit in UTC in this repo?
3. **Common-password list:** the strength estimate uses a hand-written list of about 700.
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
| M7 | Hardware keys | |
| M8 | Browser support | |
| M9 | 1.0 hardening and release | |

After 1.0: iPhone and iPad, then the [backlog](docs/BACKLOG.md#after-10).

## Open design items

Each is described in [docs/BACKLOG.md](docs/BACKLOG.md) and must be settled by the
milestone named there:
the AutoFill extension's memory limit on iPhone (measured and set for the Mac in M6), cloud storage through file providers (built in
M5; the provider tests in the backlog item are the hand checks), installing the browser manifest from the
sandbox (before M8), the hardware-key transport on the Mac (before M7).

## Known problems

- Open security items from the M2 and M3 reviews (details there): KDF cost of a hostile file
  confirmed in the extension (M6; the app asks since M4), a warning before upgrading a
  KDBX 3.1 file without `HeaderHash` (M5, with saving), memory budgets and iterative
  traversal (M9).

- Merge (M2): two recycle bins created independently on two copies stay two groups and
  only one is the bin afterwards, so the other's contents show as live; unknown `Meta`
  elements and extensions on deletion records or history containers that only the
  other copy has are not merged in (ours are kept); attachments the model does not
  understand (opaque `Binary` elements) are not re-pointed when merged or converted
  from 3.1; on equal modification times our side wins, so merge is not symmetric there;
  lookups are linear (fine for normal sizes).
- The gzip encoder's internal window is not wiped after a save (`flate2` keeps it).
- The XML writer checks names loosely (no full XML 1.0 name rule, root name unchecked).
- A group deleted in another app comes back after a merge if that app does not record
  the group's contents as deleted (safe by design). KeePassXC records them; KeePass 2.x
  is unchecked (needs Windows or Mono).
- Two copies that change one entry in the same second produce two versions with one
  time after a merge (a true tie; KeePassXC warns about such ties too).

- Conventions in [docs/KDBX.md](docs/KDBX.md) not yet checked black-box: passkeys, extra
  URLs, browser-extension data, favourites (before M5/M6/M8), and the hardware-key
  challenge-response (before M7). One-time codes and references are verified.
- Tools not installed on the development Mac: `cargo-deny`, `cargo-audit`. CI installs
  its own; `deny.toml` has never been checked.
- A cancelled Argon2 run finishes in the background before its key copy is wiped
  (documented limit). A search in the core cannot be cancelled (a lock makes the vault
  refuse further reads).
- M6 gaps: no password saving from AutoFill on the Mac (no macOS API); the extension's
  bookmarks need one open of each database in a signed build; a passkey whose sheet
  closes mid-save stays in the file without the site knowing.
- M5 gaps: the field-by-field history comparison, remembered generator profiles,
  choosing custom icons in the editor, a declared type for in-app drag and drop. Saving
  inside the sandbox (`replaceItemAt` for a granted file, iCloud and other providers) is
  checked by hand only. A writer that ignores file coordination can still slip in
  between the last check and the swap.
- Mac app gaps: Find Next/Previous (Command-G) is not built; package tests do not run
  through `xcodebuild test` (use `swift test` per package); headless snapshots cannot
  draw toolbars, the settings tab bar or the sidebar's vibrancy; CI does not build the
  app yet.
- Still plain in RAM: group names, tags, field names, snapshot strings, one-time codes on
  their way to Swift; UniFFI buffers and Swift copies are not wiped (SECURITY_DESIGN.md).
- Private vulnerability reporting may not be enabled on the GitHub repository yet;
  SECURITY.md points to it.

## Ideas

Kept in [docs/BACKLOG.md](docs/BACKLOG.md).
