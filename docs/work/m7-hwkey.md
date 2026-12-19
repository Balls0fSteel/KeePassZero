# M7: hardware keys (Rust half)

## Goal

HMAC-SHA1 challenge-response keys for KDBX 4 per D15: protocol and key composition in Rust
(`kpz-hwkey`), transport behind a trait. The Mac USB/CCID transport and the hand check with
a real key come later.

## Done when

- Rust half: trait, software fake, unlock and save flows, CLI test hook, tests, docs. DONE.
- Open: a database KeePassXC protects with a YubiKey opens and saves here and still opens
  there (hand check with a real key); a database made here with the fake-compatible
  composition opens in KeePassXC with a real key set to the same secret.

## Checklist

- [x] `crates/hwkey` (`kpz-hwkey`): `ChallengeResponse`, `Response`, `HwKeyError`, `SoftwareKey`.
- [x] `key_part`, `challenge_for_kdf`, `unlock_key`, `prepare_save`.
- [x] `CompositeKey: Clone` (the base key is reused for unlock and each save).
- [x] CLI `--hwkey-fake` with `KPZ_TEST_HWKEY_FAKE_SECRET` (hex, env, never argv).
- [x] Tests: round trip (AES-KDF and Argon2), wrong secret, no device, save renews seed and
      re-asks, KDBX 3.1 refused, no-hwkey unchanged, CLI end to end.
- [ ] Hand check against KeePassXC with a real YubiKey (slot 2 HMAC-SHA1): challenge = KDF
      seed? SHA-256 of response? position after key file? padding to 64 bytes in the
      device call? Use `keepassxc-cli` black-box only (D5). If the response turns out to
      enter the final hash as raw 20 bytes rather than as a hashed 32-byte part,
      `CompositeKey` needs a raw-part variant; only `key_part` and `with_response` change.
- [x] Shared YubiKey OTP HID protocol (wave 8, W1): `kpz_hwkey::OtpHidKey` over `FeatureReports`,
      FFI `HidReports` (foreign trait) and `YubiKeyOtp` (object that is a `HardwareKey`;
      `new(reports, slot 1|2)`, `cancel()`), simulated key `kpz_hwkey::simulator` (feature
      `simulator`). The Mac (IOKit) and Windows (`HidD_*`) apps supply only raw reports.
