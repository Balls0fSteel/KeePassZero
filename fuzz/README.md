# Fuzzing

Fuzz targets for the parsers and the XML writer in `kpz-kdbx`. This directory is its own Cargo workspace (the
main workspace excludes it), so `cargo-fuzz` and a nightly toolchain are needed only here.

## Targets

| Target | Parser |
|---|---|
| `outer_header` | `OuterHeader::parse`: signatures, version, header records |
| `variant_dictionary` | `VariantDictionary::parse`: KDF parameters and public custom data |
| `inner_header` | `InnerHeader::parse`: inner stream and binaries (KDBX 4) |
| `hashed_blocks` | `blocks::read_hashed_blocks`: KDBX 3.1 hashed block stream |
| `hmac_blocks` | `blocks::read_hmac_blocks` with a fixed base key: KDBX 4 block framing |
| `xml` | `xml::parse`; first input byte picks the inner stream (none, ChaCha20, Salsa20) |
| `xml_roundtrip` | `xml::write` on whatever `xml::parse` accepts: the output reads back, and a second write gives the same bytes |
| `open` | `open` with a fixed password, only when the header asks for a cheap KDF |
| `otpauth` | `kpz_core::otp`: `otpauth://` URIs and base32 secrets; a parsed URI writes back and parses to the same settings |
| `refs` | `Vault::resolve_text` and `resolve` on references and placeholders in two entries: what they pull in stays within `refs::MAX_OUTPUT` |
| `import` | `ImportFile::read` on CSV, Bitwarden JSON and 1Password 1PUX; what it reads goes into a vault that saves, opens again and has every entry of the file |

The pass criterion for every target is: no panic, no hang, no allocation beyond
`kpz_kdbx::limits`. Errors are expected and fine.

## Run

```sh
rustup toolchain install nightly      # once
cargo install cargo-fuzz              # once

cd fuzz
nice -n 19 cargo +nightly fuzz run outer_header -- -max_total_time=60
nice -n 19 cargo +nightly fuzz run xml -- -max_total_time=60 -max_len=65536
```

List the targets with `cargo +nightly fuzz list`. Crashing inputs land in
`fuzz/artifacts/<target>/`; minimise one with `cargo +nightly fuzz tmin <target> <file>` and
turn it into a regression fixture or unit test (never keep a file that contains real data).

## Seed corpus

Useful seeds come from `tests/fixtures/`:

```sh
mkdir -p corpus/outer_header corpus/open
cp ../tests/fixtures/*.kdbx corpus/outer_header/
cp ../tests/fixtures/*.kdbx corpus/open/
```

`corpus/` and `artifacts/` are ignored by Git. For `xml`, seed with decrypted KDBX XML written
as `<selector byte><xml>`; for `hashed_blocks` and `hmac_blocks`, seed with valid streams.

## Notes

- `open` is a smoke test for the whole path; the individual targets reach deeper. The KDF
  runs before the integrity checks, so `open` skips any file whose header asks for more than
  2,000 AES-KDF rounds or more than 4 MiB, 3 passes or 4 lanes of Argon2.
- CI runs each target for 30 seconds (`.github/workflows/ci.yml`). Longer runs are done by hand
  before a release.
- `cargo check` on stable works for compiling the targets (libfuzzer-sys builds its C++
  runtime, which needs a C++ compiler), but running them needs nightly and `cargo-fuzz`.
