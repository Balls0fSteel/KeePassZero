# Sign in on desktop with a saved passkey

**Goal.** Let the active website request a passkey from the unlocked database
on Mac, Windows and Linux GTK. No phone or screenshot is needed. A browser's
nearby-device QR cannot supply the live website request.

- [x] Use the paired extension's documented `passkeys-get` request and the
  existing passkey signer. Check origin, RP, credential IDs and user verification.
- [x] Require fresh approval, an explicit account and a valid pairing, including
  after a user decides. Keep the key inside the vault.
- [x] Mac browser sheet and system AutoFill guidance.
- [x] Windows prompt and tests.
- [x] GTK prompt and tests.
- [x] Check all three desktop paths, run a real browser sign-in, document
  setup and limits, and review the combined change.

## Decisions

[D50](../../DECISIONS.md#d50--sign-in-on-desktop-with-an-existing-passkey)
uses the existing paired connection. The app builds the WebAuthn client
data from the live request and offers matching accounts locally. Reading
a nearby-device image opens setup help first. Showing the code for a phone
is a separate choice. Registration through the extension is out of scope.

The protocol references are the [native messaging specification](https://github.com/keepassxreboot/keepassxc-browser/blob/develop/keepassxc-protocol.md)
and [WebAuthn](https://www.w3.org/TR/webauthn-3/). Only synthetic accounts
and test databases were used.

## Checks

- On Linux, Firefox ESR 153.9.0 with the signed KeePassXC-Browser 1.10.5.1
  extension sent requests through the proxy to the GTK app. A local test
  page verified the signature with the registered public key and checked the
  challenge, origin, relying-party hash, account, presence and verification.
  This covered a site-supplied list with verification required, discovery
  without a list or explicit relying-party ID, and a presence-only request.
  Denying the prompt returned control to the browser with fallback enabled.
- Rust tests covered validation, pairing, multiple accounts, key files, a
  changed password, expiry, revocation and locking while a question is open.
  All 812 workspace tests with desktop QR support and nine slow fixtures
  passed. Formatting, Clippy, doctests and dependency checks passed.
- All 61 Linux tests passed under Xvfb. The Mac app built, and the Swift
  packages passed 330 UI, 15 core, 97 platform and 23 cloud tests. Snapshots
  showed the account picker and the direct sign-in guide before the phone QR.
- Windows 11 ARM64 passed all 382 native tests including the account chooser,
  password, expiry, clipboard, setup and secondary phone QR tests. The five
  browser passkey tests also passed. Clippy checked the app on ARM64 and x64.
  The QR test passed alone but sometimes answered a different test's idle
  dialog with the same title. Those tests now take turns. The QR test also
  checks the layout before pressing Paste and waits for the dialog to close.
  The three overlapping tests passed together twice before the full run.
- On the same Windows ARM64 guest, the x64 binaries passed eight targeted
  native tests and all five browser passkey tests under emulation.

Two unrelated save tests failed intermittently on the Windows guest.
`simultaneous_saves_combine_both_additions` reported a refused save and
`attachment_add_and_remove_save_verified_and_survive_reopen` found a pending
copy after access to replace a checkpoint was denied. Both passed on retry.

The [Mac](../../MANUAL-TESTS.md), [Windows](../../WINDOWS-MANUAL-TESTS.md)
and [Linux](../../LINUX-MANUAL-TESTS.md) checklists cover real sites,
other browsers and the signed Mac build. The separate [nearby-phone check](../../IPHONE-MANUAL-TESTS.md#autofill-on-the-device)
still needs a phone.
