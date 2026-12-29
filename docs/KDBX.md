# KDBX: format notes and compatibility

What `kpz-kdbx` must read and write, and the conventions `kpz-core` follows on top. Written
from public documentation and general knowledge of the format, not from other apps' source
(D5). Anything marked **verify** must be confirmed against the documents below or against
files written by other apps before code relies on it.

## Sources

- KeePass help centre: "KDBX 4" and "KDBX 4.1" format pages, and the key-file format page
  (keepass.info/help/kb/).
- W. Palant, "Documenting KeePass KDBX4 file format" (2023), an independent description.
- RFC 6238 / RFC 4226 (TOTP/HOTP), RFC 9106 (Argon2), the WebAuthn specification.
- Files written by KeePass 2.x, KeePassXC, KeePassium, KeePassDX and Strongbox.
- The `keepass` crate (MIT) as a differential test oracle and readable reference.

## Compatibility matrix

| | Read | Write |
|---|---|---|
| KDBX 4.1 | yes | yes (the only format we write) |
| KDBX 4.0 | yes | saved as 4.1 |
| KDBX 3.1 | yes | saved as 4.1, after the user agrees to the upgrade |
| KDBX 2.x / 3.0, KDB (KeePass 1.x) | no | no (import is a later idea) |
| Cipher AES-256-CBC | yes | yes |
| Cipher ChaCha20 | yes | yes (default for new databases) |
| Cipher Twofish-CBC | yes | yes, only to keep an existing database's choice |
| KDF Argon2id, Argon2d | yes | yes (Argon2id default) |
| KDF AES-KDF | yes, both ids | yes, only to keep an existing database's choice; always with id `C9D9F39A-628A-4460-BF74-0D08C18A4FEA` |
| Compression gzip / none | yes | yes |
| Inner stream ChaCha20 | yes | yes |
| Inner stream Salsa20 | yes | no |

A database keeps its cipher, KDF and parameters unless the user changes them. Unknown
cipher or KDF identifiers give a clear "unsupported" error, never a guess.

## Container layout (KDBX 4)

1. **Signatures and version:** `0x9AA2D903`, `0xB54BFB67`, then minor and major version
   (4.1 is `0x00040001`).
2. **Outer header:** records of id (1 byte), length (4 bytes; 2 bytes in KDBX 3), data:
   cipher id, compression flags, master seed, encryption IV, KDF parameters and public
   custom data (both "variant dictionaries"), end of header. KDBX 3 instead carries
   transform seed and rounds, stream start bytes, and the inner-stream id and key.
3. **Header check:** SHA-256 of the header bytes, then HMAC-SHA-256 of them. The hash
   catches damage; the HMAC, keyed from the credentials, catches a wrong key or tampering.
4. **Payload:** an HMAC block stream. Each block is authenticated before it is decrypted.
   After decryption and optional gzip: the **inner header** (inner-stream id and key, then
   attachments as binaries with a flags byte), then the XML document.

KDBX 3.1 differs: no header HMAC, a hashed block stream inside the encryption, stream start
bytes as the key check, the header hash and attachments inside the XML, times as ISO 8601
text instead of base64 seconds since year 1.

### Keys

- Each credential part is reduced to 32 bytes; the parts are concatenated in a fixed order
  (password, key file, then other providers) and hashed with SHA-256 to the composite key.
- The KDF turns the composite key into the transformed key, using the seed and parameters
  from the header.
- Cipher key = SHA-256(master seed, transformed key). The HMAC keys derive from SHA-512 over
  the same inputs plus a constant, then per block from the block index.
- Protected fields in the XML are additionally encrypted with the inner random stream, in
  document order. **The order matters:** reading or writing protected values out of order
  corrupts them, which is the classic way KDBX writers lose data.

### Key files

All forms other apps accept: XML version 1 (base64 key), XML version 2 (hex key with a
check hash), a 32-byte file, a 64-hex-character file, and any other file (hashed with
SHA-256). New key files are written as XML version 2.

### Hardware keys

