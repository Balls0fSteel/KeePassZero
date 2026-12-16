# KeePassZero plan

[Roadmap](docs/ROADMAP.md) · [Decisions](docs/DECISIONS.md) · [Backlog](docs/BACKLOG.md) · [Architecture](docs/ARCHITECTURE.md)

## Now

Updated: 2026-12-17_000435_1797462275

**State:** M1 (read) and M2 (write and merge) are built and tested locally; M2 lacks
only its dedicated security review. The repository stays local until something is
runnable (owner, 2026-12-16), so CI first runs at that push. The engine writes KDBX 4.1
losslessly, edits with history and recycle bin, creates databases, merges a newer copy,
and `kpz-store` saves verified and atomically; `kpz` has create, edit, merge, passwd and
verify. 258 tests (7 more in release) pass, incl. property tests and interop with
keepassxc-cli 2.8.0 both ways; reviewed by Codex and Gemini. Every fuzz
target ran clean for 15 minutes.
Details: [M2 work file](docs/work/m2-engine-write.md), [M1 work file](docs/work/m1-engine-read.md).

**Next steps:**

1. Finish M2: a dedicated security review of the engine, recorded in `docs/`, findings
   fixed or listed (the Codex and Gemini reviews covered correctness first).
2. Start M3 (search, references, generator, TOTP, FFI surface).
3. Make fixtures with KeePassXC now that it is installed: KDBX 4 files from the desktop
   app's defaults, custom icons, passkeys, `otp` attributes (the D14 conventions still
   marked **verify**).

**Questions for the owner:**

1. **Distribution:** Mac App Store and TestFlight, signed direct download, or both? The
   store needs no notarization and iOS needs the store anyway. Useful by M4, needed by M9.
2. **Bundle ID prefix** for the Apple targets (the author name is set: Duke Corp 1996).
3. **Commit dates** carry the local UTC offset. Keep that, or commit in UTC in this repo?

## Milestones

| | Milestone | State |
|---|---|---|
| M0 | Foundation | done |
| M1 | Engine: read | built and fuzzed; CI at the first push |
| M2 | Engine: write and merge | built; security review left |
| M3 | Core services and FFI | |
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

- Several interop conventions in [docs/KDBX.md](docs/KDBX.md) are marked **verify**; they
  come from general knowledge and must be confirmed black-box before code relies on them.
- Tools not installed on the development Mac: `cargo-deny`, `cargo-audit`. CI installs
  its own; `deny.toml` has never been checked.
- Protected values are zeroized but not yet encrypted in RAM under a session key (D12, M3).
- A long KDF cannot be cancelled yet ([backlog](docs/BACKLOG.md), M3).
- Private vulnerability reporting may not be enabled on the GitHub repository yet;
  SECURITY.md points to it.

## Ideas

Kept in [docs/BACKLOG.md](docs/BACKLOG.md).
