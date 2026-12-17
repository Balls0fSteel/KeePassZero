# Fixture manifest

Every file here is synthetic or taken from a permissively licensed project, and was
inspected before it was added (AGENTS.md, Privacy). Test credentials are public by design.

`crates/kdbx/tests/common/mod.rs` mirrors the table below in Rust; change both together.

## Origins

- **keepass-rs** (https://github.com/sseemayer/keepass-rs, MIT, commit
  `4abbda8b4c2610695b421f5101098000c1fd349f`, files from `tests/resources/`): copied
  unchanged. Licence text in `THIRD-PARTY-NOTICES.md`. The files were written by KeePass 2.x,
  KeePassXC and a few other apps (the `Meta/Generator` string is given; exact versions are not
  recorded in the files).
- **generated**: made for this project with the `keepass` crate 0.18.9 writer (MIT) from invented
  data. That crate is a different implementation, so these files test our reader against a
  second writer; they are **not** an interop source for KeePass or KeePassXC.

## Inspection

Each keepass-rs file was decrypted with the `keepass` crate and its content read: `Meta`
(generator, database name and description, default user name, custom data), group and entry
fields, history, attachment names and sizes, custom data and timestamps. Nothing there is a
real person's name, e-mail address, machine name, home path or other personal detail; the
data is KeePass's own sample content or invented. Key files were read as well. Custom data
holds only app settings (for example `KPXC_*`, `_LAST_MODIFIED`, a KeePassRPC browser-matching
blob with `example.com` URLs, an empty KeeAgent settings block).

## Databases

Counts: *groups* = `Group` elements under `Root` (the root group and a recycle bin included),
*entries* = `Entry` elements under `Root`, history excluded. "KDF" gives the KDBX parameters.
Key-file column: *arbitrary* = any other file, hashed with SHA-256.

