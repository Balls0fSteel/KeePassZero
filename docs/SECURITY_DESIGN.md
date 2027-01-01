# Security design

What VaultBadger protects, how, and where the protection ends. Decision numbers refer to
[DECISIONS.md](DECISIONS.md). To report a vulnerability see [SECURITY.md](../SECURITY.md).

## Threat model

**Protected against:**

- Someone who obtains the database file (stolen device, cloud provider, backup, shared
  folder): the file is only as weak as its credentials and KDF settings.
- Someone who modifies the file: KDBX 4 authenticates the header and every block.
- Malformed or hostile files: parsers reject them without crashing or over-allocating.
- A locked app: after locking, no key material or decrypted content remains in our memory.
- Casual exposure while unlocked: clipboard history, screen sharing, a glance at the
  screen, an unattended unlocked Mac.
- Loss of data through our own saving, concurrent edits, or another app's unknown fields.
- Other apps on the system reaching our stored state: sandbox, keychain access groups.

**Not protected against (stated honestly in the user documentation too):**

- Malware or an attacker running as the same user, or with administrator rights, while a
  database is unlocked. It can read our memory, log keys and capture the screen.
- A compromised operating system, firmware or hardware.
- A weak master password. We estimate strength and say so; we do not forbid.
- Whatever a browser extension or AutoFill target does with a credential after we hand it over.
- Swift and system frameworks keeping copies of strings we showed or the user typed. We
  minimise these but cannot wipe them (see Memory).

## Cryptography policy

- Primitives only from audited, widely used crates (RustCrypto family). We implement the
  KDBX container around them, nothing below it (D3).
- Randomness from the operating system. Fresh master seed, IV and inner-stream key on every save.
- Secret comparisons in constant time. Authenticate before decrypting, as KDBX 4 specifies.
- Defaults for new databases: ChaCha20, Argon2id. Existing databases keep their settings;
  the app points out weak ones (few AES-KDF rounds, tiny Argon2 memory) and offers to change them.
- Every length read from a file is bounded before memory is allocated.

## Memory (D12)

- Key material, composite and transformed keys, and decrypted protected fields live in
  buffers that are zeroized on drop.
- Protected fields stay encrypted in RAM under a random per-session key and are decrypted
  only for a `reveal`, a copy, a fill, or a save.
  As built (M3): each open vault has its own 32-byte `SessionKey`; a protected value is a
  `Sealed` blob, ChaCha20 under that key with a nonce from a per-key 64-bit counter, so no
  nonce repeats under one key. There is no authentication tag: this layer keeps plaintext
  out of the heap and out of memory dumps; it is not storage encryption and needs no
  integrity check. Values that move between vaults (merge, history copies) are resealed
  under the receiving vault's key. Values of fields named like secrets are sealed even
  when the file stores them unprotected, wherever they sit (also inside elements the model
  keeps as unknown). Other unprotected field values and custom data values are held in
  `Text` (a string wiped on drop).
- Undo (M5) keeps up to 50 earlier copies of the model per vault, at most 256 MiB of
  attachment bytes in all. The copies share the vault's session key, so their protected
  values stay sealed; header and key state never roll back. What an undo brings back is dated one second
  after both states, so that a merge with another device keeps it (`kpz_core::Vault::restore_content`). Key, KDF, cipher and
  compression changes and any merge that changed something drop the copies, and so does
  a lock.
- Locking drops the vault: keys, XML and snapshots. The UI then holds only the file
  reference and the unlock form.
- Core dumps are disabled for the app and the extension (`hardenProcess()` in the FFI,
  built in M3). On Linux the size limit is 1 byte: a crash handler that
  reads dumps from a pipe gets them with a limit of 0, but not with 1. `kpz` and the terminal
  app are also marked non-dumpable, so other programs of the same user cannot read their
  memory. The GTK app cannot be: xdg-desktop-portal then refuses it file dialogs. Known limit: the terminal app's input library keeps
  the last keys in a buffer nobody can wipe, so a pasted master password can stay in memory
  after locking until later input overwrites it. Each open vault keeps its composite key and transformed keys in one page of
  its own (16 KiB, aligned), locked with `mlock` where the system allows (a failure is
  ignored) and wiped before it is unlocked on drop (`crates/ffi/src/locked.rs`, the only
  crate with `unsafe`). Short-lived copies made during an open or save are wiped but not
  locked. After a change of the master key, the previous composite key stays in that page until the
  file is replaced with a verified save under the new one: the file on disk still opens with it, and a copy changed elsewhere must merge.
- Across the FFI, snapshots carry no secret values (D7); URLs in snapshots lose the
  password part of their user info. A revealed secret, a generated password and the
  text passed to the strength estimate cross as bytes (Swift `Data`) and are held as
  briefly as the action needs. Secrets coming in (credentials, field values and
  attachment bytes of edits) are lifted straight into wiping types, so every error path
  wipes them.
- Limit: a secret shown in a text field or typed by the user exists as a Swift string the
  runtime may copy. Password fields use the system's secure field; revealed values are
  cleared from view on lock and on losing focus where practical.
