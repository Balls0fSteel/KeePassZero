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
- [ ] Mac transport (USB HID vs smart card; entitlements; BACKLOG spike).
- [ ] FFI callback interface and Swift wiring (below).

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

## FFI design (not built)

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
