# M3 review: core services, sealing and the FFI

Three reviews of the M3 code, each blind to the others and to the authors' notes:

- a Claude Opus subagent on the generator, the strength estimate and search;
- Gemini (through `agy`) on one-time codes, references and URL matching;
- a Claude Opus subagent on session-key sealing and the FFI boundary. A Codex run on the
  same slice listed only what it found sound, so it was repeated with Opus.

Every finding below was checked against the code before it was fixed. Commits are on
`main`.

## Fixed

| # | Area | Severity | Finding | Fix |
|---|---|---|---|---|
| 1 | URL matching | Critical | `http:user@example.com` read as scheme-less `user@host`, so an `https` credential was offered to a plain-HTTP or non-web URL at the Exact level. | A known scheme is never user info; a network scheme needs `//`; a request without scheme may not carry user info. |
| 2 | URL matching | High | A stored `ssh://`, `ftp://` or `ws://` URL matched a bare-domain request (what AutoFill passes). | Only web schemes match a request without scheme; stored `http` reaches at most Host there. |
| 3 | URL matching | High | A hex last label (`192.0.2.0x1`) escaped the IPv4 check, so different addresses shared a "registrable domain". | WHATWG "ends in a number": such hosts are parsed as IPv4 in every WHATWG form or refused. |
| 4 | URL matching | Medium | `\` did not end the authority in one place; `/app1/../app2` passed a path-scoped Exact match. | `\` ends the authority everywhere; dot segments are removed before the path test. |
| 5 | One-time codes | High | Secret buffers (URI, encoders, decoders, code text) reallocated unwiped. | Reserved to their final size before the first secret byte; digest and truncation bytes wiped. |
| 6 | One-time codes | Medium | A blank or control-character secret written back raw vanished or broke the XML; unknown `encoder=` values and empty secrets were accepted; `TimeOtp-Length` outside 6 to 8 written; a URI in `TOTP Seed` could be duplicated as `otp`. | Raw form only when safe, else Base32; errors for unknown encoders and empty secrets; length 6 to 8; the seed URI is updated in place. |
| 7 | References | High | Token text copied into an unwiped uppercase string; output limit checked only after copying a whole referenced field (10 MB × 1,024 tokens). | Compared in place; the limit is checked on every write and over-long fields are not opened. |
| 8 | References | Medium | A needle of only combining marks matched the first entry; needles not wiped; cycles keyed by UUID (nil or duplicate UUIDs gave false cycles). | Empty needle finds nothing; wiped buffers; cycles keyed by entry address. |
| 9 | Strength | Medium | Passphrases overrated (each separator a full character); `1q2w3e4r`, `!@#$%^&*`, `pokemon1` rated Fair; text past 256 characters costed per character (`"a" × 275` VeryStrong); weaknesses reported outside the winning cover. | Word-based passphrase costing with one shared separator; zig-zag walks, shifted digits, decorated common words, a list of about 700; a linear whole-string period check; only cover weaknesses reported. |
| 10 | Generator | Low | Control characters and combining marks accepted as extra characters; separator length unbounded. | Refused; separators up to 32 characters. |
| 11 | Search | Low | `title: foo` dropped the prefix; query text not wiped; `ſ` not folded. | Prefix applies to the next term; wiped buffers; `ſ` folds to `s`. |
| 12 | Search, FFI | Low | Search copied every folded field into an unwiped growing buffer; `entries()` built a snapshot of every entry per keystroke. | Wiped, never-reallocating buffer; snapshots only for hits. |
| 13 | Argon2 | Medium | A cancelled Argon2 worker kept key material after `lock()`; cancel-and-retry stacked workers (GiB each). | One worker per process, a new run waits for it (still cancellable); `argon2_worker_running()` reports it. The rest is a documented limit. |
| 14 | XML reader | Medium | Value text split by entity references or CRLF grew its buffer unwiped (unprotected passwords before sealing); normalised copies and failed base64 decodes dropped unwiped. | Copy-and-wipe growth everywhere; sized-once buffers. |
| 15 | FFI | Medium | Credentials and edit values dropped unwiped on early errors (bad time, locked vault, bad id, refused edit). | UniFFI custom types over `SecretBytes`/`SecretString`; `FieldValue::Plain` holds `Text`. |
| 16 | FFI | Low | Generated passwords and strength input crossed as `String`. | `Data` both ways. |
| 17 | Sealing | Low | A secret-named `String` element of odd shape, kept as unknown, stayed plaintext. | Sealed as `SealedText`; written back as the same text. |
| 18 | Snapshots | Low | A password in URL user info went to Swift in every snapshot. | Dropped from snapshot URLs; `reveal` keeps it. |
| 19 | XML writer | Medium | Found while fixing 17: text beside child elements was read but not written, so verification refused to save such a file (nothing was lost). | Written after the start tag; read as trimmed segments joined with newlines. |

## Open, for a later milestone

| Item | When |
|---|---|
| `lock()` waits for a running save, verify or merge (they hold the vault's mutex through the KDF): run the KDF outside the lock, or have the Swift actor cancel the token before locking. | M4 |
| Best-effort `mlock` of key buffers. | M4 |
| UniFFI transfer buffers and Swift's copies of secrets are not wiped; one-time codes and edit values are Swift `String`s. | Accepted (documented in SECURITY_DESIGN.md) |
| The common-password list is hand-written (about 700 entries). A larger list from a permissive source would need a download and the owner's word. | Owner |

## Checks after the fixes

415 Rust tests (7 more in release) pass; `cargo fmt`, `clippy -D warnings` clean; 12 Swift
tests pass through the XCFramework; `otpauth` and `refs` fuzzed 15 minutes each.
