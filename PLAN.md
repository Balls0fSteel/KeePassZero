# KeePassZero plan

[Roadmap](docs/ROADMAP.md) · [Decisions](docs/DECISIONS.md) · [Backlog](docs/BACKLOG.md) · [Architecture](docs/ARCHITECTURE.md)

## Now

Updated: 2026-12-17_223812_1797543492

**State:** M3 (core services and FFI) is done locally. On top of the M1/M2 engine, `kpz-core`
now searches, resolves references and placeholders, generates passwords and passphrases,
rates strength, makes one-time codes in every convention (agreeing with keepassxc-cli)
and matches URLs with the public-suffix list. Protected values are sealed in RAM under a
per-vault session key, a long KDF can be cancelled, and `kpz-ffi` with the `KPZCore`
Swift package passes the roadmap acceptance test through the XCFramework. 415 Rust tests
(7 more in release) and 12 Swift tests pass; the new fuzz targets ran clean. Three blind
reviews and their fixes: [docs/reviews/m3-services.md](docs/reviews/m3-services.md).
Details: [M3 work file](docs/work/done/m3-core-ffi.md). M1-M3 wait only for their first
CI run, at the first push.

**Next steps:**

1. Start M4 (Mac app, read): Xcode project, unlock, tabs, three-column layout, search,
   copy, lock and auto-lock, Touch ID quick unlock. Settle the quick-unlock secret first
   ([backlog](docs/BACKLOG.md)).
2. Make fixtures with KeePassXC's desktop app: KDBX 4 defaults, custom icons, passkeys.

**Questions for the owner:**

1. **Distribution:** Mac App Store and TestFlight, signed direct download, or both? The
   store needs no notarization and iOS needs the store anyway. Useful by M4, needed by M9.
2. **Bundle ID prefix** for the Apple targets (the author name is set: Duke Corp 1996).
3. **Commit dates** carry the local UTC offset. Keep that, or commit in UTC in this repo?
4. **Common-password list:** the strength estimate uses a hand-written list of about 700.
   A larger list from a permissively licensed source (for example SecLists, MIT) would
   catch more; it needs a download. Wanted?

## Milestones

| | Milestone | State |
|---|---|---|
| M0 | Foundation | done |
| M1 | Engine: read | built and fuzzed; CI at the first push |
| M2 | Engine: write and merge | done; CI at the first push |
| M3 | Core services and FFI | done; CI at the first push |
| M4 | Mac app: read | |
| M5 | Mac app: edit | |
| M6 | AutoFill extension (passwords, one-time codes, passkeys) | |
| M7 | Hardware keys | |
| M8 | Browser support | |
| M9 | 1.0 hardening and release | |

After 1.0: iPhone and iPad, then the [backlog](docs/BACKLOG.md#after-10).

## Open design items

Each is described in [docs/BACKLOG.md](docs/BACKLOG.md) and must be settled by the
milestone named there: the quick-unlock secret (M4/M6),
the AutoFill extension's memory limit (M6), cloud storage through file providers (M5), installing the browser manifest from the
sandbox (before M8), the hardware-key transport on the Mac (before M7).

## Known problems

- Open security items from the M2 and M3 reviews (details there): KDF cost of a hostile file
  shown and confirmed (M4, M6 for the extension), a warning before upgrading a KDBX 3.1
  file without `HeaderHash` (M4), memory budgets and iterative traversal (M9).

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
- `lock()` waits for a running save, verify or merge, which hold the vault's lock
  through the KDF (M4: run the KDF outside the lock or cancel first). A cancelled Argon2
  run finishes in the background before its key copy is wiped (documented limit).
- Still plain in RAM: group names, tags, field names, snapshot strings, one-time codes on
  their way to Swift; UniFFI buffers and Swift copies are not wiped (SECURITY_DESIGN.md).
- Best-effort `mlock` of key buffers is not built yet (M4).
- Private vulnerability reporting may not be enabled on the GitHub repository yet;
  SECURITY.md points to it.

## Ideas

Kept in [docs/BACKLOG.md](docs/BACKLOG.md).
