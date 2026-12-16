# KeePassZero plan

[Roadmap](docs/ROADMAP.md) · [Decisions](docs/DECISIONS.md) · [Backlog](docs/BACKLOG.md) · [Architecture](docs/ARCHITECTURE.md)

## Now

Updated: 2026-12-16_230958_1797458998

**State:** M1 (engine, read) is built and tested locally, not pushed. `kpz-kdbx` reads KDBX
3.1 and 4.x with every cipher, KDF and key-file form; `kpz-core` has a read-only, lossless
model; `kpz info|ls|show` works. About 150 tests pass, fmt and clippy `-D warnings` are
clean. Details: [M1 work file](docs/work/m1-engine-read.md).

**Next steps:**

1. Finish M1: a first CI run (needs a push, see question 5) and fuzzing for the agreed time
   (needs nightly and `cargo-fuzz` locally, or the CI job). Then move the work file to
   `docs/work/done/`.
2. Widen the corpus: fresh KeePassXC 2.7 files, KDBX 3.1 without compression, custom icons,
   references, a large generated database (question 4).
3. Start M2 (lossless writer, merge, `kpz-store`); before it, find out black-box whether
   other apps renew the KDF seed on save ([backlog](docs/BACKLOG.md)).

**Questions for the owner:**

1. **Distribution:** Mac App Store and TestFlight, signed direct download, or both? The
   store needs no notarization and iOS needs the store anyway. Useful by M4, needed by M9.
2. **Names:** the bundle ID prefix, and the author name for package metadata (the licence
   notice names the GitHub account). `Cargo.toml` has no `authors` until then.
3. **Commit dates** carry the local UTC offset. Keep that, or commit in UTC in this repo?
4. **Fixtures and fuzzing:** may `keepassxc-cli` be installed locally (Homebrew) for interop
   tests and making fixtures, and nightly Rust with `cargo-fuzz` for local fuzz runs? Or
   should both stay in CI and a VM? KeePass 2.x files need Windows or Mono either way.
5. **Push:** nothing after the licence commit is pushed. Say when to push `main` (the CI
   workflow then runs for the first time).

## Milestones

| | Milestone | State |
|---|---|---|
| M0 | Foundation | done |
| M1 | Engine: read | built; fuzz and CI runs left |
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
  `cargo-fuzz`, nightly Rust. CI installs its own; `deny.toml` has never been checked.
- Protected values are zeroized but not yet encrypted in RAM under a session key (D12, M3).
- A long KDF cannot be cancelled yet ([backlog](docs/BACKLOG.md), M3).
- Private vulnerability reporting may not be enabled on the GitHub repository yet;
  SECURITY.md points to it.

## Ideas

Kept in [docs/BACKLOG.md](docs/BACKLOG.md).
