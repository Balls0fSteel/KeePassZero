# KeePassZero plan

[Roadmap](docs/ROADMAP.md) · [Decisions](docs/DECISIONS.md) · [Backlog](docs/BACKLOG.md) · [Architecture](docs/ARCHITECTURE.md)

## Now

Updated: 2026-12-16_222047_1797456047

**State:** M0 (foundation) is written: design documents, repository rules, privacy guard.
There is no program code. Nothing has been pushed since the licence commit.

**Next steps:**

1. Owner reads the design, corrects what is wrong, answers the questions below.
2. Start [M1: engine, read](docs/work/m1-engine-read.md): Cargo workspace, `kpz-kdbx`
   reader, read-only model, `kpz` tool, fixture corpus, fuzz targets, CI.
3. Before M2: find out black-box whether other apps renew the KDF seed on save
   ([backlog](docs/BACKLOG.md#renewing-the-kdf-seed-on-save-settle-in-m2)).

**Questions for the owner:**

1. **Distribution:** Mac App Store and TestFlight, signed direct download, or both? The
   store needs no notarization and iOS needs the store anyway. Useful by M4, needed by M9.
2. **Names:** the bundle ID prefix, and the author name for package metadata (the licence
   notice names the GitHub account).
3. **Commit dates** carry the local UTC offset. Keep that, or commit in UTC in this repo?
4. **Fixtures:** may `keepassxc-cli` be installed locally (Homebrew) for interop tests and
   making fixtures, or should that stay in CI and a VM? KeePass 2.x files need Windows or
   Mono either way.
5. **Push:** the foundation commit is local. Say when to push it.

## Milestones

| | Milestone | State |
|---|---|---|
| M0 | Foundation | done |
| M1 | Engine: read | next |
| M2 | Engine: write and merge | |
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
the AutoFill extension's memory limit (M6), installing the browser manifest from the
sandbox (before M8), the hardware-key transport on the Mac (before M7).

## Known problems

- Several interop conventions in [docs/KDBX.md](docs/KDBX.md) are marked **verify**; they
  come from general knowledge and must be confirmed black-box before code relies on them.
- Tools not installed on the development Mac: `keepassxc-cli`, `cargo-deny`, `cargo-audit`,
  `cargo-fuzz`. CI can install its own; local fuzzing and interop need the owner's word.
- Private vulnerability reporting may not be enabled on the GitHub repository yet;
  SECURITY.md points to it.

## Ideas

Kept in [docs/BACKLOG.md](docs/BACKLOG.md).
