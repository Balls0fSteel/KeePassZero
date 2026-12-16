# KeePassZero plan

[Roadmap](docs/ROADMAP.md) · [Decisions](docs/DECISIONS.md) · [Backlog](docs/BACKLOG.md) · [Architecture](docs/ARCHITECTURE.md)

## Now

Updated: 2026-12-16_234652_1797461212

**State:** M1 (read) and most of M2 (write and merge) are built and tested locally. The
repository stays local until something is runnable (owner, 2026-12-16), so CI first runs
at that push. The engine writes KDBX 4.1 losslessly, edits with history and recycle bin,
creates databases, merges a newer copy, and `kpz-store` saves verified and atomically;
`kpz` has create, edit, merge, passwd and verify. 252 tests (7 more in release) incl.
property tests pass; reviewed by Codex and Gemini, findings fixed or listed below.
Details: [M2 work file](docs/work/m2-engine-write.md), [M1 work file](docs/work/m1-engine-read.md).

**Next steps:**

1. Finish M2: interop with `keepassxc-cli` both ways (question 4, or CI at the first
   push); black-box checks: do KeePass 2.x and KeePassXC renew the KDF seed on save, and
   do they record deletion records for a deleted group's contents; settle the Argon2
   default after measuring the AutoFill budget; a dedicated security review in `docs/`.
2. Finish M1: fuzzing (question 4); add fuzz targets for the writer round trip.
3. Start M3 (search, references, generator, TOTP, FFI surface).

**Questions for the owner:**

1. **Distribution:** Mac App Store and TestFlight, signed direct download, or both? The
   store needs no notarization and iOS needs the store anyway. Useful by M4, needed by M9.
2. **Bundle ID prefix** for the Apple targets (the author name is set: Duke Corp 1996).
3. **Commit dates** carry the local UTC offset. Keep that, or commit in UTC in this repo?
4. **Fixtures, interop and fuzzing:** may `keepassxc-cli` be installed locally (Homebrew) for interop
   tests and making fixtures, and nightly Rust with `cargo-fuzz` for local fuzz runs? Or
   should both stay in CI and a VM? KeePass 2.x files need Windows or Mono either way.

## Milestones

| | Milestone | State |
|---|---|---|
| M0 | Foundation | done |
| M1 | Engine: read | built; fuzz run left, CI at first push |
| M2 | Engine: write and merge | built; interop, black-box checks, security review left |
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
milestone named there: the quick-unlock secret (M4/M6), renewing the KDF seed on save (M2),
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
  the group's contents as deleted (safe by design; verify black-box).

- Several interop conventions in [docs/KDBX.md](docs/KDBX.md) are marked **verify**; they
  come from general knowledge and must be confirmed black-box before code relies on them.
- Tools not installed on the development Mac: `keepassxc-cli`, `cargo-deny`, `cargo-audit`,
  `cargo-fuzz`, nightly Rust. CI installs its own; `deny.toml` has never been checked.
- Protected values are zeroized but not yet encrypted in RAM under a session key (D12, M3).
- A long KDF cannot be cancelled yet ([backlog](docs/BACKLOG.md), M3).
- Private vulnerability reporting may not be enabled on the GitHub repository yet;
  SECURITY.md points to it.

## Ideas

Kept in [docs/BACKLOG.md](docs/BACKLOG.md).
