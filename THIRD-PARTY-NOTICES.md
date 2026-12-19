# Third-party notices

KeePassZero uses the following crates directly. Each is permissively licensed (D17), or
MPL-2.0 used unmodified (D19). Their own dependencies are listed in `Cargo.lock` and checked for licence and advisories in CI.

| Crate | Licence | Used for | Why this one |
|---|---|---|---|
| `aes` | MIT OR Apache-2.0 | AES-256 (payload cipher, AES-KDF) | RustCrypto, audited family (D3) |
| `cbc` | MIT OR Apache-2.0 | CBC mode with PKCS#7 for AES and Twofish | RustCrypto |
| `twofish` | MIT OR Apache-2.0 | Twofish payload cipher | RustCrypto |
| `chacha20` | MIT OR Apache-2.0 | ChaCha20 payload cipher and inner stream | RustCrypto |
| `salsa20` | MIT OR Apache-2.0 | Salsa20 inner stream (KDBX 3.1) | RustCrypto |
| `argon2` | MIT OR Apache-2.0 | Argon2d and Argon2id KDF | RustCrypto |
| `sha2` | MIT OR Apache-2.0 | SHA-256, SHA-512 | RustCrypto |
| `hmac` | MIT OR Apache-2.0 | HMAC-SHA-256 for header and blocks | RustCrypto |
| `zeroize` | Apache-2.0 OR MIT | Wiping key material and decrypted data | RustCrypto, standard choice |
| `flate2` (Rust backend) | MIT OR Apache-2.0 | gzip payload compression; KDBX 3.1 attachments (`kpz-core`) | Pure-Rust `miniz_oxide`, no C library |
| `quick-xml` | MIT | Reading (and in M2 writing) the XML document | Streaming, keeps full control over order and text |
| `base64` | MIT OR Apache-2.0 | Base64 in XML and key files | De-facto standard |
| `getrandom` | MIT OR Apache-2.0 | OS random generator for seeds, IVs, stream keys, salts, UUIDs (`kpz-kdbx`, `kpz-store`) | The standard thin wrapper over the OS source, already in the RustCrypto tree |
| `windows-sys` | MIT OR Apache-2.0 | Windows FFI and desktop client | Microsoft bindings to crash policy, file replacement, native controls, clipboard and session notifications. Already resolved in the lockfile. |
| `rpassword` | Apache-2.0 | `kpz` password prompt without echo | Small, single purpose |
| `sha1` | MIT OR Apache-2.0 | HMAC-SHA-1 for one-time codes (RFC 4226/6238 default) | RustCrypto |
| `psl` | MIT OR Apache-2.0 (code); the embedded public-suffix list is MPL-2.0, unmodified (D19) | Registrable domains for URL matching | Compiles the list into code, no runtime parsing, no network |
| `uniffi` (and its `uniffi_*` crates) | MPL-2.0, unmodified (D19) | Swift bindings for `kpz-ffi` (D7) | The binding generator D7 chose; proc-macros, no IDL file |
| `p256` (with `ecdsa`, `elliptic-curve`, `pkcs8`, `sec1`, `der`, `rfc6979` and their RustCrypto parts) | Apache-2.0 OR MIT (`subtle`: BSD-3-Clause) | Passkeys (`kpz-core`): P-256 keys, ES256 signatures, PKCS#8 PEM of the stored key | RustCrypto, audited family (D3); the same generation as `sha2` and `hmac` |
| `libc` | MIT OR Apache-2.0 | `setrlimit` in `kpz-ffi` to turn core dumps off (D12) | The standard binding to the C library |
| `crypto_box` 0.9 (with `crypto_secretbox`, `salsa20` 0.10, `poly1305`, `curve25519-dalek`, `aead`) | MIT OR Apache-2.0 (`curve25519-dalek`: BSD-3-Clause) | NaCl box (X25519 + XSalsa20-Poly1305) for the KeePassXC-Browser protocol (`kpz-browser`) | RustCrypto nacl-compat, the construction the protocol names (D3); no `rand`, keys come from `getrandom` |
| `serde_json` (with `serde`, `itoa`, `zmij`) | MIT OR Apache-2.0 | JSON messages of the browser protocol (`kpz-browser`) | The standard JSON crate; already in the lockfile through UniFFI's tooling |

Build tools only (`kpz-ffi`'s `bindgen` feature, used by `tools/build-xcframework.sh`;
never linked into the library): UniFFI's `cli` and `cargo-metadata` features with `clap`
and its parts, `anstyle`, `strsim`, `cargo_metadata`, `serde_json` and their own
dependencies, all MIT or Apache-2.0.

Protocol reference, no code copied (`kpz-hwkey`, `otp_hid.rs`): the YubiKey OTP-interface
challenge-response frame layout, report flags and command bytes follow Yubico's
`yubikey-personalization` headers (`ykdef.h`) and `ykcore`, BSD-2-Clause, Copyright (c)
Yubico AB. Redistribution notice: "Redistributions of source code must retain the above
copyright notice, this list of conditions and the following disclaimer"; the structure,
names and constants are re-expressed in Rust here and checked against `ykcore/ykdef.h` and
`ykcore/ykcore.c`.

Development only (never linked into a release build):

| Crate | Licence | Used for |
|---|---|---|
| `keepass` | MIT | Differential test oracle for reading and for files we write (D3) |
| `proptest` | MIT OR Apache-2.0 | Property tests (random vaults, edit sequences, merge) |

## Data

- **Public Suffix List** (https://publicsuffix.org), maintained by Mozilla and the
  community, embedded through the `psl` crate. Licence: Mozilla Public License 2.0
  (https://mozilla.org/MPL/2.0/). Used unmodified; its source is the list itself.
- **EFF large word list** (`crates/core/data/eff_large_wordlist.txt`), by the Electronic
  Frontier Foundation (https://www.eff.org/dice), for passphrases. Licence: Creative
  Commons Attribution 3.0 United States (https://creativecommons.org/licenses/by/3.0/us/).
  Unchanged from the file published in 2016.
- `crates/core/data/common.txt`, a list of about 700 common passwords for the strength
  estimate, was written by hand for this project.

## Test fixtures

Most files in `tests/fixtures/` are test databases and key files copied unchanged from the
`keepass-rs` project (https://github.com/sseemayer/keepass-rs, `tests/resources/`, commit
`4abbda8b4c2610695b421f5101098000c1fd349f`), used under its MIT licence below. They are test
data only and are never part of a build. `tests/fixtures/MANIFEST.md` lists each file and its
origin; files marked "generated" were made for this project and are not from `keepass-rs`.

    MIT License

    Copyright (c) 2019 Stefan Seemayer

    Permission is hereby granted, free of charge, to any person obtaining a copy
    of this software and associated documentation files (the "Software"), to deal
    in the Software without restriction, including without limitation the rights
    to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
    copies of the Software, and to permit persons to whom the Software is
    furnished to do so, subject to the following conditions:

    The above copyright notice and this permission notice shall be included in all
    copies or substantial portions of the Software.

    THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
    IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
    FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
    AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
    LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
    OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
    SOFTWARE.
