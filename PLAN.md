# KeePassZero plan

[Roadmap](docs/ROADMAP.md) · [Decisions](docs/DECISIONS.md) · [Backlog](docs/BACKLOG.md) · [Architecture](docs/ARCHITECTURE.md)

## Now

Updated: 2026-12-18_000241_1797548561

**State:** M4 (Mac app, read) is built; it is done once the owner's hand checks pass. The
app (`apple/KeePassZero.xcodeproj`, sandboxed, read-only file access) opens databases in
native window tabs, unlocks with a password and key file (cancellable, asking before an
unusually expensive KDF), shows the three-column library with smart lists, tags and
search, copies with the clipboard rules, locks on sleep, screen lock, user switch, idle
and quit, restores tabs locked, and offers Touch ID quick unlock (D20) in a team-signed
build. Rust: quick-unlock material, the KDF outside the vault lock, `mlock`, library
filters, `kdf_cost`. 445 Rust tests (7 more in release), 14 + 33 + 61 Swift tests pass;
the app builds headless and starts. A Codex security review found 15 issues, all fixed.
Details: [M4 work file](docs/work/m4-mac-read.md).

**Next steps:**

1. **Owner:** run the M4 hand checks in the [work file](docs/work/m4-mac-read.md#hand-checks-for-the-owner)
   (tabs, keyboard, clipboard, sleep and screen lock, Touch ID with a team, VoiceOver).
   Touch ID needs a one-time signing setup; the steps are there.
2. Then M5 (Mac app, edit): editing, safe save through file coordination, history,
   generator UI, database settings.
3. Make fixtures with KeePassXC's desktop app: KDBX 4 defaults, custom icons, passkeys.

**Questions for the owner:**

1. **Distribution:** Mac App Store and TestFlight, signed direct download, or both? The
   store needs no notarization and iOS needs the store anyway. Needed by M9. Known
   (2026-12-18): releases are signed with a friend's Apple developer team, whose name
   is shown as the seller or signer; its team ID stays in the untracked
   `Local.xcconfig`. Pick that team before the first release: quick-unlock keychain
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
| M5 | Mac app: edit | |
| M6 | AutoFill extension (passwords, one-time codes, passkeys) | |
| M7 | Hardware keys | |
| M8 | Browser support | |
| M9 | 1.0 hardening and release | |

After 1.0: iPhone and iPad, then the [backlog](docs/BACKLOG.md#after-10).

## Open design items

Each is described in [docs/BACKLOG.md](docs/BACKLOG.md) and must be settled by the
milestone named there:
the AutoFill extension's memory limit (M6), cloud storage through file providers (M5), installing the browser manifest from the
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