- [ ] Mac and Windows HID report glue (app side); entitlements/permissions on the Mac.
- [ ] Hand check of the OTP HID protocol with a real YubiKey. Written first from memory, then
      checked against Yubico's BSD-2-Clause `yubikey-personalization` (`ykcore/ykdef.h`,
      `ykcore/ykcore.c`): command bytes 0x30 / 0x38, flags 0x80 / 0x40 / 0x20, sequence in the
      low 5 bits, reset report 0x8f, the 70-byte frame (64 payload, command, CRC, 3 filler) with
      the payload CRC written **as computed** (the first draft inverted it, which a real key
      would reject), all-zero chunks skipped except the first and last, the response CRC checked
      over 22 bytes against the residual, report ID 0. Not in those files, so still UNVERIFIED:
      the CRC function and residual value (libyubikey `yubikey_crc16`: reflected 0x8408, init
      0xffff, residual 0xf0b8), the pad byte for challenges under 64 bytes (any byte unlike the
      challenge's last; ykpers itself zero-fills), and HID usage page 1 usage 6 for the OTP
      interface. The simulator was written from the same understanding, so passing tests do not
      confirm the device: compare against a real key before relying on it.
- [x] FFI callback interface (`HardwareKey`, `HardwareKeyError`), `Vault.openWithHardwareKey`,
      `createWithHardwareKey`, `usesHardwareKey`, typed `VaultError.HardwareKey*`; tests in
      `crates/ffi/tests/hwkey.rs` and KPZCore Swift tests. DONE (Rust side and bindings).
- [x] FFI `Vault.changeCredentialsWithHardwareKey(credentials, device?, nowUnix)`: add, keep, replace or remove a key (wave 8, W1b); the device is asked once, at the change, for the current seed; tests in `crates/ffi/tests/hwkey_change.rs`.
- [x] Swift/app wiring (wave 8, W5): `HIDReportsAdapter` (KPZUI) over `YubiKeyHID`, `HardwareKeyService`
      (shared, started by the first use), `HardwareKeyChoice` in the unlock, new-database and
      change-key forms, touch prompt with Cancel, per-database slot in `AppSettings`, Touch ID
      refused, weak-KDF warning in Database Settings. Hand check with a real key still open.

## Decisions

- Response enters as SHA-256(response) appended after password and key file; challenge is
  the raw 32-byte KDF seed. Both in `crates/hwkey/src/flow.rs`, marked unverified.
- `prepare_save` renews the seed, asks, then runs the KDF; the frontend then calls
  `Vault::save_derived`. Nothing is written until it returns, so a missing device leaves the
  file untouched. `Vault::check_savable` first, so a touch is never asked for a refused save.
- KDBX 3.1 databases are refused for unlock (convention unknown). Saves always write 4.1.
- The device is a `&dyn ChallengeResponse` and may block (touch): callers run it off the
  UI thread. Cancellation is the transport's (`HwKeyError::Cancelled`).
- No new dependencies (hmac, sha1, sha2, zeroize already in the workspace).

## Review fixes R1-R3, R12 (Rust, built)

- R1: `save(renew_kdf_seed: false)` on a hardware-key vault reuses the cached transformed key
  and stored composite (no device) when the KDF settings are unchanged; the Mac app passes
  `renewKdfSeed: false` in `keepUnsaved` for hardware-key vaults (Swift half, not done here).
- R2: process-wide exchange lock in `otp_hid.rs`; waiters poll cancel.
- R3: `YubiKeyOtp.cancel()` only acts while a `respond` is in flight or waiting.
- R12: one 2 s budget for the 10 report writes, so an exchange is at most about 17 s.

## FFI decisions (built)

- The session keeps the base parts (hashed password, hashed key file; slots `BaseA`/`BaseB`
  in the locked page), never a response. `save` calls `prepare_save` with the base and the
  renewed seed, outside the vault lock, then `save_derived`; it stores the new composite and
  the KDF fingerprint it belongs to (`HwState.composite_fp`). A missing device fails before
  anything changes: edits and revision stay.
- `verify_saved` and `merge` open the other bytes with the stored composite when the file's
  KDF fingerprint matches `composite_fp` (no second touch), else ask the device for that
  file's seed (an external-change merge). `merge` with `other_credentials` on such a vault is
  `InvalidArgument` (it would skip the device).
- **Quick unlock (D20): refused.** `quick_unlock_material` gives `Unsupported` for these
  vaults; the app keeps asking for credentials plus the device. Reason: the composed key
  holds one response, good for one KDF seed, and every save renews the seed (D18); wrapping
  only the base parts would need a second wrapped format and still a touch per unlock, so
  quick unlock would save nothing worth the added surface. Revisit with the Mac transport.
- `ChangeCredentials` on such a vault is `Unsupported` for now (parts and response would
  need re-composition with a device ask); `edit_snapshot` and `merged_for_save` (Windows
  preview) work with them since the keyed-snapshot change (state and proof travel with the copy;
  tests in `crates/ffi/tests/hwkey_snapshot.rs`, run with `--features windows-ui`).
- Errors: `HardwareKeyMissing`, `HardwareKeyTimeout`, `HardwareKeyNotTouched`,
  `HardwareKeyFailed` (bad length, transport failure, unexpected foreign error), `Cancelled`.
- The device callback blocks (touch): frontends call open/save/verify/merge off the main
  thread, as for the KDF. `lock` cannot interrupt a wait inside the device. The 20-byte
  response crosses as `Data` (unwiped on the Swift side, like other FFI bytes); the Rust
  side wipes its copy.

## FFI design sketch (original, kept for reference)

UniFFI callback interface `HardwareKey { fn respond(challenge: Vec<u8>) -> Result<Vec<u8>, HwKeyFailure> }`
implemented by Swift, wrapped in a Rust adapter that checks the length (`Response::from_bytes`)
and implements `ChallengeResponse`. FFI vault open then takes an optional `HardwareKey`: it
reads the header, calls `unlock_key_for_header`, opens. The session stores the full composite
(already how `Slot::Composite` quick unlock works), but a save must NOT reuse it: it calls
`prepare_save` with the base key (password/key-file parts, kept separately) and the
renewed-seed `DerivedKey` goes to `save_derived`; after the save the stored composite and
derived key are replaced by the new ones. Quick unlock with a stored composite is invalid
across saves for hardware-key databases (the seed changes, the response changes): quick
unlock must keep the base parts or skip the device only when `renew_kdf_seed` is off.
That interaction with `crates/ffi/src/vault.rs` (composite slot, `from_composed`) is why this
was not done in this pass.

## Findings

- `CompositeKey::from_composed` (quick unlock) cannot be combined with a per-save response:
  the composed value is final. A hardware-key database needs the base parts kept.

## Security review fixes (F)
- `kpz_hwkey::OpenProof`: keyed hash (random per-session salt, SHA-256) of the open-time challenge and response. `unlock_key_with_proof` returns it; `HwState.proof` keeps it; `save_hardware` calls `proof.check(device)` before the first save of the session and after any device error (`proof_checked` reset), so another device or a non-deterministic one gives `VaultError::HardwareKeyMismatch` (new variant; Swift bindings must be regenerated and any exhaustive `switch` on `VaultError` gets a case) and nothing is written. A created database takes its proof from the first save. Cost: one extra touch before the first save of an opened database. Limit: a swap with no device error in between is not noticed within the session.
- An Argon2 salt (or any challenge) that is not 32 bytes: `HwKeyError::UnsupportedChallenge` -> `VaultError::Unsupported`, before the device is asked (unverified convention, see the hand check).

## Mac transport spike

Wave 8, W3. Desk research from Apple's and Yubico's public pages plus Apple developer forum
threads (Apple engineers' answers); no KeePass-family source was opened (D5). Nothing here
has been tried with a real key on a signed build: that is the owner's hand check.

### Answers

| Question | Answer | How sure |
|---|---|---|
| Entitlement for a sandboxed Mac App Store app to open a USB HID device | `com.apple.security.device.usb` (App Sandbox, Hardware > USB). Added to both app entitlement files (not the proxy's). No other sandbox entitlement is known to be needed for IOHIDManager on a non-keyboard-class device. | Medium: Apple's reference page for the key gave only its title to our fetch, so the scope is from the sandbox capability list and forum use. |
| Does opening the keyboard-class OTP interface trigger Input Monitoring? | Probably yes at `IOHIDDeviceOpen`: Apple engineers say keyboards and mice fall under Input Monitoring (TCC, `kTCCServiceListenEvent`), and a sandboxed app that opens one without the grant gets "TCC deny IOHIDDeviceOpen" and `kIOReturnNotPermitted`. Input Monitoring is a user grant, not an entitlement, and sandboxed apps can hold it. | Medium-low. |
| Feature reports only, or input reports too? | Not settled by any page found. The check is at open, not per report type, as far as the reports say; so we expect the prompt once, at the first open of the device, even though we never read input reports. We avoid `IOHIDManagerOpen` on the whole manager (opening is per device) so that listing keys alone asks for nothing. | Low: only a real key settles it. |
| Does the App Store accept this? | Input Monitoring in sandboxed App Store apps is permitted by the system (user consent); we found no guideline that forbids talking to a USB security key. Review risk: a reviewer sees an app asking to "monitor input" with no obvious reason; mitigate with a short purpose string in the app's review notes and an explanation shown before the first open. | Medium-low. |
| Smart card (CCID) alternative | YubiKey's CCID interface (CryptoTokenKit / `com.apple.security.smartcard`) exposes PIV, OpenPGP and OATH apps, but HMAC-SHA1 challenge-response lives in the OTP application, which the key serves over the keyboard (OTP) HID interface and, on newer firmware, also over CCID through a Yubico-specific applet. CCID would avoid the Input Monitoring prompt but the sandbox smart-card entitlement, a second protocol framing (APDUs) and key firmware variance make it a later option, not 1.0. | Medium. |

### Decisions taken in the code

- Entitlement `com.apple.security.device.usb` added; no Info.plist key (no usage-description key
  exists for Input Monitoring; the system prompt is its own text).
- Nothing touches IOKit until a hardware key is chosen: `YubiKeyHID` creates its
  `IOHIDManager` lazily, never at launch.
- Per-device `IOHIDDeviceOpen`, feature report ID 0, 8 bytes each way.
- If the hand check shows the prompt is unacceptable or fails in the sandbox, fall back to the
  CCID path above; the Rust protocol and `HIDFeatureReports` seam stay.

### Hand check (owner, signed build, real key)

1. First open: does the Input Monitoring prompt appear, and does the open then succeed?
2. Denied: error is `HIDKeyError.accessDenied`; message should point at System Settings.
3. Slot 2 challenge-response round trip through the sandboxed app; unplug mid-use gives `noDevice`.
4. Whether the App Store build passes review with the USB entitlement.

### Sources

- Apple, "com.apple.security.device.usb" entitlement: https://developer.apple.com/documentation/bundleresources/entitlements/com.apple.security.device.usb
- Apple Developer Forums, "App with sandbox TCC deny IOHIDDeviceOpen": https://developer.apple.com/forums/thread/724608
- Apple Developer Forums, "Question about IOHIDRequestAccess": https://developer.apple.com/forums/thread/696673
- Apple Developer Forums, "Clarification on Accessibility and Input Monitoring APIs for App Store Apps": https://developer.apple.com/forums/thread/780626
- Apple, IOKit `IOHIDManager` and `IOHIDDevice` reference (IOHIDRequestAccess, IOHIDCheckAccess); App Review Guidelines: https://developer.apple.com/app-store/review/guidelines/
- Yubico developer documentation, OTP interface and challenge-response: https://developers.yubico.com/