Challenge-response with HMAC-SHA1: the device's response becomes one more part of the
composite key. Implemented in `kpz-hwkey` (`crates/hwkey`) as we believe KeePassXC does it:

- **Challenge:** for KDBX 4 the KDF seed (AES-KDF seed or Argon2 salt, 32 bytes), handed to
  the transport as it is; padding the device protocol needs is the transport's job.
- **Part:** SHA-256 of the 20-byte response, appended after the password and key-file parts.
  The one place that decides this is `kpz_hwkey::key_part`.
- **KDBX 3.1:** refused (`UnsupportedFormat`) before the device is asked; the 3.1
  convention is not known to us.
- **Saves:** the KDF seed is renewed on every save (D18), so a save asks the device again
  with the NEW seed (`kpz_hwkey::prepare_save`) before anything is written; a missing
  device fails the save cleanly.

**Not verified:** the challenge, the hash and the position are beliefs. Verify them
black-box against a database KeePassXC protects with a YubiKey (M7 hand check,
[work/m7-hwkey.md](work/m7-hwkey.md)).

## Lossless policy (D4)

- The XML reader keeps every element and attribute it does not model, attached to its
  parent in order, and the writer puts them back.
- Known elements are written in the order KeePass writes them; a missing optional element
  stays missing rather than being written with a default.
- Kept verbatim: custom data at every level (with modification times), public custom data
  in the header, unknown header records, custom icons, deleted-object records, entry
  history, per-entry auto-type settings, binaries that nothing references.
- Never "repaired" silently: duplicate UUIDs, odd timestamps, unknown icon numbers. Repairs
  are explicit, reported actions.
- Tests enforce this: open and save every fixture, then compare the decrypted XML
  structurally with the original (see [TESTING.md](TESTING.md)).

## Details that are easy to get wrong

- Strings are UTF-8 exactly as entered. No Unicode normalization of passwords.
- KDBX 4 times are base64 of a 64-bit count of seconds since 0001-01-01 UTC; KDBX 3 uses
  ISO 8601. Keep the precision we were given.
- UUIDs are base64 of 16 bytes. A zero UUID means "none".
- XML: characters that are invalid in XML 1.0 can appear in old files; read leniently,
  write correctly. Edits and imports leave such characters out of plain text, since a save that drops them
  would fail its own check. Protected values are written encoded and keep them.
- "Protect in memory" flags in `Meta` say which standard fields get protected by default;
  each value's own `Protected` attribute is what the file actually does.
- KDBX 4.1 added: tags on groups, previous parent group, per-entry quality-check flag,
  custom icon name and modification time, modification time on custom data items.
- Removing a custom icon (M5) records a `DeletedObject` with the icon's UUID, and a
  merge does not bring back an icon whose deletion is at or after its last change. Icons
  stay referenced by history versions, which are not rewritten. Not yet checked
  black-box against other apps.
- The master seed and IV are fresh for every save. The KDF seed is renewed on every save
  by default too, as KeePassXC does (observed below); `SaveOptions::renew_kdf_seed` can
  keep it for quick unlock and hardware keys ([BACKLOG.md](BACKLOG.md)).
- Times have whole seconds, and apps tell versions of an entry apart by their
  modification time. We never write two versions of one entry with the same time: an
  edit within the same second as the last change joins it instead of adding history.
- Size limits on every length field before allocating: headers, blocks, binaries and
  decompressed output are all attacker-controlled.

## Observed behaviour of other apps (black box)

From running `keepassxc-cli` 2.8.0 against files we write and files it writes; the
automated checks are `crates/cli/tests/interop.rs`. No source was read (D5).

- **New files:** `db-create` and `import` write KDBX 3.1 with AES-KDF tuned to a target
  time (at least 100 ms); the desktop app's defaults may differ.
- **AES-KDF id in KDBX 4 files:** files from KeePass and KeePassXC carry
  `C9D9F39A-628A-4460-BF74-0D08C18A4FEA`, the KDBX 3.1 id. KeePassXC also reads
  `7C02BB82-79A7-4AC0-927D-114A00648238`; KeePassium refuses it ("Unsupported KDF").
  KeePassZero up to Apple build 8 and Beta 1 wrote the second one.
