# KeePassZero plan

[Roadmap](docs/ROADMAP.md) · [Decisions](docs/DECISIONS.md) · [Backlog](docs/BACKLOG.md) · [Architecture](docs/ARCHITECTURE.md)

## Now

Updated: 2026-12-18_013422_1797554062

**State:** M5 (Mac app, edit) is built; it is done once the owner's hand checks pass. The
app now edits entries (fields, protection, generator, tags, expiry, custom fields,
attachments, icons) and groups (new, rename, move, delete, drag and drop), shows and
restores history, undoes edits and moves, creates databases, changes database settings and
the master key. Saving is the D11 path: one coordinated write, temporary file, read-back,
core verification, backup, atomic swap; a file changed elsewhere is merged first and on
the watcher's notice; auto-save after two seconds; lock, tab close and quit save first and
keep an encrypted copy when the file cannot take the changes. A Codex review found 15
problems in saving, merging and undo, all fixed. 465 Rust tests (7 more in release), 14 +
48 + 98 Swift tests pass; the app builds headless. Details:
[M5 work file](docs/work/m5-mac-edit.md).

**Next steps:**

1. **Owner:** the M5 hand checks in the [work file](docs/work/m5-mac-edit.md#hand-checks-for-the-owner)
   (edit and save, two apps, iCloud on two devices, lock saves, new database, other
   folders), on a copy first. Databases opened in M4 must be opened again once to save.
   The M4 checks in [its work file](docs/work/m4-mac-read.md#hand-checks-for-the-owner)
   are open too; Touch ID waits for a community tester.
2. Then M6, the AutoFill extension (its memory limit is the first design item).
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
| M6 | AutoFill extension (passwords, one-time codes, passkeys) | |
| M7 | Hardware keys | |
| M8 | Browser support | |
| M9 | 1.0 hardening and release | |

After 1.0: iPhone and iPad, then the [backlog](docs/BACKLOG.md#after-10).

## Open design items

Each is described in [docs/BACKLOG.md](docs/BACKLOG.md) and must be settled by the
milestone named there:
the AutoFill extension's memory limit (M6), cloud storage through file providers (built in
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
