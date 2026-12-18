# M6: AutoFill extension (SWAT push)

**Goal (ROADMAP M6):** a credential-provider extension for passwords, one-time codes and
passkeys (create and sign in); extension unlock inside its memory limit; an opt-in
identity store with its explanation; saving new logins and passkeys.

**Done when:** fill works in Safari and in a third-party app for all three credential
kinds; a passkey made here signs in from KeePassXC and the other way round; the memory
limit is measured and documented.

## Design

- **Passkeys in the core (Rust):** stored in the entry fields KeePassXC documents for its
  passkeys (`KPEX_PASSKEY_*`, public documentation only, D5), so both apps share them.
  Registration makes a P-256 key (audited RustCrypto `p256`, D3/D17), "none" attestation,
  COSE public key; assertion signs authenticator data + client-data hash (ES256). The
  private key leaves the core never; the FFI takes request data and returns the
  structures the system needs.
- **Extension (`KeePassZeroAutoFill`, macOS first):** `ASCredentialProviderViewController`
  in its own target, sandboxed, sharing an app group container with the app for the
  recent list (bookmarks) and the quick-unlock keychain access group. It opens the
  database read-only for fills; saving a new passkey or login goes through the same
  safe-save path (D11) as the app, coordinated, so app and extension never overwrite
  each other.
- **Unlock in the extension:** Touch ID quick unlock (D20) first, password second; an
  unusual KDF cost is refused there (it would exceed the memory limit), with a message to
  unlock in the app.
- **Identity store (opt-in, off by default):** service identifiers and user names (no
  secrets) of entries go to `ASCredentialIdentityStore` so the system can offer them
  before unlock; Settings explains what is shared with the system.
- **Signing:** the extension and app groups need the team (Local.xcconfig); the ad-hoc
  build still compiles and runs the app without the extension's group features.

## Checklist

- [x] A. Core and FFI: passkey create and assert, KeePassXC fields, credential listing
      by relying party, identity export (no secrets); tests with WebAuthn vectors.
- [x] B. Extension target, app group, unlock UI, password and one-time-code fill.
- [x] C. Passkey registration and assertion requests in the extension; saving new
      credentials through the safe-save path.
- [x] D. Identity store (opt-in) and its settings text; memory measurement of the
      extension unlock; docs.
- [x] Reviews: Codex on the passkey engine (4 findings, fixed); an Opus reviewer on the
      extension (8 findings, fixed; Codex declined that one); Gemini on the sheet's
      usability (16 changes, made).
- [ ] Owner hand checks (below, signed build), then M6 is done.

## Workers

| Part | Worker | State |
|---|---|---|
| A. Passkeys in core and FFI | Claude Opus | done, reviewed, committed |
| B. Extension target, unlock, password and code fill | Claude Opus | done, reviewed, committed |
| C. Passkey sign-in and registration in the extension | Claude Opus | done, reviewed, committed |
| D. Identity store (opt-in) | Claude Sonnet | done, reviewed, committed |
| Passkey engine review | Codex | 4 findings, all fixed |
| Extension security review | Claude Opus (blind) | 8 findings, all fixed |
| Sheet usability review | Gemini (agy) | made |
| Review fixes in Swift | Claude Opus | done, reviewed, committed |

## Findings

- Research (Gemini, public sources, 2026-12-18): iOS credential-provider extensions get
  about 120 MB in practice (KeePassium, Bitwarden, Strongbox support pages); macOS has
  no published limit. Other KDBX apps advise Argon2 memory of 16-32 MB for iOS AutoFill;
  KeePassXC's default is 64 MiB with 2 lanes. Our quick unlock (D20) skips the KDF, so a
  Touch ID unlock in the extension avoids the Argon2 peak; a password unlock there is
  refused above a memory threshold, with a pointer to the app.
- App-scoped bookmarks do not resolve in the extension (different code-signing
  identity); document-scoped bookmarks relative to an owning file in the app-group
  container should (hand check in the signed build).

- **Memory, measured** (fresh test process per case, peak physical footprint, Apple
  Silicon; `KPZ_MEASURE_MEMORY=open64|open256|quick256 swift test --filter
  measureUnlockFootprint` in KPZUI): password unlock with Argon2d 64 MiB grows the
  process by 64.5 MiB, Argon2id 256 MiB by 256.4 MiB, Touch ID unlock of the 256 MiB file
  by 0.3 MiB (no key derivation). The real extension adds SwiftUI's baseline on top.
- **Budget:** a password unlock in the Mac extension is refused above 128 MiB of Argon2
  memory (or half the remaining process limit when the system reports a smaller one),
  with a pointer to unlock in the app or turn on Touch ID; Touch ID is allowed above it.
  The iPhone extension (M9) will need a lower figure.
- **Sharing with the extension:** with an app group (signed builds only), settings and the
  recent list live in the group's defaults, migrated once from the app's own. Each recent
  database also carries a document-scoped bookmark relative to an anchor file in the
  group container, and a plain bookmark (valid until restart) as a fallback. With the
  recent list off the extension offers nothing. Ad-hoc builds embed the extension, but
  macOS runs it only team-signed.
