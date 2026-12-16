# M1: Engine, read

Status: **not started**. Context: [ROADMAP.md](../ROADMAP.md), [KDBX.md](../KDBX.md),
[ARCHITECTURE.md](../ARCHITECTURE.md), [TESTING.md](../TESTING.md).

## Goal

A Rust workspace whose `kpz` tool opens any KDBX 3.1 or 4.x database read-only and prints
its contents, proven on a corpus of files written by other apps.

## Done when

- [ ] Every fixture opens with its listed credentials and matches its manifest.
- [ ] Wrong credentials give "wrong key"; truncated or altered files give "damaged";
      unknown ciphers, KDFs and versions give "unsupported". No panics.
- [ ] Differential tests against the `keepass` crate pass on the whole corpus.
- [ ] Fuzz targets exist for each parser and run clean for the agreed time.
- [ ] CI is green on macOS and Linux: fmt, clippy, nextest, licence and advisory checks.
- [ ] No secret appears in any error, log or debug output (test for it).

## Checklist

Setup
- [ ] `Cargo.toml` workspace: edition 2024, resolver 3, workspace lints, release profile;
      package metadata without personal details (author name is a question in PLAN.md).
- [ ] `rust-toolchain.toml`, `rustfmt.toml` (width 110).
- [ ] `THIRD-PARTY-NOTICES.md` with the first dependencies; note why each was chosen.
- [ ] GitHub Actions workflow (not pushed without the owner's word).

`kpz-kdbx`
- [ ] Signatures, version, outer header for 3.1 and 4.x, variant dictionaries.
- [ ] Key composition: password, every key-file form; a trait for extra key providers.
- [ ] KDFs: AES-KDF, Argon2d, Argon2id. Ciphers: AES-256-CBC, ChaCha20, Twofish-CBC.
- [ ] Header hash and HMAC; HMAC block stream (4.x); hashed block stream (3.1).
- [ ] gzip; inner header and binaries; inner stream ChaCha20 and Salsa20.
- [ ] XML reader that already keeps unknown elements in order (the writer in M2 depends on it).
- [ ] Bounds on every length; zeroized key buffers; typed errors without secret content.

`kpz-core`
- [ ] Read-only `Vault`: groups, entries, fields with protection flags, history,
      attachments, custom icons, tags, times, custom data, deleted objects, `Meta`.

`kpz-cli`
- [ ] `kpz info <file>` (format, cipher, KDF, counts), `kpz ls`, `kpz show` (secrets only
      with an explicit flag). Password from a prompt or stdin, never from an argument.

Tests
- [ ] `tests/fixtures/` and `MANIFEST.md`; KeePassXC and KeePass 2.x files at minimum.
      Each inspected for personal details before commit.
- [ ] Vectors for each primitive; fixture, differential and negative tests; fuzz targets.

## Decisions to take here

- Exact crate versions and the toolchain pin.
- XML library and how unknown content is represented.
- How fixtures from apps that are not installed here get made (see PLAN.md, questions).

## Findings

(none yet)
