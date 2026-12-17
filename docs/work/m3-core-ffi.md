# M3: core services and FFI

Goal: [ROADMAP.md M3](../ROADMAP.md#m3-core-services-and-ffi). Search, references and
placeholders, password generator and strength estimate, one-time codes in every
convention, URL matching with the public-suffix list, the `kpz-ffi` UniFFI surface,
`tools/build-xcframework.sh` and the `KPZCore` Swift package. Also the M2 review's M3
items: protected values encrypted in RAM under a session key, the values still in plain
strings, and a cancellable KDF ([BACKLOG.md](../BACKLOG.md)).

Started 2026-12-17 as a SWAT push: the orchestrator writes the skeleton and integrates;
workers fill in parts in parallel.

## Done when (from the roadmap)

- [ ] A Swift test opens a fixture through the XCFramework, lists entries, reveals a
      field and gets a correct one-time code.
- [ ] No secret appears in any snapshot type (Rust and Swift checks).

## Worker split

| Part | Files (one writer each) | Worker |
|---|---|---|
| Skeleton, integration, CLI, fixtures, docs | everything else | orchestrator |
| Session-key sealing (D12) | `crates/kdbx/src/{secret.rs, xml/*}`, `crates/core/src/{model.rs, tree.rs, vault.rs, xmlutil.rs, save.rs, merge.rs, edit.rs}` | Opus |
| Search, references and placeholders | `crates/core/src/{search.rs, refs.rs}`, `crates/core/tests/{search.rs, refs.rs}` | Sonnet |
| Generator, strength estimate | `crates/core/src/{generator.rs, strength.rs}`, `crates/core/data/` | Codex |
| One-time codes | `crates/core/src/otp.rs`, `crates/core/tests/otp.rs`, `fuzz/fuzz_targets/otpauth.rs` | Sonnet |
| URL matching | `crates/core/src/urlmatch.rs`, `crates/core/tests/urlmatch.rs` | Sonnet |
| FFI, XCFramework, Swift package | `crates/ffi/`, `tools/build-xcframework.sh`, `apple/Packages/KPZCore/` | Opus |
| Cancellable KDF (wave 2) | `crates/kdbx/src/{crypto/kdf.rs, read.rs}`, open path | Sonnet |

Codex had 25% of its week left at the start, so it takes one build task and one review;
URL matching went to Sonnet instead.

## Decisions in this push

- **D19:** MPL-2.0 allowed for unmodified dependencies and data (UniFFI runtime, the
  public-suffix list). Owner, 2026-12-17.
- **Apple slices:** macOS arm64 + x86_64 (universal), iOS device and simulator; the
  targets are pinned in `rust-toolchain.toml`. Owner, 2026-12-17.
- **Strength estimate is our own**, not `zxcvbn` (its dependency tree is heavy, D17).
- **Passphrases** use the EFF large word list (CC-BY 3.0 US, attribution in the notices).

## Checklist

- [x] Skeleton: D19, targets, workspace deps, `kpz-ffi` shell, stub modules, work file
- [ ] Session-key sealing
- [ ] Search, references, placeholders
- [ ] Generator, strength
- [ ] One-time codes, `otpauth` fuzz target
- [ ] URL matching
- [ ] FFI, `tools/build-xcframework.sh`, `KPZCore`
- [ ] Cancellable KDF
- [ ] OTP fixture, interop with `keepassxc-cli show --totp`, `kpz totp|search|generate`
- [ ] Swift acceptance test; no-secret checks of every FFI record
- [ ] Reviews (Codex: sealing and FFI; Gemini: OTP, references, URL matching; Opus:
      search and generator), fixes, fuzzing
- [ ] PLAN, CHANGELOG, THIRD-PARTY-NOTICES, docs

## Findings