- Limit: the gzip decoder and encoder (`flate2`) keep about 32 KiB of plaintext XML in
  internal buffers that are freed unwiped. Our own buffers are wiped, including when
  they grow.
- Limit: a cancelled Argon2 run cannot be stopped from inside. Its worker thread runs to
  the end, then wipes its copy of the composite key, the Argon2 memory and the result. At
  most one such worker lives per process (a new run waits for it, still cancellable), and
  `argon2_worker_running()` tells the app whether that material may still be in memory
  after a lock.
- Limit: still held as plain strings (not wiped): group names, tags, the database name and
  description, field names, the strings in FFI snapshot records (titles, user names,
  URLs), and a one-time code (a 30-second value) on its way to Swift. Attachments are
  wiped on drop but not sealed; XML attribute values are plain strings. The XML parser
  (`quick-xml`) may make short-lived unwiped copies of text that contains entity
  references. Buffers UniFFI uses to pass a revealed value to Swift, and the Swift `Data`
  or `String` that receives it, are not wiped.
  Hardware-key reports and responses (M7) are in the same class: each 8-byte feature report
  and the 20-byte response cross Swift as `Data` / `[UInt8]` copies
  (`HIDReportsAdapter.getFeature`, `HardwareKeyDevice.respond`) that are not wiped. A
  response is useful only for one KDF seed and without the other credential parts; the Rust
  side wipes its own copies. A later hardening can keep the exchange inside Rust.
- One memory budget on open (M9): `kpz_kdbx::MemoryBudget`, `limits::MAX_OPEN_MEMORY`
  (2 GiB). Each stage charges what it is about to hold (decrypted blocks, gunzip output, the
  element tree at a fixed cost per element plus its strings, then the model built from the
  tree in `kpz-core`) and releases what it drops; past the limit the open fails with
  `LimitExceeded("memory")`, a static text. The per-buffer limits (`MAX_PAYLOAD`,
  `MAX_XML_ELEMENTS`) stay as the first, cheaper line. Figures are estimates, not
  allocator measurements.
- Deep trees (M9): the XML reader builds its tree with an explicit stack and refuses more
  than `MAX_XML_DEPTH` (256) levels; opening refuses groups nested deeper than
  `MAX_GROUP_DEPTH` (128, what edits allow) with `LimitExceeded("group depth")`. The walks
  over groups and elements that cost a frame per level in a hostile file (`Vault::groups`,
  merge indexing, pool fix-up, reference resolution, element reseal and visit) use explicit
  stacks. Model parsing and serializing, sealing and drop still recurse, at most 128
  levels deep; `crates/core/tests/hardening.rs` runs a file at that depth on a 512 KiB
  stack in the release build.
- Key files (M9): a key file over `limits::MAX_KEY_FILE` (256 MiB) is refused; one over
  `keys::MAX_XML_KEY_FILE` (16 MiB) or not starting with `<` is hashed whole without an XML
  pass, so no buffer sized by the file is allocated for it.
- Nothing secret is logged (see the hard rules in AGENTS.md). Release builds contain no
  debug output of entry data; error types cannot carry field values.

## Unlock and quick unlock (D13)

Full unlock takes the credentials the database requires: password, key file, hardware key,
in any combination the format allows.

Quick unlock (Touch ID, Face ID, Apple Watch where the system offers it):

- A P-256 key is created in the Secure Enclave with access control bound to the current
  biometric set. Enrolling a new finger or face invalidates it.
- That key wraps a secret from which the database can be opened; the wrapped blob sits in
  the keychain, available on this device only and never synced.
- It wraps both the composite key and the transformed key with a fingerprint of the KDF
  seed and parameters (D20): the transformed key when the fingerprint matches (no KDF
  run), else the composite key with the full KDF. The core's material is 97 bytes: a
  version byte, the composite key, the transformed key and the fingerprint (SHA-256 over a
  tagged encoding of the KDF family, seed or salt, rounds, memory, lanes, version, secret
  and associated data; `crates/ffi/src/quick.rs`). The app adds the time of the last full
  unlock in front, inside the encrypted blob, so the date cannot be moved without Touch ID.
- A fast quick unlock does not prove the stored composite key. The first save afterwards
  runs the KDF once on it and refuses to write unless it gives the file's transformed key,
  so a save can never produce a file the user's credentials do not open.
- When another app renewed the KDF seed, the composite path opens the file and the
  material is refreshed; the date of the last full unlock stays as it was.
- It expires 7 days after the last full unlock (a setting), when the credentials change
  (the core retires the material), and when the user turns it off. Failed attempts are
  counted by the system: after its biometric lockout the button gives way to the password
  form.
- The master password is never stored, and quick unlock is off until the user turns it on
  per database.
- A file the app recognises only by its place (the recent list is off, or the file was
  deleted and made again) keeps its id, so that changes kept at a lock are found again, but
  not its quick unlock: another database may lie there now, so the user turns it on again.
