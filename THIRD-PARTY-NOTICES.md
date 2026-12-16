# Third-party notices

KeePassZero uses the following crates directly. Each is permissively licensed (D17). Their
own dependencies are listed in `Cargo.lock` and checked for licence and advisories in CI.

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
| `flate2` (Rust backend) | MIT OR Apache-2.0 | gzip payload compression | Pure-Rust `miniz_oxide`, no C library |
| `quick-xml` | MIT | Reading (and in M2 writing) the XML document | Streaming, keeps full control over order and text |
| `base64` | MIT OR Apache-2.0 | Base64 in XML and key files | De-facto standard |
| `rpassword` | Apache-2.0 | `kpz` password prompt without echo | Small, single purpose |

Development only (never linked into a release build):

| Crate | Licence | Used for |
|---|---|---|
| `keepass` | MIT | Differential test oracle for reading (D3) |
