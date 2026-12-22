# Android app

Goal: a native Android app on the shared Rust core that opens and safely saves databases
from OneDrive and other providers, fills passwords and one-time codes, and keeps passkeys,
including one another device offers as a QR code (D34).

## Done when

- [ ] Opens, browses, searches, edits, creates and saves KDBX files through the system
      file picker, with local files, OneDrive and Nextcloud checked.
- [ ] A save survives a killed app, a full disk, a provider that truncates, returns stale
      data or refuses writes, and a change made elsewhere meanwhile.
- [ ] Quick unlock with a fingerprint or face, automatic locking, clipboard clearing.
- [ ] Autofill for passwords and one-time codes in apps and browsers.
- [ ] Passkeys: create and sign in on the phone, and from a scanned QR code.
- [ ] Tested on Android 9, 14 and 16, with 16 KB pages, and on a real phone.
- [ ] Files edited in turn on Android, Mac, Windows and Linux stay complete.

## Shape

| Part | Where | Holds |
|---|---|---|
| Core | `tools/build-android.sh` builds `kpz-ffi` as `libkpz_ffi.so` and its Kotlin bindings | all format, crypto, merge and passkey work (D2) |
| `:core` | `android/core` | bindings, file access, safe saving, session, quick unlock, settings; no UI |
| `:app` | `android/app` | Compose screens, autofill, credential provider, scanner |

- Kotlin, Jetpack Compose, Material 3. Android 9 (API 28) and later; passkeys need Android 14.
- No `INTERNET` permission, checked by a test on the merged manifest. QR codes are read by
  ZXing on the phone, not by a Google service.
- Nothing secret in saved instance state, logs, crash text or the recents picture.
  `FLAG_SECURE` is on by default.

## Safe saving through a provider

Android gives no atomic replace for a provider's file: a write truncates it first. So:

1. Read the file as it is now. If it changed since we last read it, merge it (`reconcile_file`).
2. `save`, then `verify_saved` on the bytes.
3. Keep the file's present bytes as a backup, and the new bytes as a pending copy, both in
   the app's private storage, flushed and read back. Only then touch the provider's file.
4. Write, close, read back and compare every byte.
5. Equal: drop the pending copy. Anything else: keep it, say so, and offer to try again.
6. At the next unlock a pending copy that the file does not contain is merged into it, so a
   killed app or a provider that lost the write costs nothing.

A finished save means the provider has the bytes. Whether it uploaded them is up to it.

## Findings

Research on 2026-12-22, not yet checked on a phone:

- `compileSdk` 36 limits Compose, lifecycle and core to the versions in `libs.versions.toml`.
- Hand the code over with `Intent(ACTION_VIEW, uri).setPackage("com.google.android.gms")`.
  Schemes are case-sensitive: try `FIDO:/` first, then `fido:/` once.
- **Xiaomi HyperOS:** its passkey chooser crashed when an entry carried
  `BiometricPromptData`, so we leave that out and show our own prompt. Some ROMs for China
  allow only Xiaomi's own password manager; global ROMs are unknown.
- OneDrive works through the picker. Users of other apps reported stale copies and a write
  that never reached the cloud. Dropbox is reported not to offer its files there.