- If the device has no Secure Enclave or no biometrics, the feature is unavailable rather
  than weakened.

### Windows Hello (D23)

The Windows client keeps the same D20 material in `%LOCALAPPDATA%\KeePassZero\quick`,
encrypted with DPAPI for the user. The DPAPI entropy is the SHA-256 of a Windows Hello
signature (RSA PKCS#1 v1.5, so deterministic) over a random per-file challenge; the key
lives in the Microsoft Passport key storage provider and signs only after the Hello
gesture. DPAPI alone would let any process of the user read the material; the gesture is
what the Secure Enclave key adds on the Mac. The header (dates, fingerprint) is repeated
inside the encrypted part and must match. Expiry is 7 days after the last password unlock;
files go on credential change, switching off, Hello reset and any failed open that can
never work. Hardware-key databases are refused. File names are hashes of the canonical
path. An attacker who is the same user and can complete the gesture, or who can sign with
the Hello key some other way, opens the database: the same limit as on the Mac.

## Locking (D12)

A database locks: on request; after an idle time; when the Mac sleeps, the screen locks,
the lid closes or the user is switched; when the app quits. Each trigger is a setting with
a safe default. Locking with unsaved edits saves first (auto-save is the default) and never
discards silently.

## Clipboard (D12)

- Copied secrets are cleared after a timeout (default 30 seconds, configurable), but only if
  the clipboard still holds what we put there.
- The pasteboard item is marked concealed so well-behaved clipboard managers skip it, and
  restricted to this device so it does not travel through Universal Clipboard.
- On iOS the same with the pasteboard's local-only and expiration options. The system removes the copy at its time, also
  when the app is not running, so leaving the app does not clear it (D43).
- On Windows each copy publishes `ExcludeClipboardContentFromMonitorProcessing` and
  `CanIncludeInClipboardHistory` and `CanUploadToCloudClipboard` (both DWORD 0) in the same
  open-empty-set sequence as the text, so Win+V history and cloud clipboard sync skip it. If
  one format cannot be published, the clipboard is emptied and the copy fails. Other
  clipboard utilities may still capture text.
- The clipboard is also cleared on lock and on quit if it still holds our item, except for the lock that leaving the
  iPhone app brings (D43).
- "Still ours" is the pasteboard's change count plus a private marker type with a random
  value written with each copy, both checked before clearing.
- Revealed passwords and other protected values cannot be selected as text, so they reach
  the clipboard only through the copy commands, under these rules.

## Expensive key derivations

A file can ask for up to about an hour or 4 GiB of KDF work before anything is checked
(KDBX 3.1 has no header check before the KDF; a KDBX 4 header hash needs no key either).
Before unlocking, the app reads the KDF from the header (`kdf_cost`) and, when it is
unusual (more than 200 million AES rounds, more than 1 GiB of Argon2 memory, or more than
16 GiB of memory times passes), says what it costs and asks. The answer is kept per
database for exactly that cost. Any running KDF can be cancelled.

The other end is a floor (owner decision 2026-12-19): settings below 32 MiB of Argon2
memory (d or id), below 2 Argon2 iterations, or below 100,000 AES-KDF rounds count as
weak (`kpz_core::kdf_floor`; `kdfSettingsWeakness` and `kdfCostWeakness` for the apps).
The forms for a new database, the database settings and the change of key show a warning
and still accept the values; it never refuses. New databases use Argon2id with 64 MiB,
2 iterations and 2 lanes, above the floor.

## Screen (D12)

- Optional setting: exclude the app's windows from screen capture and sharing.
- Passwords are concealed until revealed; reveal ends on lock. The app switcher snapshot on
  iOS is blanked.

## Saving (D11)

1. Check whether the file changed since it was read (size, modification time, content hash).
2. If it did, read and decrypt the newer file and merge it in. A merge that cannot decrypt
   the newer file (credentials changed elsewhere) stops and asks; it never overwrites.
3. Serialize, write to a temporary file in the same folder, read it back through the same
   handle, decrypt and parse it, and compare it with the vault in memory: counts, UUIDs,
   the whole document and every attachment. A new file is created without ever replacing
   one that appeared meanwhile.
4. Flush to disk and replace the original atomically, through file coordination on Apple platforms.
5. Keep rolling backups (count configurable) in the app's container, encrypted as they are.
   As built (M5, `DatabaseFileWriter`): the temporary file sits in the system's
   item-replacement directory for the file's volume (a sandboxed app may not create files
   beside the original), is flushed with `F_FULLFSYNC`, read back and compared byte for
   byte, then verified by the core; the backup copy is the exact version the change check
   read. The writer compares the original bytes again in bounded chunks and checks
   the metadata before `replaceItemAt`. An uncoordinated writer can still race the swap. Each step has a test that fails it on purpose.
   The store checks the exact encrypted copy before rotating older backups.
   Recovery copies from failed saves stay outside rotation. Settings exports
   a separate encrypted copy without overwriting an existing file.
   Backups: `Application Support/<app>/Backups/<database id>/`, newest 10 by default.
   The other clients write through `kpz-store`: the temporary file is
   `.kpz-<16 hex digits>.tmp` beside the database, a backup gets its name only when it is
   complete and checked, and a new file is put in place with a rename that never replaces
   (a hard link or an exclusive new file where the system has none, as on FAT). Savers wait
   for each other from the last change check to the replacement (an advisory lock on a
   file in the temporary folder, for the programs of one user). Temporary files left by an
   interrupted save go with a later save when they are a day old and the user's own. On Unix a
   save keeps the group, extended attributes and Linux access lists; if the group or list
   cannot be kept, the group gets no access. Not kept: access lists on a Mac, and the owner
   when it is someone else. `kpz` refuses read-only and hard-linked files.
