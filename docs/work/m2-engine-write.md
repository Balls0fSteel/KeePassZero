# M2: engine, write and merge

Goal: [ROADMAP.md M2](../ROADMAP.md#m2-engine-write-and-merge). The engine writes KDBX 4.1
losslessly (D4), edits a vault with history and recycle bin, creates databases, merges a
newer copy (D11), and `kpz-store` saves safely. `kpz` gains create, edit, merge, verify.

Started 2026-12-16 as a SWAT push: the orchestrator writes the skeleton and integrates;
workers fill in parts in parallel. Repository stays local (owner, 2026-12-16).

## Done when (from the roadmap)

- [ ] Round-trip and property tests pass on the whole corpus.
- [ ] `keepassxc-cli` in CI reads what we write and we read what it writes (blocked: CI
      runs at the first push; local `keepassxc-cli` is question 4 in PLAN.md).
- [ ] A save interrupted at any step leaves the original file intact.
- [ ] Security review of the engine recorded in `docs/`, findings fixed or listed.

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
- [ ] KDBX 4.1 writer
- [ ] Edits, create, save, 3.1 upgrade
- [ ] Merge
- [ ] `kpz-store`
- [ ] Integration: full round trip on every fixture (open, save, reopen, compare)
- [ ] `kpz create|edit|merge|verify` through `kpz-store`
- [ ] Property tests (random vaults, edit sequences, merge idempotence)
- [ ] Independent review, fixes; security review notes in `docs/`
- [ ] PLAN, CHANGELOG, THIRD-PARTY-NOTICES (getrandom, proptest)

## Findings

(Added as the push goes.)
