# Android app

Goal: a native Android app on the shared Rust core that opens and safely saves databases
from OneDrive and other providers, fills passwords and one-time codes, and keeps passkeys,
including one another device offers as a QR code (D34).

## Done when

- [ ] Opens, browses, searches, edits, creates and saves KDBX files through the system
      file picker, with local files, OneDrive and Nextcloud checked.
- [x] A save survives a killed app, a full disk, a provider that truncates, returns stale
      data or refuses writes, and a change made elsewhere meanwhile.
- [ ] Quick unlock with a fingerprint or face (emulated finger only so far), automatic
      locking, clipboard clearing.
- [x] Autofill for passwords and one-time codes in apps and browsers.
- [ ] Passkeys: create and sign in on the phone, and from a scanned QR code.
- [ ] Tested on Android 9, 14 and 16, with 16 KB pages, and on a real phone. (14, 16 and
      16 KB pages done, on emulators.)
- [x] Files edited in turn on Android and in desktop apps stay complete
      (`tools/android-relay.py`, with `kpz` and KeePassXC).

## Shape

| Part | Where | Holds |
|---|---|---|
| Core | `tools/build-android.sh` builds `kpz-ffi` as `libkpz_ffi.so` and its Kotlin bindings | all format, crypto, merge and passkey work (D2) |
| `:core` | `android/core` | bindings, file access, safe saving, session, quick unlock, settings; no UI |
| `:fill` | `android/fill` | autofill, password and passkey provider with their pages, QR scanner |
| `:app` | `android/app` | Compose screens; builds the online and the offline app (D38) |
| `:fillclient` | `android/fillclient` | login app the tests sign in from; never shipped |

- Kotlin, Jetpack Compose, Material 3. Android 9 (API 28) and later; passkeys need Android 14.
- `INTERNET` only for `:cloud`, and not at all in the offline app (D38), checked on the finished package by `tools/check-apk.sh`. QR codes are read by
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

The last version saved here is kept too. If the provider later shows a file without it, the
next unlock merges it back in.

## Cloud services

`:cloud` implements core's `Cloud` interface; `Documents` sends every `kpz-cloud://` address
there, so opening, saving, merging, backups and quick unlock are the same as for a picked file.
Tests run against `FakeGraph`, a strict simulation written from Microsoft's documentation.

With a real personal account and a synthetic database, 2026-12-22:

- Sign-in, the `msauth://` redirect, the list, opening and saving work.
- A computer and the phone changed the same file within seconds: both changes ended up in the
  one file and no second copy appeared.
- **The search gives some files twice.** The list crashed on the repeated ID; now each is
  listed once.
- **The search also finds what others share.** Those items carry `remoteItem` and another
  `driveId`, and `/me/drive/items/<id>` refuses them with 400 `invalidRequest`. They are now
  asked for under `/drives/<drive>/items/<id>`, and `CloudItem.id` is "drive/item" for them.
  All of them answered there. Saving to a file someone else shares is only simulated so far.
- Not tried on the real service: no connection, a sign-in that ran out, a new database.

Read on 2026-12-22 in the providers' own documentation:

- **OneDrive:** `If-Match` is documented for upload sessions, not for the simple upload. Only
  `quickXorHash` is promised on personal and work accounts. Lasting tokens live 90 days and are
  replaced at each use. The registration page says people with a work or school account cannot
  agree to a new app without a verified publisher; verification needs a partner account and an
  own domain. Personal accounts are not named there.
- **Dropbox** is built in (D36) and tested on a simulation (`FakeDropbox`) written from the
  documentation and Dropbox's published API specification. The search by the
  ending `kdbx` and an upload to an `id:` address work on the real one too. Open there: a change
  from two devices at once, no connection, a team's space. A lasting token does not run out. 500 users at
  most until Dropbox approves the app, and it must be applied for once 50 have linked it.
- **Google Drive** is built in (D37), tested on a simulation (`FakeDrive`) and, on 2026-12-22, with a real account:
  - Signing in, making, saving, opening again, and choosing a file of another app on Google's page all work.
  - **Version 2 honours `If-Match`,** which its documentation does not promise: an upload with an old `etag` gets 412
    `conditionNotMet` and the newer version stays. In parts, the start is accepted (200) even with an old `etag`, but the
    end is refused with 412, also when the change came after the start.
  - In production since then, without a review. Google shows no name or logo of ours until the branding is
    verified, which needs proof that the website is ours.
  - Open: a file above 8 MB, which goes up in several parts, no connection, shared drives.

## Known gaps

- Not tried yet: a real fingerprint, the passkey exchange with a computer, other cloud
  apps than OneDrive, TalkBack, Android 9 to 13.
- **On one Xiaomi phone (HyperOS 4, Android 17)** the switch that turns KeePassZero on for
  passkeys moved when tapped through USB, but the system did not store it. A finger is untested.
- OneDrive's app offers opening files but not creating them. Make a new database on the phone
  and move it to OneDrive.
- An app's own login form matches only entries with an `androidapp://` address.
- Edits typed but not saved are lost when the database locks.
- An older version put back on purpose at the provider is merged with the newer one again.
- Android 14 may not say whether KeePassZero is turned on for passkeys (its own check failed
  with a system error on the emulator). Settings says so and the scanner goes ahead.

## Findings

- **Android 14 blocks the "save login" page** when the system opens it for the app being
  filled. The autofill service opens it itself on that version. Android 16 does not need this;
  Android 15 is untested.
- A password field that is turned off during the unlock loses the keyboard. Both unlock pages
  give it back after a wrong password.
- JNA brings libraries for processors our core is not built for; the package leaves them out.

On a Xiaomi phone with HyperOS 4 (global) and Android 17, 2026-12-22:

- Opening, editing and saving work in Downloads and through OneDrive. A save reached a computer
  in seconds.
- **A change on both sides at once:** OneDrive kept the computer's version under the name and put
  the phone's into a copy ending in " 1", although the phone's write and read-back had
  succeeded. The next unlock merged the phone's last version into the main file, and both
  changes were there. The copy stays behind.
- **Opened from the OneDrive app**, a file comes read-only and for that one time. The app now
  uses the access from an earlier pick when name, provider and bytes are the same, and says on
  the unlock page when it has none. The new build is not yet tried with OneDrive itself.
- The system's file window often shows OneDrive's folder empty until it is pulled down. That
  list is OneDrive's; the app never sees it.
- Play services answers `FIDO:/` and `fido:/`. Other password managers may be turned on.

Research on 2026-12-22, not all checked on a phone:

- `compileSdk` 36 limits Compose, lifecycle and core to the versions in `libs.versions.toml`.
- Hand the code over with `Intent(ACTION_VIEW, uri).setPackage("com.google.android.gms")`.
  Schemes are case-sensitive: try `FIDO:/` first, then `fido:/` once.
- **Xiaomi HyperOS:** its passkey chooser crashed when an entry carried
  `BiometricPromptData`, so we leave that out and show our own prompt. Some ROMs for China
  allow only Xiaomi's own password manager; global ROMs are unknown.
- OneDrive works through the picker. Users of other apps reported stale copies and a write
  that never reached the cloud. Dropbox is reported not to offer its files there.