6. On any failure the original file is untouched and the user is told what happened; the
   unsaved vault stays open so nothing typed is lost.

Auto-save (on by default) writes two seconds after the last edit. A lock (by hand, idle,
sleep, screen lock, user switch) and quit save first. When the file cannot take the
changes (gone, read-only, failing disk), the encrypted bytes, which open only with the
database's own credentials, are kept beside the backups (`<database id>-unsaved`) so a
lock never drops an edit; they are offered at the next unlock. A file changed by another
app or device (`NSFilePresenter`) is merged in at once. The bridge checks the database
root and merges the result back into the incoming in-memory copy to detect local edits
that the provider missed. Those edits go through the verified save even when the previous
local save succeeded. A local save cannot confirm that a provider finished uploading.

Merge follows KeePass's synchronize behaviour: objects match by UUID, the newer
modification time wins per object, the loser goes into the entry's history, moves follow
the newer location-changed time, deletions are honoured through deleted-object records.

### Windows preview

Windows stages a verified encrypted copy before attempting replacement.
If the source changed, [save-time merging](WINDOWS.md#automatic-merging-on-save)
authenticates the disk revision, checks for a matching non-nil root and
merges into the disk copy. It retains the disk header settings, favors
disk on timestamp ties and refuses ambiguous matches. One verified retry
uses the observed revision as its precondition. A later change or rejected
merge leaves a pending copy.

Normal KDBX 4 unlocks and saves also retain an exact encrypted checkpoint
in the local backup folder, keyed by a full digest of the canonical path.
It contains no additional credentials. Its existence, size and timing can
reveal usage, and a guessed path can be tested against the digest. The next
authenticated unlock can merge that copy and compatible conflict files
without user input. Automatic discovery is bounded and name-based, so
intentionally independent copies must use distinct names or folders.
See [Windows sync](WINDOWS.md#changes-while-locked-or-closed).

While unlocked, the UI also retains the verified ciphertext. The
[file monitor](WINDOWS.md#changes-arriving-after-a-save) receives local
paths and file identities only. On a stable change the worker
stages the exact previous ciphertext, re-reads under the writer lock and
applies the same authentication and merge checks. Only a merge that adds
data to the incoming version causes a write. Polling and automatic merges
do not count as user activity. No provider credentials or network API are
involved.

A lock clears the editor, visible vault, search and clipboard while an
independent save worker finishes. A late result cannot reopen the session.
If preparation or encryption fails before staging, the app locks even
though the most recent edit may be lost. See [recovery](WINDOWS.md#recovery)
for retention and the encrypted in-memory fallback. Native controls
can retain plaintext. Startup checks the Windows Error Reporting no-heap
flag. Administrator-configured dumps and debuggers remain outside that policy.

## AutoFill extension

- Runs in its own process with a tight memory limit. A database whose Argon2 memory setting
  exceeds what the extension can allocate cannot be opened there by running the KDF; this is
  why quick unlock may need to wrap the transformed key (above). The limit is measured in
  M6, and new-database defaults are chosen with it in mind.
- **Identity store trade-off.** For suggestions above the keyboard and in the password
  menu, the system keeps a list of record identifiers, service names and user names outside
  the encrypted database. This is opt-in, explained in plain words, and cleared when turned
  off or when the database is removed from the app. Without it, AutoFill still works
  through the extension's own list after unlocking.
- URL matching is done by registrable domain using an embedded public-suffix list, with
  exact-host and extra-URL rules; a credential is never offered to a different registrable
  domain unless the user picks it by hand.
- Passkeys are matched by relying-party id exactly as WebAuthn requires. A sign-in offers
  only the site's `allowedCredentials` when it names any; an identity-store pick signs
  with exactly that credential. Registration needs ES256 in the site's algorithms and is
  refused when the database already holds one of its `excludedCredentials`.
- **Saving from the extension (M6).** Fills open the database read-only; a new passkey is
  written with the app's safe save (`DatabaseFileWriter`, D11) through the read-write
  shared bookmarks the app makes: coordinated, change check, read back and verified by the
  core, backup, atomic replace. A file changed meanwhile is merged once and written again;
  other credentials, a merge conflict, an unusual or over-budget KDF in the newer file, or
  a KDBX 3.1 file (upgrade is the app's question) stop the save. The passkey is handed to
  the site only after the file holds it; on any failure the file is unchanged, the sheet
  says why, and closing it reports a failed request. The extension's backups go to the app
  group's container (`Backups/<database id>/`), or its own container without a group.
  It keeps the KDF seed, so the app's Touch ID material stays valid; a save after a Touch
  ID unlock derives once, so it gets the same memory budget as a password unlock. Cancel,
  or the sheet going away, works during the save: nothing is handed over, but a replace
  already under way still completes, so the file may hold a passkey the site never heard
  of. It is an ordinary entry the user can see and delete in the app; nothing marks it.

## Cloud storage on the iPhone (D39)

- **Network:** only the `KPZCloud` package opens connections, only over HTTPS with the system's certificate checks,
  without cookies or a cache, and only to the hosts named under [Android](#android-d34). Addresses that carry their own
  permission never get our token. The Mac app does not contain the package.
- **Sign-in:** the system's window returns the answer to this app only. It counts once, and only with the state value
  of the open question.
- **Accounts:** the lasting tokens are one keychain item, readable only on this phone and while it is unlocked, shared by
  the app and its extension. Access tokens stay in memory. A token reaches the files at the service, not
  the content of a database. Signing out removes it here and ends it at Dropbox and Google; for OneDrive,
  Microsoft's account page can.
- **Last versions seen** stay as encrypted as they came, one set for the app and one for the extension, and out of the phone's
  backup. The app deletes one when the database leaves the recent list, or on closing one that is not remembered. The
  extension deletes its own when it next runs.
- **Locking during a save** cuts the network off after 12 seconds and keeps the change in an encrypted recovery copy.

## Android (D34)

- **Network (D35-D37):** only the `:cloud` module opens connections, only over HTTPS with the
  system's certificate checks, and only to Dropbox, Google's sign-in and Drive, Microsoft's sign-in and Graph, and to the
  file addresses Graph hands out. Those never get our token. An answer to a sign-in counts once, and
  only with the state value of the question that is open.
- **The offline app (D38)** has neither that module nor the `INTERNET` permission, so Android refuses it every
  connection.
- **Cloud accounts:** the lasting token is sealed with an AES-256-GCM key in the Android
  Keystore, outside every backup. The access token stays in memory. Whoever holds the lasting
  token reaches the user's files at that service, not the content of the database. Signing out removes
  it from the phone and revokes it at Dropbox and Google; for OneDrive, Microsoft's account page can.
- **Permissions:** `tools/check-apk.sh` checks the finished package, because a library can add
  permissions.
- **Files:** a database asks for its key derivation work before any of it is done; an unusual
  cost needs the user's yes, also for a merge. Backups, the last saved version and unsaved
  changes lie encrypted in private storage and are left out of the phone's backup.
- **Quick unlock** seals the material (D20) with an RSA key pair in the Android Keystore, in
  its own chip where there is one. Saving uses the public half without asking; opening needs a
  strong biometric every time. A new fingerprint destroys the key.
- **Passkeys and filling:** a site's name counts only from a browser on Google's list with the
  right certificate. Any other app speaks for itself, and its passkey use is confirmed by name.
  Suggestions carry no password; it is read after the tap, from an unlocked database.
  A site hears of a new passkey only after the file was written and read back.
- **QR codes** are untrusted: only `FIDO:/` with digits and `otpauth:` get through. The first
  goes to Google Play services by name, so no other app can receive it.
- **Screen:** no screenshots or recents picture by default, no windows drawn over the pages that
  fill or unlock. The app's own fields are closed to autofill services and keyboards are asked
  not to learn. Accessibility services get dots for a typed password until it is shown.
- **Limits:** Kotlin strings cannot be wiped, so shown and typed values stay in memory until
  the runtime reuses it. Android hides the clipboard from apps in the background, so clearing
  it then can also remove something copied later elsewhere. A frozen process may be wiped late,
  but it locks before it shows anything.

## One-time-code setup links (D32)

- Any web page or app can open an `otpauth://` link, so it is untrusted input. The core
  checks it before anything is shown: at most 4096 bytes, time-based codes only, issuer
  and account cut to 200 characters without control or text-direction characters.
- Nothing is stored until the user picks an entry and confirms. An entry that has a code
  is never chosen for the user, and the sheet says that the code will be replaced. The
  old one stays in the entry's history, within the database's history limits.
- The link holds the seed. It stays in memory, is never logged, and is dropped when it is
  stored or cancelled, after ten minutes, and when a lock trigger fires on the Mac. On the
  phone it outlives the lock at backgrounding: the user comes from Safari and unlocks.
  Swift's copy cannot be wiped (see Memory).
- The app declares the scheme and never makes itself the default handler.

## Desktop QR screenshots

The desktop apps read an image only on request, from a chosen file or the clipboard.
They limit file input to 32 MiB, pasted data to 96 MiB and images to 24 million pixels
and 8192 per side. Decoding runs locally. No QR opens a URL. An authenticator link must
pass D32 before it can enter the normal setup flow. Bare keys are accepted only in the
text field. A screenshot or clipboard history outside the app can still contain the seed.

A browser's nearby-device QR is a temporary request, with no private key. The scanner
recognizes the same numeric `FIDO:/` form as the phone (D33). After a warning it can
redraw just that code, until closed, locked or 90 seconds have passed. Only the phone
and the browser run the exchange. Nobody should scan a request they did not start.
The app saves neither image nor request. Decoder and system image buffers are not
reliably wiped.

## Browser support (D16, D50, D51, D55)

- Off by default. Windows registers the native host separately from starting the
  listener. A sandbox may require a browser folder grant (see [BACKLOG.md](BACKLOG.md)).
- A browser must be paired per database; the pairing key is stored in that database. Every
  message after the key exchange is encrypted and authenticated.
- The socket lives in the app-group container and accepts only local connections; the app
  shows which browsers are paired and can revoke each.
- Requests are answered only while the database is unlocked, and only after a question. For a
  fill or a one-time code the user can answer for the site **until the database locks** (D44).
  That answer holds for one kind of request, one paired browser, one scheme, host and port, and the
  entries that matched when it was given: a new match asks again. It lives in memory with the
  open database and goes with the lock or the pairing. A save asks every time.
- **Each passkey request belongs to one website.** The paired extension reports the calling origin.
  The app trusts it for that fact. It requires HTTPS (HTTP is allowed for localhost),
  checks the relying-party ID against the origin using the Public Suffix List
  including its private section, and refuses reported cross-origin contexts.
  It builds the client data from the origin and challenge. No caller-supplied
  digest is signed. A screenshot cannot initiate this.
- **The account picker is local.** A passkey must match the exact relying-party ID and
  the site's allowed credential IDs, if given. With no list, it needs a user handle.
  Expired, deleted and unreadable credentials are skipped. The browser receives a signed
  assertion for the chosen account only. The private key stays in the app.
- **Registration (D51) needs its own approval.** The site must offer ES256 or
  the WebAuthn defaults and accept a discoverable platform credential. Check
  its excluded credential IDs for this relying party. The local picker offers
  current password entries for the origin or relying-party host and their
  usual `www` twins. It skips ambiguous IDs, expired entries, the recycle bin
  and entries with any passkey data. A unique matching user name selects a
  suggestion. Only the user can approve it. The site learns no local logins.
- **Save before replying.** The approved edit can be applied once to the
  chosen database revision. Windows and GTK isolate it in a snapshot. The Mac
  uses the editor's save queue and can undo the unwritten edit if no other
  change intervened. Check the incoming file before a merge can restore a revoked pairing.
  Refuse a changed login or a newly excluded credential. Verify the
  encrypted file and confirm replacement, then recheck the pairing, public key,
  account, exclusions and deadline before returning the registration with
  `none` attestation. No private key goes to the extension.
- **Cancellation can race a save.** Closing the connection, a lock or timeout
  prevents confirmation. A write already in progress, encrypted recovery or
  concurrent edits can leave a local passkey the site never received. Preserve
  the user's data. Check the site's account settings before removing that key.
- **Approval and verification are separate.** A passkey always asks again, with no
  lasting grant. If the site requires user verification, the app must verify the
  user for this request. A fresh macOS device-owner check or a successful Windows
  or Linux master-password check sets the verification flag. The latter uses the
  current key file if any and compares the derived key in constant time. For a hardware
  key session it checks the password and any key file against the open session's base
  key. An already unlocked database, a blank password and a button click cannot set
  that flag. A change to the database or credentials, locking, revocation or the
  deadline invalidates the question. No password or verification material is sent
  to the extension as part of this check.
- A site without a login gets "none" without a question, so a paired extension can tell which
  sites have one. It learns no name, user name or password that way.
- **A consent covers one host.** Fills, saves-by-update and one-time codes match entries at
  the matcher's `Host` level (same host; same port when both name one), the level the prompt
  describes, never the whole registrable domain: consent for `blog.example.com` does not
  release `bank.example.com`. The one exception is `www.example.com` and `example.com`, which count
  as the same site unless the shorter name is a public suffix. The prompt's site is parsed by `kpz_core::site_of`, the same
  parser as the matcher (so `\` ends the authority in both).
- **A one-time code names its site and entry.** The extension sends only the entry. The prompt names
  the page that entry was last given to on this connection, else the website stored in the entry (D47);
  the entry must match that site at the level above. A login says that it has a code, never which.
- **A click while everything is locked** brings the unlock window forward (Windows, Mac); loading a
  page does not. Another program of the same user could cause this too. It gains nothing by it.
- **References do not cross sites.** A page cannot save a `{REF:...}` as user name or
  password (refused), and an entry whose fields hold one fills as its literal text, so a
  stored reference never reads another entry's password. Entries that rely on references
  therefore fill the placeholder text in the browser; use a real copy instead.
- Rights proven in a session are the pair (name, key) and are re-checked against the stored
  association on every use: a revoked or replaced pairing loses them at once. The nonce
  memory survives `change-public-keys`, so a captured request cannot be replayed after a new
  key exchange. Request and reply JSON trees are wiped after use; copies inside serde_json's
  parser and the OS socket buffers are outside our control.
- **The program name in a prompt is shown only when it is verified (Mac, R5).** Any process
  of the same user can start the bundled proxy and choose its own path and name, so the
  "Asked by ..." line is not taken from the parent's path or arguments. The app checks the
  parent's code signature (Security framework, strict validation, requirement `anchor apple
  generic`, so unsigned, ad-hoc and self-signed code fails) and, when it verifies, shows the
  name from the signed bundle (display name, bundle name, else the signing identifier) with
  the signing team underneath. Otherwise the prompt says "Unverified program" and shows only
  the last component of the parent's path as a smaller line. A signed program can still be
  anyone's: the team line is there so the person can tell. The proxy-path and team checks
  of the peer stay what they were: a speed bump; the prompt is the control.
- **The Mac peer check fails closed (R10).** When this app's own signature cannot be read, no
  peer is accepted. Only a plainly unsigned or ad-hoc app (a development build, no team)
  falls back to the path check.
- **Idle connections (Mac, R11).** A connection that has not completed a frame 60 seconds
  after it was accepted is closed. One that has asked before stays, however long it is silent:
  the extension does not reconnect by itself (D47). A pause inside one frame may last 30 seconds. At the client
  limit (8), a new connection evicts the idle one that never sent a request, else the one
  idle longest; a connection inside a request is never evicted. So idle connections cannot
  keep the real extension out.

**Windows (browser support).**

- **VaultBadger extension.** The host allowlist contains only the extension ID.
  The manifest's public key stabilizes the unpacked ID. It cannot authenticate
  local source files. Trust the browser, profile and extension directory.
  The per-database pairing token is a bearer credential sealed with AES-GCM
  in trusted extension-local storage. The database hash is authenticated and
  the non-extractable Web Crypto key lives in the extension's IndexedDB.
  Both belong to the same browser profile. Protect the profile like a paired
  device. Revoke a lost pairing in the database. The extension stores no logins
  or passkey responses on disk. A panel holds account labels while open.
  JavaScript cannot guarantee erasure of temporary strings.
- **Form actions.** Explicit panel requests target the original top-level
  document ID and verify the current origin and visible document. The site
  can read any filled value immediately. The extension never submits the form.
- **Passkey bridge.** Optional access covers the chosen scheme and host on all
  ports. Treat all page messages as untrusted. Only create and get requests
  cross the isolated bridge. The worker checks the browser's extension ID,
  top frame, active document, tab URL and sender origin including port, checks
  the grant and supplies its own pairing. The desktop checks the RP and asks
  for approval. Closing the document port drops the native connection.
- **Who is asking.** The question "Asked by ..." names the program that started the bundled
  proxy. Any program of the same user can start the proxy, so the name is shown only when the
  parent's executable has an embedded Authenticode signature that `WinVerifyTrust` accepts
  (no revocation lookup and no URL retrieval, D1), the parent was started before the proxy
  (a recycled process id is not trusted), and the name is the product name from that signed
  file's version resource. Chrome and Edge start the proxy through `cmd.exe`; when the parent
  is the `cmd.exe` of the system folder, the program above it is judged instead, by the same
  rules. Otherwise the prompt says "Unverified program" and, on a second
  line, the file name, and the default pairing name is "Browser". Programs signed only
  through a catalog (some Windows components) count as unverified. The prompt stays the real
  control; the name is a label, not authorization.
- **Idle connections.** A client that sends no complete frame for 60 seconds before its first
  completed request is disconnected; after one it stays. A ninth client drops one that never
  asked, else the connection that has waited longest for its next frame (connections busy with
  a question are never evicted). Eight silent proxies therefore cannot lock the real extension out.

## Hardware keys (D15)

- A save asks the device for the response to the new KDF seed, which becomes part of the
  file's key. To stop a different or non-deterministic device from silently re-keying the
  file, the session keeps a keyed hash (random per-session salt) of the open-time challenge
  and response and, before the first save of the session and after any device error, asks the
  device that challenge again. A different answer is `VaultError.hardwareKeyMismatch` and
  nothing is written. A database created in the session takes its proof from its first save.
  The error counts for the session and all its save snapshots, whichever of them met it, so a
  refused save is refused again on the next try. Limit: a device swapped between two saves
  with no error in between is not noticed until the next session or error. The transports keep
  the device open, so that taking it out is such an error; they must report it even when a key
  is attached again. A touch-required key asks one extra touch before the first save.
- **Locking with unsaved edits (R1).** The encrypted recovery copy of unsaved edits must not
  need the key: `save` with `renew_kdf_seed: false` on a hardware-key session reuses the
  transformed key and stored composite of the current KDF (the seed of the file as read or of
  the last save, if the KDF settings are unchanged) and never asks the device. That copy opens
  with the same credentials and key as the file on disk (same seed: D18's renewal is skipped
  on purpose, as for Touch ID). A session with no such key (database created this session and
  not yet saved, credentials just changed, KDF settings edited and not saved) still asks the
  device and fails with its error; the app then refuses the lock and says why. Ordinary
  saves still renew the seed and ask.
- **One exchange at a time (R2).** A process-wide lock covers a whole challenge-response over
  the OTP interface, for every `OtpHidKey` object (one per unlock attempt and per open
  database share one physical key and one OS handle). A waiting call polls its cancel flag and
  returns `Cancelled` without sending anything. Two exchanges therefore cannot interleave
  reports in this process. Not covered: another program using the same key. The save-time
  response is not re-asked after the save (that would be one more touch per save): the lock
  removes the only known way to get a wrong but well-formed response, and `OpenProof` guards
  the first save against another device; a flaky key's wrong answer with a valid CRC would
  still be written. Hand check: two tabs on one key, many saves, reopen each file.
- **Cancel (R3).** `YubiKeyOtp.cancel()` ends an exchange that runs or waits for the lock; with
  nothing running it is dropped and does not cancel the next one.
- **Time (R12).** One exchange takes at most about 17 s once it has the lock: 2 s for writing
  the 10 reports together and 15 s for the response including the touch. Cancel is checked
  every 20 ms. A call waiting for the lock adds the other exchange's time.
- **Windows transport hygiene (R14, R18).** The handle is reopened once after an unplug and
  replug, always re-checking that the path still is a YubiKey OTP interface (vendor 0x1050,
  usage page 1, usage 6): a challenge (not secret) is never sent to another kind of device.
  The listing is bounded in time (two seconds) and in count, and short or malformed reads are
  errors, never zero-filled. Product names shown to the user have control and format
  characters removed. Whatever device answers, only the open proof and the file's HMAC decide
  whether a response is accepted.
- **Lock never waits on a key (R15).** A lock during a hardware-key save hides the window and
  clears the clipboard at once; the visible vault stays only in memory until the save ends
  (touch waits are cancelled), then the lock finishes, with a draft staged when the save
  failed (D4: no edit lost).
- The challenge is the 32-byte KDF seed or salt. An Argon2 salt of another length is refused
  (`Unsupported`): the convention is unverified there (M7 hand check).
- The YubiKey transport is shared (`kpz_hwkey::OtpHidKey`): the platforms only send and
  read raw 8-byte HID feature reports (`HidReports`); frame, CRC, sequence, touch wait,
  timeout, cancel and the response CRC check are in Rust. Frames and response buffers are
  wiped; challenge and response never appear in `Debug`, errors or logs.
- **One exchange at a time, and locking ends a wait (Mac, R9).** All devices the app makes
  share one gate: a new exchange starts only after the one before it has ended, and a
  device waiting for the gate can be cancelled. Locking a session cancels a running wait
  for a touch. A cancel while nothing runs is dropped, not kept for the next exchange.
- **AutoFill does not use the key (R7).** The extension has no HID access. It reads the
  per-database "uses a hardware key" flag from the shared settings and, for such a
  database, says "This database needs its hardware key. Open it in VaultBadger." instead of
  asking for a password; passkey registration leaves those databases out of its list.

## Updates on Windows (D46)

The threat is someone who can answer for the website or GitHub: a stolen account, a hostile build, a proxy with a trusted certificate.

- **Trust comes from one signature.** The list of versions carries an ECDSA P-256 signature by the owner's key. The signed text starts with a fixed
  line, so nothing else signed with that key passes as a list. It is checked before anything in it is read. HTTPS is used throughout, but is not relied on.
- **The list pins the setup** by size and SHA-256. Both are checked after the download and again right before the start, on a handle that keeps others from
  writing, renaming or deleting the file until the setup has ended.
- **No way back:** a version that is not newer is never offered, whatever the list says.
- **Bounded:** 16 KiB for the list, 64 MiB for a setup, time limits, HTTPS-only redirects, no cookies and no Windows sign-in.
- **The client stays offline.** The updater is a separate process with no access to the vault. It gets one word as argument and answers in words; the client shows only
  its own sentences and a version made of letters, digits, dots and hyphens.
- **Left open:** a program of the same user can replace an installation in the user's own folder, as it could any program there. An installation for all users
  is protected by Program Files. Whoever controls the website can withhold an update. The setup is not code-signed.

## Supply chain (D17)

- Few dependencies, pinned by `Cargo.lock`, checked for licence and advisories in CI.
- Updates are reviewed changes, not automatic bumps.
- Releases are built by CI from a tagged commit; signing material never enters the repo.
- Fuzzing covers every parser of untrusted bytes: outer header, variant dictionary, block
  streams, inner header, XML, key files, `otpauth` URIs, browser protocol frames.

## Reviews

- A security review of the engine at the end of M2 and of the whole app in M9, each recorded
  under `docs/reviews/` with findings and fixes. M2: [reviews/m2-engine.md](reviews/m2-engine.md).
- An independent review is worth seeking before 1.0; note it in PLAN.md when the time comes.
