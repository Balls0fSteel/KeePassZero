# Security review of the engine (M2)

Done 2026-12-17, at the end of M2, as [SECURITY_DESIGN.md](../SECURITY_DESIGN.md#reviews)
asks. Scope: `kpz-kdbx` (container, crypto wiring, keys, XML), `kpz-core` (model, edits,
save, merge), `kpz-store` (safe saving) and `kpz` (the CLI) at commit `57e2809` plus the
fixes listed here.

## How

Three reviews ran in parallel, each on one slice and blind to the others, followed by
checks against the code before anything was fixed:

| Slice | Reviewer |
|---|---|
| Cryptography wiring, keys, secret hygiene in `kpz-kdbx` | Claude Opus subagent |
| Hostile input: limits, recursion, panics, KDF cost, tampering | Codex (gpt-6.3-astra) |
| Safe saving, CLI input and output, secret leaks across crates | Gemini (via `agy`) |

The Codex run declined to give concrete triggers and answered with hardening priorities
instead; those are under "Later". Alongside: the fuzz runs and the interop tests of
the same day ([TESTING.md](../TESTING.md)), and a probe of group nesting depth by the
orchestrator. All reviewers are AI models; this is not an independent human audit, which
is still worth having before 1.0 (see "Reviews" in SECURITY_DESIGN.md).

## Found correct

- **KDBX 4 order of operations:** header SHA-256 before the KDF, header HMAC (key index
  2^64 - 1) before any decryption, every block's HMAC (index, length, data) before its
  data is used, the empty final block required; truncation and reordering detected. All
  MAC checks run in constant time (`hmac::verify_slice`).
- **KDBX 3.1:** block alignment and length checked before the KDF; wrong start bytes and
  bad padding are "wrong key"; hashed blocks check index and SHA-256.
- **Cipher and stream wiring:** cipher key SHA-256(master seed ‖ transformed key); IV
  length checked per cipher; padding from the audited `cbc` crate; ChaCha20 (IETF) inner
  stream from SHA-512 of the key; Salsa20 for 3.1 reading; ArcFour refused.
- **Saving:** fresh master seed, IV and inner-stream key from the OS on every save, KDF
  seed renewed by default (D18); no key or nonce reuse even when the KDF seed is kept.
- **Keys:** composite key order (password, key file, extra parts); key-file forms tried
  in the usual order; XML v2 key files need a matching check hash.
- **KDF parameters:** every Argon2 and AES-KDF parameter range-checked, with a total
  work limit.
- **Parsers:** checked arithmetic and bounded slices in the header, variant dictionary
  and inner header; gzip output bounded; XML parsed with an explicit stack and limits on
  depth and element count; no DTD entity expansion.
- **Errors and output:** every error type carries static text, numbers or `ErrorKind`
  only; the CLI never prints paths, never takes passwords as arguments and escapes
  control characters.
- **Safe saving:** exclusive temporary file (0600), the original untouched on every
  failure before the rename, backup names that do not reveal the database name.

## Findings fixed

| # | Severity | Finding | Fix |
|---|---|---|---|
| 1 | High | `--password-stdin` at end of input gave an empty password, so `create` or `passwd` could write a database with no password by accident. | End of input is an error; an empty line is still an empty password. |
| 2 | High | `kpz create` checked that the file did not exist, then replaced whatever was there by the time it saved. | `kpz_store::save_new` ends with a hard link, which never replaces a file; a dangling link is refused too. |
| 3 | Medium | The engine saved with an empty composite key: a file anyone can open. | `Error::NoCredentials` from `kpz_kdbx::save`. |
| 4 | Medium | Reading KDBX 3.1 grew the plaintext buffer, freeing old copies unwiped. | Reserved to the input size. |
| 5 | Medium | Save verification compared counts and UUIDs only. | It compares the whole document and every attachment's bytes and flags. |
| 6 | Medium | `kpz edit` `set` stored a password (or any protected field) unprotected. | `set` protects what is protected, what the database protects and what is named like a secret (`Vault::should_protect`). |
| 7 | Medium | `kpz passwd` opened a file changed meanwhile with the new credentials, so the merge failed. | It opens it with the old ones. |
| 8 | Medium | The temporary file was read back and given its mode by path, so a writable shared folder let someone swap it in between; a new backup folder was world-readable. | Read-back and `set_permissions` go through the open handle; new backup folders are 0700. |
| 9 | Low | Edits could nest groups deeper than a file may (the XML limit is 256 levels), and such a vault could never be saved. | At most 128 levels through edits (`EditError::TooDeep`). |
| 10 | Low | Key files: CDATA key data was ignored (a different key from other apps, no error); an entity reference was dropped. | CDATA read; an entity reference in key data is refused. |
| 11 | Low | Further heap copies of secrets from growing buffers: extra key parts, XML key-file text, compressed 3.1 attachments, CLI script values. | Reserved, grown into fresh buffers, or moved instead of copied. |
| 12 | Low | `FieldValue`'s `Debug` showed the length of a password. | Fully redacted. |
| 13 | Low | `gunzip` panicked with a limit below 4 KiB (found while fixing 11). | Capacity computed without `clamp`. |
| 14 | Low | The CLI printed new UUIDs before the save, which could still fail; a bad `--cipher` or `--kdf` gave exit 5; a backup name collision aborted the save. | Output after the save; exit 1; a new name is tried. |

Every fix has a regression test.

## Accepted, with reasons

- **Data after the final HMAC block is ignored** (raised twice). It is not
  authenticated, changes nothing we read, and a save drops it. Refusing the file would
  lock a user out of intact data because of an appended byte.
- **Non-constant-time comparisons** of the KDBX 3.1 stream start bytes and of the XML key
  file's 4-byte check hash. The first compares data decrypted with the user's own key,
  the second a checksum of the key file the user holds; neither timing tells an attacker
  anything they could not compute.
- **`Debug` of the outer header shows unknown header records and public custom data.**
  Both are stored in clear in the file; nothing in them is secret by the format.
- **Gzip state is not wiped.** The decoder and encoder keep about 32 KiB of plaintext XML
  in buffers `flate2` frees unwiped. Our own buffers are wiped. Listed under Memory in
  SECURITY_DESIGN.md.
- **No lock across the final check and the rename.** Another app saving in that moment
  (milliseconds after a full verification) wins and our save replaces it. Other KeePass
  apps take no lock we could share; the Apple apps use file coordination (M5).

## Open, for a later milestone

| Item | When |
|---|---|
| A hostile file can ask for up to about an hour and 4 GiB of KDF work, before any integrity check in KDBX 3.1. Apps show the KDF cost and ask before an unusual one; the AutoFill extension gets a far lower cap. | M4, M6 |
| A KDBX 3.1 file without `HeaderHash` (old writers) does not authenticate its inner-stream records: altered, they turn protected values into garbage without an error, and an upgrade save would make that permanent. Warn before upgrading such a file. | M4 |
| Hardening from the Codex review: one memory budget across decompression, XML and model; iterative traversal of trees; indexed merge for large vaults; budgets for key-file parsing. Today the XML limits bound all of these. | M9 |

## Note: M9 hardening of the Codex items

Three of the four items in the table row above are done; the row stays as history.

- One memory budget: done. `MemoryBudget` (`crates/kdbx/src/budget.rs`), 2 GiB, charged by
  the block stream, gunzip, the XML reader and the model build; `LimitExceeded("memory")`.
- Iterative traversal: done where a hostile file could matter (XML reader already was;
  `Vault::groups`, merge indexing, pool fix-up, reference resolution, element reseal and
  visit are now explicit-stack). Group nesting past 128 is refused on open. Model
  parse/serialize/seal and `Element`/`Group` drop still recurse, at most 128 to 256
  levels, tested on a 512 KiB stack in release builds. A tree built by hand (not read)
  could still overflow on drop; nothing reads one.
- Budgets for key-file parsing: done (256 MiB cap, no XML pass over large or non-XML files).
- Indexed merge for large vaults: not done; still open for M9.

## Done in M3

- Protected values are sealed in RAM under a per-vault session key (ChaCha20, counter
  nonces); fields named like secrets but stored unprotected are sealed too.
- Unprotected field values, custom data values and KDBX 3.1 `Meta/Binaries` text are
  held in buffers wiped on drop. Argon2 associated data needs nothing: it is stored in
  the file's public header. The remaining plain strings are listed in
  SECURITY_DESIGN.md (Memory).

## Cleared as not a problem

- The text of a protected value kept briefly after a failed decode in the XML reader is
  base64 of the masked bytes, not plaintext.
- Recursion over groups in the model is bounded by the XML depth limit for files we
  read and by finding 9 for vaults built by edits.