| File | Origin / writer (`Generator`) | KDBX | Cipher | KDF | Compr. | Credentials | Groups / entries | Notable content |
|---|---|---|---|---|---|---|---|---|
| `k3_aeskdf6000_salsa20_pw.kdbx` | keepass-rs `test_db_with_password.kdbx` (KeePass 2.x) | 3.1 | AES-256 | AES-KDF 6000 | gzip | password `demopass` | 5 / 6 | Salsa20 inner stream; KeePass sample data; custom string field; history (2 and 1 versions); recycle bin; empty title and user name entry |
| `k3_aeskdf1m_salsa20_pw_attachments.kdbx` | keepass-rs `test_db_kdbx3_with_attachments.kdbx` (generator `t`, KeePassXC-style custom data) | 3.1 | AES-256 | AES-KDF 1,000,000 | gzip | password `demopass` | 1 / 2 | Attachments in `Meta/Binaries`: `a.txt`, `b.txt`, `empty.txt` on `first`; `c.txt` on `second`. Slow KDF: ignored-by-default tests |
| `k3_aeskdf6000_chacha20inner_pw.kdbx` | keepass-rs `test_db_kdbx3_with_chacha20_protected_fields.kdbx` (generator `IJ`) | 3.1 | AES-256 | AES-KDF 6000 | gzip | password `password` | 2 / 1 | ChaCha20 inner stream in a 3.1 file; non-ASCII title (em dash) |
| `k3_aeskdf100_keyfile_arbitrary.kdbx` | keepass-rs `test_db_with_keyfile.kdbx` (KeePassXC) | 3.1 | AES-256 | AES-KDF 100 | gzip | key file `keyfile_arbitrary128.key` only | 1 / 1 | key file form: arbitrary (128 random bytes) |
| `k3_aeskdf100_keyfile_xmlv1.kdbx` | keepass-rs `test_db_with_keyfile_xml.kdbx` (KeePassX) | 3.1 | AES-256 | AES-KDF 100 | gzip | key file `keyfile_xmlv1.key` only | 5 / 6 | key file form: XML 1.0 (base64); nested groups, empty groups, history |
| `k41_aeskdf1820589_aes_pw_history.kdbx` | keepass-rs `test_db_kdbx4_with_password_aes.kdbx` (KeePassXC) | 4.1 | AES-256 | AES-KDF 1,820,589 | gzip | password `demopass` | 1 / 1 | tags; 3 history versions; expiry. Slow KDF: ignored-by-default tests |
| `k41_aeskdf100_aes_pw_customdata.kdbx` | keepass-rs `test_db_kdbx41_with_password_aes.kdbx` (KeePass 2.x) | 4.1 | AES-256 | AES-KDF 100 | gzip | password `demopass` | 3 / 4 | 4.1 features: group tags and notes, entry custom data (`KPRPC JSON`), named custom icon, moved entries, history, `QualityCheck`; public custom data |
| `k40_aeskdf10_aes_pw.kdbx` | keepass-rs `test_db_few_rounds.kdbx` (KeePassXC) | 4.0 | AES-256 | AES-KDF 10 | gzip | password `demopass` | 1 / 1 | fastest KDF in the corpus: used for the many-offset damage tests and the FFI and Swift tests; entry `test entry`, user `jdoe`, password `hunter2` |
| `k40_argon2d_aes_pw.kdbx` | keepass-rs `test_db_kdbx4_with_password_argon2.kdbx` (KeePassXC) | 4.0 | AES-256 | Argon2d t=1, m=1 MiB, p=2, v1.3 | gzip | password `demopass` | 1 / 2 | one entry with empty title, user name and password |
| `k40_argon2d_twofish_pw.kdbx` | keepass-rs `test_db_kdbx4_with_password_argon2_twofish.kdbx` (KeePassXC) | 4.0 | Twofish | Argon2d t=1, m=1 MiB, p=2 | gzip | password `demopass` | 1 / 1 | |
| `k40_argon2d_chacha20_pw.kdbx` | keepass-rs `test_db_kdbx4_with_password_argon2_chacha20.kdbx` (KeePassXC) | 4.0 | ChaCha20 | Argon2d t=1, m=1 MiB, p=2 | gzip | password `demopass` | 1 / 1 | |
| `k40_argon2id_aes_pw.kdbx` | keepass-rs `test_db_kdbx4_with_password_argon2id.kdbx` (KeePassXC) | 4.0 | AES-256 | Argon2id t=1, m=1 MiB, p=2 | gzip | password `demopass` | 1 / 2 | |
| `k40_argon2id_twofish_pw.kdbx` | keepass-rs `test_db_kdbx4_with_password_argon2id_twofish.kdbx` (KeePassXC) | 4.0 | Twofish | Argon2id t=1, m=1 MiB, p=2 | gzip | password `demopass` | 1 / 1 | |
| `k40_argon2id_chacha20_pw.kdbx` | keepass-rs `test_db_kdbx4_with_password_argon2id_chacha20.kdbx` (KeePassXC) | 4.0 | ChaCha20 | Argon2id t=1, m=1 MiB, p=2 | gzip | password `demopass` | 1 / 1 | |
| `k40_argon2d_aes_keyfile_arbitrary.kdbx` | keepass-rs `test_db_kdbx4_with_keyfile.kdbx` (KeePassXC) | 4.0 | AES-256 | Argon2d t=1, m=1 MiB, p=2 | gzip | key file `keyfile_arbitrary128.key` only | 1 / 1 | key file form: arbitrary |
| `k40_argon2d_aes_pw_keyfile_xmlv2.kdbx` | keepass-rs `test_db_kdbx4_with_keyfile_v2.kdbx` (KeePassXC) | 4.0 | AES-256 | Argon2d t=1, m=1 MiB, p=2 | gzip | password `demopass` + `keyfile_xmlv2_a.keyx` | 1 / 1 | key file form: XML 2.0 (hex with check hash) |
| `k40_aeskdf100_aes_pw_keyfile_xmlv2_tabs.kdbx` | keepass-rs `test_db_kdbx4_with_keyfile_v2_alt.kdbx` (KeePass 2.x) | 4.0 | AES-256 | AES-KDF 100 | gzip | password `demopass` + `keyfile_xmlv2_b_tabs.keyx` | 7 / 2 | XML 2.0 key file indented with tabs; KeePass default group tree; `KeeAgent.Settings` custom data |
| `k40_argon2d_aes_pw_recyclebin.kdbx` | keepass-rs `test_db_kdbx4_with_password_deleted_entry.kdbx` (KeePassXC) | 4.0 | AES-256 | Argon2d t=1, m=1 MiB, p=2 | gzip | password `demopass` | 2 / 3 | recycle bin group with entry `deleted entry` |
| `k40_argon2d64m_aes_pw_totp.kdbx` | keepass-rs `test_db_kdbx4_with_totp_entry.kdbx` (KeePassXC) | 4.0 | AES-256 | Argon2d t=2, m=64 MiB, p=2 | gzip | password `test` | 1 / 1 | protected `otp` field with an `otpauth://` URI (example secret), 2 history versions |
| `k40_argon2d_aes_pw_pykeepass_history.kdbx` | keepass-rs `test_db_kdbx4_pykeepass_fields_after_history.kdbx` (KeePassXC; the upstream name refers to a pykeepass-related case) | 4.0 | AES-256 | Argon2d t=2, m=1 MiB, p=1 | gzip | password `demopass` | 2 / 2 | protected custom fields (`PIN`, `Recovery code`); fields that appear after a history entry |
| `gen_k41_chacha20_argon2id_nocomp_pw_keyfile_raw32.kdbx` | generated, `keepass` crate 0.18.9 | 4.1 | ChaCha20 | Argon2id t=2, m=1 MiB, p=2 | none | password `fixturepass` + `gen_keyfile_raw32.key` | 2 / 2 | no compression; non-ASCII title, user name and password (Latin, CJK, emoji); notes with newlines, indentation and XML-special characters; protected and plain custom fields; tags; two attachments (one empty); one history version; sub-group. No `Generator` |
| `gen_k41_twofish_aeskdf100_gzip_keyfile_hex64.kdbx` | generated, `keepass` crate 0.18.9 | 4.1 | Twofish | AES-KDF 100 | gzip | key file `gen_keyfile_hex64.key` only | 1 / 3 | key file form: 64 hex characters |
| `gen_k41_aes_aeskdf100_nocomp_pw_empty.kdbx` | generated, `keepass` crate 0.18.9 | 4.1 | AES-256 | AES-KDF 100 | none | password `fixturepass` | 1 / 0 | empty database, no compression |
| `gen_k41_chacha20_argon2id_pw_otp_refs.kdbx` | generated, `kpz create` (M3) | 4.1 | ChaCha20 | Argon2id t=2, m=1 MiB, p=2 | gzip | password `fixturepass` | 2 / 6 | one-time codes in every convention, all with the RFC 6238 seeds (`12345678901234567890`, and its 32-byte form for SHA-256): `otp` URI SHA-1 8 digits (`Codes/RFC 6238 SHA-1`, also user `alice@example.com`, password `sentinel-pw-7Q2x`, URL `https://login.example.com/`), `TimeOtp-Secret-Base32` + length 8 + period 30, `otp` URI SHA-256 8 digits, legacy `TOTP Seed` + `TOTP Settings` `30;6`, `otp` URI with `encoder=steam` and no `digits`; entry `Reference` whose user name and password are `{REF:U@T:...}` / `{REF:P@T:...}` to the SHA-1 entry. Expected at unix time 59: `94287082` (SHA-1, TimeOtp), `46119246` (SHA-256), `287082` (legacy). keepassxc-cli 2.8.0 gives the same codes for all four and resolves the references; for the Steam entry it shows 6 characters |

