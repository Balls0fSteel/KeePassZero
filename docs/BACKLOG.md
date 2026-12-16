# Backlog

Open design items that a milestone must settle, and ideas for after 1.0. Finished items are
deleted; what mattered about them goes to CHANGELOG.md or DECISIONS.md.

## Open design items

### Quick-unlock secret (settle in M4, confirm in M6)

What the Secure Enclave key wraps:

- **Composite key** (hash of the credential parts, before the KDF): survives any later save
  of the file, but each unlock runs the full KDF. With a hardware key the composite key
  includes the device's response, which depends on the KDF seed.
- **Transformed key** (after the KDF) stored with a fingerprint of the KDF seed and
  parameters: instant unlock and the only way for the AutoFill extension to open a
  database whose Argon2 memory exceeds the extension's limit; invalid as soon as the seed
  or parameters change.

Likely answer: store both, use the transformed key when the fingerprint matches and
refresh it after each full unlock. Needs the measurement below and the seed decision.

### Cancelling a long KDF (settle in M3)

UX.md wants a slow KDF to stay cancellable, and a damaged or hostile header can ask for
minutes of work within the limits (KDBX 3.1 has no header check before the KDF). AES-KDF
can poll a cancel flag between rounds; the `argon2` crate cannot be interrupted, so the FFI
needs a cancel token for AES-KDF and a way to abandon an Argon2 run (a worker thread whose
result is dropped). Decide with the FFI shape in M3.

### Renewing the KDF seed on save (settle in M2)

A fresh seed on every save is the stronger habit but invalidates a stored transformed key
and, with a hardware key, requires the device at every save. Find out black-box what
KeePass 2.x and KeePassXC do, then choose and record a decision.

### AutoFill extension memory limit (measure in M6, estimate in M2)

Measure on real devices how much memory the extension may use on macOS and iOS, and what
Argon2 settings other apps choose by default. Pick the new-database default and the
warning threshold from that.

### Native-messaging manifest inside the sandbox (spike before M8)

Browsers read host manifests from per-browser folders in the user's Library. A sandboxed
app cannot write there without the user granting the folder. Prototype: ask once through
an open panel pointed at the folder, keep a bookmark. Also confirm the proxy binary inside
the app bundle can be launched by Chrome, Firefox and their relatives, and that it can
reach the socket in the app-group container.

### Hardware-key transport on the Mac (spike before M7)

USB HID versus smart-card (CCID) access, which entitlements each needs in the sandbox, and
which the App Store accepts. NFC and USB-C on iOS for later.

### Distribution (owner's decision, needed by M9, useful by M4)

Mac App Store and TestFlight, or signed direct download, or both. Affects entitlements,
update checks (D1: none in the app if the store updates it) and the release checklist.

### Smaller items

- Favourites: which tag or convention other apps use (KDBX.md).
- Demo database for screenshots and first-run trials: contents and generator script.
- App icon and artwork.
- Whether `kpz` ships to users or stays a test tool.
- User documentation: in the repo's wiki, a site, or in-app help only.
- Enable private vulnerability reporting on the GitHub repository before the first release.

## After 1.0

- **iPhone and iPad app** on the shared packages (first after 1.0).
- **Auto-Type** and global hotkeys (needs Accessibility permission; check store rules).
- **Menu-bar quick search.**
- **Importers and exporters:** CSV, KeePass 1.x (KDB), 1Password, Bitwarden, browsers,
  Apple Passwords.
- **Reports:** weak, reused and expiring passwords; offline first. A breach check would be
  the first network feature and needs a decision under D1.
- **Favicon download:** network, opt-in, decision under D1.
- **SSH agent** integration; **Secret Service / credential-helper** style integrations.
- **Sharing a single entry** safely.
- **Other platforms** on the same core: Windows, Linux, Android.
- **Apple Watch and Vision** only if there is a clear use.