- **Saving new passwords from AutoFill is not possible on the Mac:** the save-password
  request API (`ASSavePasswordRequest`) is iOS/visionOS 26.2 only in the macOS 27.3 SDK.
  Noted for the iPhone extension (M9).
- **Saving from the extension** (passkey registration): same D11 path as the app, never
  upgrades a 3.1 file, merges a file changed meanwhile once and retries; backups go to the
  group container's `Backups/<database id>/`. The site hears of the passkey only after the
  file holds it. If the sheet closes mid-save, the passkey may be in the file without the
  site knowing (harmless, removable).
- A passkey made in the extension goes into the system identity store at once (setting
  and recent list on, checked again when the system answers). The app's per-database list
  learns of it at that database's next unlock, save, or merge of the outside change (an
  open tab merges it at once); until then a replace caused by another database drops the
  suggestion. Only databases in the recent list keep identities: one trimmed off or
  removed from the list loses them and gets none back while it stays open in a tab.
- The save path now refuses a file the process may not write before writing anything.
  A database you marked read-only yourself (Finder "Locked", or permissions) is refused
  with the read-only message instead of being replaced, in the app too.

## Hand checks for the owner

The team-signed Debug build launched and macOS registered its extension. Open
System Settings > General > AutoFill & Passwords and turn on KeePassZero. Use
synthetic copies first. A tester with Touch ID handles the biometric checks.

A fresh team-signed Debug build of `ff689ea` is in the ignored `build/m6-signed/` folder
(app and extension share the app group and keychain group; the extension registers on
first start). It is installed in `/Applications` and KeePassZero is listed in AutoFill &
Passwords. Findings: System Settings lists the provider only when the **app** carries the
AutoFill credential-provider entitlement too, not just the extension (now in
`KeePassZero-Signed.entitlements`); stale unsigned copies of the extension were removed
from the plug-in registry first. Signing: a development certificate in the login keychain
(no unlock step, codesign allowed once); with the app group, each target needs its own
profile, fetched by `xcodebuild -allowProvisioningUpdates` with the App Store Connect API
key (owner's approval each time).

Finding (check 6, first try): "AutoFill cannot write" came from a recent-list entry first
opened by the M4 build, whose bookmark grants read access only (M4 asked for read-only;
opening from the recent list reuses the stored bookmark). The app is refused writes to it
too (sandbox log), so the shared bookmark the extension gets is read-only as well.
Workaround: open the file once with File > Open, which stores a read-write bookmark. Open
item: when a recent bookmark turns out read-only, the app should offer to choose the file
again instead of failing on save (and the extension's message should say File > Open).

| # | Check | Steps | Result |
|---|---|---|---|
| 1 | Extension appears | Signed build installed and run once: KeePassZero is listed in AutoFill & Passwords and can be turned on. First launch asks for nothing about a group container. | Passed 2026-12-18 (installed in /Applications). |
| 2 | Password fill in Safari | Open the database once in the app (so the extension gets its bookmarks). On a login page whose URL is in an entry, click the password field, choose KeePassZero: it says "Sign in to <site>", unlock with the password, the matching entry is first, Return fills. | Passed 2026-12-18 (Safari, password unlock). |
| 3 | After a restart | Restart the Mac, do not open the app, repeat 2: the database is still offered and opens (document-scoped bookmark). | |
| 4 | Another app | Same in a third-party app with a login form. | |
| 5 | One-time code | A site asking for a code, with an entry that has a code: KeePassZero fills the current code. | |
| 6 | Passkey made here | On a WebAuthn demo site (e.g. webauthn.io), register: choose KeePassZero, unlock, pick a group, Save Passkey. Site says registered; the entry is in the app (an open tab merges it), a backup appears. Sign in with it. | |
| 7 | Passkey both ways | Sign in to that site from KeePassXC (browser extension) with the passkey made here, and register one in KeePassXC and sign in with it here. (Roadmap "done when".) | |
| 8 | Already registered | Register again for the same account: the site's "already registered" handling shows; with two databases, "Other Database" stays. | |
| 9 | Suggestions before unlock | Settings > General > AutoFill on, unlock a database once: Safari suggests its logins before unlocking; picking one asks to unlock that database and fills. Turn the setting off: suggestions go. | |
| 10 | Read-only file | Lock a database copy in Finder (Get Info > Locked), register a passkey: the sheet says AutoFill cannot write; the file is unchanged. | |
| 11 | Keyboard and Cancel | Arrow keys and Return in the lists; Escape cancels; Cancel during a save ends the request and nothing is reported to the site. | |
| 12 | Memory | Activity Monitor during a password unlock of a 64 MiB Argon2 database in the extension: note its memory. (Roadmap "done when".) | |
| 13 | Touch ID (community) | Touch ID unlock in the extension; after a passkey saved there, Touch ID in the app still opens without the slow step. | |