All use the inner stream ChaCha20 except the KDBX 3.1 files with Salsa20 (`k3_aeskdf6000_salsa20_pw`,
`k3_aeskdf1m_salsa20_pw_attachments`, `k3_aeskdf100_keyfile_arbitrary`, `k3_aeskdf100_keyfile_xmlv1`).

Entries with known (title, user name) pairs are listed in `crates/kdbx/tests/common/mod.rs`.

## Key files

| File | Origin | Form | Used by |
|---|---|---|---|
| `keyfile_arbitrary128.key` | keepass-rs `test_key.key` | 128 random bytes: not XML, not 32 bytes, not 64 hex; hashed with SHA-256 | `k3_aeskdf100_keyfile_arbitrary`, `k40_argon2d_aes_keyfile_arbitrary` |
| `keyfile_xmlv1.key` | keepass-rs `test_key_xml.key` | XML 1.0, base64 key | `k3_aeskdf100_keyfile_xmlv1` |
| `keyfile_xmlv2_a.keyx` | keepass-rs `test_db_kdbx4_with_keyfile_v2.keyx` | XML 2.0, hex key, check hash `FFE4BA43` | `k40_argon2d_aes_pw_keyfile_xmlv2` |
| `keyfile_xmlv2_b_tabs.keyx` | keepass-rs `test_db_kdbx4_with_keyfile_v2_alt.keyx` | XML 2.0, tab-indented, check hash `A65F0C2D` | `k40_aeskdf100_aes_pw_keyfile_xmlv2_tabs` |
| `gen_keyfile_raw32.key` | generated | exactly 32 raw bytes (pattern `i*7+3`) | `gen_k41_chacha20_argon2id_nocomp_pw_keyfile_raw32` |
| `gen_keyfile_hex64.key` | generated | exactly 64 hex characters (32 bytes, pattern `i*11+5`) | `gen_k41_twofish_aeskdf100_gzip_keyfile_hex64` |

## Negative inputs

| File | Origin | Expected |
|---|---|---|
| `bad_version.kdbx` | keepass-rs `broken_kdbx_version.kdbx` | KDBX signatures, then major version 42: `Unsupported(Version { major: 42, minor: 0 })` |
| `bad_random_data.kdbx` | keepass-rs `broken_random_data.kdbx` | 1024 random bytes: `NotKdbx` |
| `kdb1_pw.kdb` | keepass-rs `test_db_kdb_with_password.kdb` | KeePass 1.x (KDB) signature, password `foobar`: `Unsupported(Kdb)` |

## Not copied, and gaps

- keepass-rs `test_db_kdb3_with_file_larger_1mb.kdbx` (2 MB: too large), `test_db_with_challenge_response_key.kdbx`
  (needs a challenge-response answer), `test_db_kdbx41_features.kdbx` and `test_db_kdbx4_with_totp_sha512_entry.kdbx`
  (kept the corpus small; both inspected, nothing personal), `inner_xml_with_custom_fields.xml` (not a database).
- No file from KeePass or KeePassXC themselves was available here (KeePassXC is not installed): the
  "KeePass" and "KeePassXC" files come through keepass-rs. Live interop in CI will add files
  written by a current `keepassxc-cli`.
- Still missing: KDBX 3.1 without compression; Argon2 with large memory or many lanes; Salsa20
  inner stream in KDBX 4; custom icons and large attachments in a KDBX 4 file; entry references;
  non-ASCII everywhere in a file written by KeePass or KeePassXC; a large database (generated by
  script when the speed tests come, not stored).
