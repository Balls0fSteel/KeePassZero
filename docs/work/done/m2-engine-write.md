# M2: engine, write and merge

Goal: [ROADMAP.md M2](../../ROADMAP.md#m2-engine-write-and-merge). The engine writes KDBX 4.1
losslessly (D4), edits a vault with history and recycle bin, creates databases, merges a
newer copy (D11), and `kpz-store` saves safely. `kpz` gains create, edit, merge, verify.

Started 2026-12-16 as a SWAT push: the orchestrator writes the skeleton and integrates;
workers fill in parts in parallel. Repository stays local (owner, 2026-12-16).

## Done when (from the roadmap)

- [x] Round-trip and property tests pass on the whole corpus.
- [x] `keepassxc-cli` reads what we write and we read what it writes
      (`crates/cli/tests/interop.rs`, locally with keepassxc-cli 2.8.0; CI job ready for
      the first push).
- [x] A save interrupted at any step leaves the original file intact (store fault injection at every step).
- [x] Security review of the engine recorded in `docs/reviews/m2-engine.md`, findings
      fixed or listed.

## Worker split

| Part | Files (one writer each) | Worker |
|---|---|---|
| Skeleton, shared helpers (`core/src/tree.rs`), integration, CLI | everything else | orchestrator |
| KDBX 4.1 writer | `crates/kdbx/src/{write.rs, xml/writer.rs, header.rs, variant.rs, inner_header.rs, blocks.rs, crypto/cipher.rs, crypto/kdf.rs}`, `crates/kdbx/tests/write.rs` | Sonnet |
| Edits, create, save | `crates/core/src/{edit.rs, save.rs, edit_tests.rs, save_tests.rs}`, may extend `tree.rs`, `model.rs` | Opus |
| Merge | `crates/core/src/{merge.rs, merge_tests.rs}` | Opus |
| `kpz-store` | `crates/store/` | Codex |

## Decisions in this push

- **Always KDBX 4.1 out**, ChaCha20 inner stream with a fresh key, fresh master seed and IV
  every save (KDBX.md). A 3.1 vault is saved only with `allow_upgrade` (the user agreed).
- **KDF seed renewed on every save by default** (`SaveOptions::renew_kdf_seed`), switchable.
  The backlog item stays open until other apps' behaviour is checked black-box; quick
  unlock (D13) and hardware keys (D15) settle the final default.
- **Lossless KDF parameters:** the `KdfParameters` dictionary is kept as read
  (`OuterHeader::kdf_parameters`); the writer updates the known items and keeps the rest.
- **Binary pool:** binaries present when the file was read stay even when unreferenced
  (D4); ones added later and no longer referenced are dropped at save. Identical data is
  stored once. A 3.1 pool moves into the inner header on the first attachment change or
  at save (`ensure_kdbx4_pool`).
- **Randomness:** `getrandom` (OS generator) through `kpz_kdbx::crypto::random`; no clock
  in the core (D6), every change takes `now`.
- **Edits are coarse:** `edit_entry` applies a list of changes as one edit with one history
  copy (fits the FFI, D7). Lookups refuse UUIDs that several objects share.

## Checklist

- [x] Skeleton: stubs, shared helpers, work file
- [x] KDBX 4.1 writer
- [x] Edits, create, save, 3.1 upgrade
- [x] Merge
- [x] `kpz-store`
- [x] Integration: full round trip on every fixture (open, save, reopen, compare)
- [x] `kpz create|edit|merge|passwd|verify` through `kpz-store`
- [x] Property tests (random vaults, edit sequences, merge idempotence)
- [x] Independent review (Codex: core; Gemini: writer, store), fixes
- [x] Dedicated security review recorded in `docs/reviews/m2-engine.md`
- [x] PLAN, CHANGELOG, THIRD-PARTY-NOTICES (getrandom, proptest)
- [x] Interop with `keepassxc-cli` both ways; black-box checks (KDF seed: renewed, D18;
      group deletions: contents recorded too), see docs/KDBX.md
- [x] Argon2 default: provisional 64 MiB, 2 iterations, 2 lanes; settled when the
      AutoFill budget is measured (backlog, M6)

## Findings

- Agent worktrees again started from an old commit; each worker fast-forwarded to main
  first, as briefed.
- Codex (store) used no measurable share of its weekly limit; Claude weekly 39% → 40%.
- Codex review of core: 12 findings; 9 fixed (see commit 7d31f8e), 3 listed in PLAN.md
  known problems (two recycle bins after merge, unknown Meta extensions from the other
  copy, opaque binary references).
- Gemini review of writer and store: 9 findings; fixed except the gzip window wipe and
  strict XML name rules (PLAN.md known problems).
- Property tests found a data-loss case in merge: an entry added on one copy inside a
  group the other copy deleted, with the addition earlier by the clocks, was dropped.
  Fixed: a group deletion needs the deleting side to have known every object inside.
- A damaged 3.1 attachment pool is refused on save, attachment edits and merge rather
  than converted with loss.
- Interop with keepassxc-cli 2.8.0 found two problems, both fixed: several history
  versions with one modification time (one `kpz create` script edits a new entry many
  times in one second; KeePassXC called them conflicting), and versions rewritten by
  KeePassXC (field order, protection flag of an empty password, empty DefaultSequence,
  tag separator) counted as new in our merge, so history doubled.
- KeePassXC's `attachment-export --stdout` is lossy for binary data; tests export to a
  file.
- Security review (2026-12-17): three reviewers on separate slices (Opus: crypto and
  keys; Codex: hostile input; Gemini: store, CLI, secret leaks). 14 findings fixed, two
  of them high (an empty password from end of input, `create` replacing a file that
  appeared meanwhile); the rest accepted with reasons or planned for M3/M4/M6/M9. See
  docs/reviews/m2-engine.md.

Done 2026-12-17. The CI run of the interop job waits for the first push.