- **Saving keeps the format and KDF** of a KDBX 4.1 file we wrote, and **renews the KDF
  seed** (salt) along with the master seed.
- **Deleting a group for good records a deletion for the group and everything inside**,
  each subgroup and entry. Our merge rule (a group deletion wins only when the deleting
  side knew every object inside) therefore lets KeePassXC's group deletions through.
- **Rewriting a version changes its form, not its content:** fields come out in another
  order, an empty password is marked protected, an empty `DefaultSequence` element is
  added, tags `a;b` become `a,b`. Merge compares versions with these differences
  ignored, so a version KeePassXC rewrote is not added to history a second time. The same
  holds for defaults it writes where a file has none: icon 0, auto-type on with
  obfuscation 0, and empty standard fields.
- **Merge** identifies history versions by modification time and warns ("conflicting
  changes") when one time has two contents; it then keeps its own side. A tie between
  two copies changed in the same second is reported the same way.
- **Merge re-adds an entry** that the target had deleted for good when the source still
  has it in the recycle bin (seen once; deletion time later than the source's change).
  Not something we copy.
- **An Argon2 memory size that is not a whole number of KiB** is rounded down there; we do
  the same.
- `attachment-export --stdout` decodes the bytes as text (lossy for binary data);
  exporting to a file is exact.

## Conventions on top of the format (D14)

Rows marked **verified** were checked black-box against `keepassxc-cli` 2.8.0
(`crates/cli/tests/interop.rs`); the rest still need that before code relies on them.

| Feature | Convention to follow |
|---|---|
| One-time codes | **Verified** (M3). An `otp` entry attribute holding an `otpauth://` URI (KeePassXC). Also read: KeePass 2.x's `TimeOtp-*` and `HmacOtp-*` attributes (secret as UTF-8, hex, base32 or base64) and the older `TOTP Seed` / `TOTP Settings` (`period;digits`, `S` for Steam) pair; precedence in that order. KeePassXC reads all three and gives the same codes as we do. Written back in the entry's own form, or as an `otp` URI when that form cannot express the settings. Steam: `encoder=steam`; without a `digits` parameter KeePassXC shows 6 characters, we show Steam's 5, and we always write `digits=5`. A setup link (D32) replaces the entry's code in the form that is read, and removes what other forms still hold. |
| Passkeys | Entry attributes with the `KPEX_PASSKEY_` prefix as KeePassXC stores them; see "Passkeys" below. |
| Extra URLs | Attributes `KP2A_URL`, `KP2A_URL_1`, ... as used by several apps for additional URLs to match. |
| Browser extension | Association keys and per-entry browser settings in custom data, under the keys KeePassXC-Browser uses, so an already paired browser keeps working. |
| Password checks | An entry with `QualityCheck` set to `False` (KDBX 4.1) is left out of the health report, as is one with the older custom-data item `KnownBad`. Leaving an entry out writes `QualityCheck`. |
| Recycle bin | The `Meta` recycle-bin settings; deleting moves to the bin when enabled and records deleted objects when removed for good. See "Recycle bins and merging" below. |
| Favourites | KDBX has none. The tag `Favorite` marks one, also in imports; `Favorites`, `Favourite` and `Favourites` in any case count too. Not checked yet against another app's favourites. |
| References and placeholders | **Verified** for `{REF:U@T:..}` / `{REF:P@T:..}` (M3): KeePassXC resolves references we store. `{REF:...}` with every letter of KeePass's help page and the entry, URL-part, group and database placeholders are resolved for display, copy and AutoFill, and stored unresolved. Environment variables, commands, date/time and auto-type key codes are never resolved. Search looks at stored, unresolved text. |

## Recycle bins and merging

A file names at most one recycle bin, so copies of one database that each make their own are
a trap. Rule 7 in `crates/core/src/merge.rs` has the details.

- **The first bin has the same UUID on every device:** the first 16 bytes of the SHA-256 of
  the bytes `KeePassZero recycle bin`, a zero byte and the root group's UUID. An identifier,
  not a secret. If that UUID is in use or a deletion record names it (the bin was deleted for
  good or its creation undone), or the root group has none, the UUID is random.
- **Two different bins** still come from such cases and from other apps. The merge keeps the
  one with the later `RecycleBinChanged` (on a tie the smaller UUID). The other one becomes a
  plain group directly inside it, so what either side deleted stays deleted, and emptying the
  bin takes both. Its `LocationChanged` is the winner's `RecycleBinChanged`, unless it moved
  later: no time comes from the clock. Bins already inside each other change places when
  needed, and a bin that is switched off joins in the same way. **Verified**: `keepassxc-cli`
  opens such a file and lists the inner group.
- **A bin only one side has** stays the bin, also when the other side changed its bin setting
  later or deleted the bin without knowing everything in it.
- **Refused**, with both copies left as they were: one side's bin is an ordinary group on the
  other and holds something there that the first side never had in its bin (it would be
  deleted by the merge); a bin's UUID does not name exactly one group; one side's bin is the
  other's root group; or the inner bin would nest deeper than 128 groups.

## Passkeys

Source: the attribute names KeePassXC publicly uses for its passkeys (they show as plain
attributes in any KeePass app); nothing was taken from any KeePass app's source (D5). `kpz-core/src/passkey.rs` reads and writes:

| Attribute | Value | Protected |
|---|---|---|
| `KPEX_PASSKEY_CREDENTIAL_ID` | credential id, base64url without padding (ours: 32 random bytes) | no |
| `KPEX_PASSKEY_PRIVATE_KEY_PEM` | P-256 private key, PKCS#8 PEM (`BEGIN PRIVATE KEY`), LF line ends | yes |
| `KPEX_PASSKEY_RELYING_PARTY` | relying-party id (a domain, stored lower case) | no |
| `KPEX_PASSKEY_USERNAME` | the account's user name at the relying party | no |
| `KPEX_PASSKEY_USER_HANDLE` | user handle, base64url without padding | no |

Reading accepts base64url or standard base64 with or without padding, and PEM with CRLF.
A new passkey entry also gets the rp id as `Title`, the user name as `UserName` and
`https://<rp id>` as `URL`; a passkey added to an existing entry fills only those that are
empty, and an entry that already holds a passkey is refused. An entry counts as holding a
passkey when the private-key attribute is not empty.

What we answer: authenticator data with flags UP, UV, BE and BS (a key in a database file
is copied, backed up and synced with it; macOS refuses a new passkey without BS), signature
counter 0 always, AAGUID all zeros, attestation format "none", COSE key EC2/P-256/ES256 in canonical CTAP2 order; signatures are ES256
(deterministic ECDSA, RFC 6979) in ASN.1 DER.

**Verified (black box, `keepassxc-cli` 2.8.0):** a database with a passkey made here opens
in `keepassxc-cli`; `show --all` lists the five attributes with our names and values and
reports the private key as `PROTECTED` unless `-s` is given; the PEM reads back whole.

**Not verified yet:** that the KeePassXC app (GUI and browser extension) offers a passkey
made here and signs in with it, and the other way round; which flags KeePassXC sets (a
relying party may refuse a credential whose BE flag changes between apps); whether
KeePassXC writes other attributes or tags with a passkey. These are hand checks for M6
(ROADMAP "done when").

## New databases

Defaults for a database created here: KDBX 4.1, ChaCha20, gzip, Argon2id. The Argon2 memory
default is chosen in M2 after measuring what the AutoFill extension can afford
([SECURITY_DESIGN.md](SECURITY_DESIGN.md)); iterations are tuned to a target unlock time on
the creating machine. Recycle bin on, history limited by count and size as KeePass does.
The size limit (6 MiB unless changed) counts attachments, and the oldest versions go first:
an entry with a larger attachment therefore loses its history at the next edit.
`Meta` is written without a default user name, and the generator field names this app.
