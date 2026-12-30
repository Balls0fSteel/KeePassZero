# Create and save passkeys on desktop

**Goal.** From a website, create a passkey in a writable KDBX 4 database,
close and reopen it, then sign in with that key without a phone. Cover the
Mac app, installed and portable Windows and Linux GTK.

- [x] Handle the paired extension's `passkeys-register` request, including
  origin, relying party, user handle, exclusions, algorithms and deadlines.
- [x] Show the site's account and let the user choose a local destination.
  Keep passwords intact and never replace an existing passkey.
- [x] Bind fresh approval to one request and one database revision.
  Wait for verification and replacement of the file before replying.
- [x] Add the approval and verified save to all three apps.
- [x] Check refusal, failed writes, concurrent changes and sign-in after a
  reopen. Exercise a real browser with an unmodified extension.
- [x] Document setup, decisions and limits.

## Decisions and findings

[D51](../../DECISIONS.md#d51--create-and-save-passkeys-through-the-desktop-browser-connection)
extends [desktop sign-in](desktop-passkey-sign-in.md). The website supplies
the request. The paired browser reports the origin. The app creates an ES256
passkey with `none` attestation. The private key stays in KeePassZero.
The references were the [native messaging specification](https://github.com/keepassxreboot/keepassxc-browser/blob/develop/keepassxc-protocol.md)
and [WebAuthn](https://www.w3.org/TR/webauthn-3/).

**Save to** suggests a single matching password entry. With no unique match
it starts on a new entry in **Browser Passwords**. Mac uses the editor's
save queue, even with auto-save off. Windows and GTK use a private snapshot.
A concurrent save must preserve both the chosen login and the pairing.
A GTK test caught a tie when adding a passkey in the same second as the
original login. The edit now advances that timestamp by one second so the
original stays in history and the merge keeps the passkey.

The Mac can roll back its own unwritten edit. Once a write has started,
a timeout or disconnect can leave a local key the site never received.
Keep other edits and recovery copies safe. Check the site's passkey list
before removing a local key. See [failure handling](../../SECURITY_DESIGN.md#browser-support-d16-d50).

## Checks

All accounts and databases used for browser trials were synthetic.

- Firefox ESR 153.9.0 with the signed KeePassXC-Browser 1.10.5.1 extension
  and the Linux GTK app registered a passkey on a local test site. The page
  checked the challenge, origin, relying-party hash, flags and public key
  against the attestation. After locking and reopening the database, the
  page verified a fresh signature against the registered public key.
  A second account covered a new entry, default relying party and creation
  without user verification. An excluded credential fell back to Firefox
  without a duplicate. The database passed `kpz verify`.
- The protocol tests cover the optional `credProps` result. The page saw an
  empty extension result with the tested browser and extension combination.
- Rust passed 825 workspace tests with desktop QR support and nine slow
  release fixtures, formatting, Clippy and doctests. The 16 shared browser
  passkey tests cover approval, verification, exclusions, lock, expiry,
  rekeying, changed targets, pairing revocation and incomplete writes.
- On Linux ARM64 and x64 under emulation, all 61 GTK tests passed under
  Xvfb on each architecture, plus the 16 shared tests. Clippy passed on ARM64.
- Windows 11 ARM64 and x64 under emulation each passed all 384 native tests,
  16 shared passkey tests and Clippy.
- The Mac app built with ad-hoc signing. All 467 Swift tests passed,
  including three timing-sensitive tests run separately. Light and dark
  snapshots covered settings and approval. A temporary encrypted test client
  exercised the Mac socket, approval, a forced save failure, rollback, retry,
  reopen and sign-in with test substitutes for peer and identity checks.

Real extension checks with a team-signed [Mac](../../MANUAL-TESTS.md) build,
[Windows](../../WINDOWS-MANUAL-TESTS.md) and Chromium browsers remain on
the platform checklists, including [Linux](../../LINUX-MANUAL-TESTS.md).
