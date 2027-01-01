# VaultBadger 1.0 beta testing

KeePassZero is now **VaultBadger**. Look for the badger icon. Your existing
KDBX files work without conversion. Check that your recent files and AutoFill settings remain available.

[Android Beta 8](https://github.com/Balls0fSteel/VaultBadger/releases/tag/android-v1.0.0-beta.8) · [Windows and Linux Beta 7](https://github.com/Balls0fSteel/VaultBadger/releases/tag/v1.0.0-beta.7)

Test editing, verified saves and recovery with a disposable KDBX file.
Keep an independent backup. A successful local save does not confirm that
a cloud provider has finished uploading your changes.

## Choose a platform

**Windows users through Beta 6** need to install Beta 7 manually from
[Releases](https://github.com/Balls0fSteel/VaultBadger/releases). The old updater checks the former website address.

- **Windows** — Download the setup program for x64 (Intel or AMD) or ARM64. It installs VaultBadger with browser support and,
  if you allow it, looks for new versions. Without installing, use the portable app; for browser integration put the matching
  proxy next to it and keep both filenames unchanged. All are unsigned. See the [Windows guide](WINDOWS-GUIDE.md).
- **Android** — Install the matching Beta 8 APK over your existing edition on Android 9 or later.
  Try filling a password on a screen without a username field and saving a new password on its own. `vaultbadger-android` can sign in to OneDrive,
  Dropbox and Google Drive. `vaultbadger-android-offline` has no internet permission and opens files on the
  phone. Android asks before it installs an app from a browser. Both are previews with an app ID of their own: the
  final app may have to be installed anew. See the [Android guide](ANDROID.md).
- **Linux** — Build the [GTK 4 app](LINUX.md) or [terminal tools](LINUX-TERMINAL.md)
  from the tagged source. AppImage and static builds are for local testing.
- **Mac and iPhone** — The existing TestFlight builds are invitation-only and
  have separate version numbers. Independent Apple distribution continues
  through TestFlight. The GitHub release includes Apple source only.

## Desktop passkeys

**Create and use a passkey without a phone** on [Mac](MAC-GUIDE.md#create-a-passkey-through-the-browser-extension),
[Windows](WINDOWS-GUIDE.md#create-a-passkey-on-this-computer) and [Linux GTK](LINUX.md#create-a-passkey-on-this-computer).

1. Unlock a writable KDBX 4 database. Pair KeePassXC-Browser and choose
   **General → Passkeys → Enable passkeys** in the extension. On the Mac you
   can also use [AutoFill](MAC-GUIDE.md#autofill).
2. Choose **Add passkey** on the website. In VaultBadger, check the website and
   account. Save the passkey alongside an existing password or in a new entry.
   VaultBadger verifies the save before replying to the browser.
3. Wait for the website to confirm. Lock and reopen your database and try
   signing in with the passkey. Keep another way to sign in until this works.
   If the browser closes during a save, check the site's passkey list before
   deleting a local key.

**Read QR images on desktop.** Choose **Read QR Code** to open an image or
paste a screenshot. Review an authenticator setup before saving it. A browser's
phone QR opens a guide to desktop sign-in. You can still show the code for a
nearby phone. Use only a request you started yourself. Delete sensitive
screenshots and clear clipboard history when finished.

**Windows** has clearer title bar and taskbar icons at different display scales.
The Android and iPhone builds include the updated shared code. The new browser
and screenshot options are for desktop apps.

## Updating from Betas 1 to 4

**Windows Betas 1 to 4 never clear a copied password from the clipboard.**
It stays after the time is up, after a lock and after closing the app, until
something else is copied. Beta 5 and later clear it.

Beta 5 also fixed errors that could cost data. Update **every** device that opens the same database.

- Editing an entry dropped a password that was part of its web address (`https://name:password@site`).
- On Windows, editing a custom field called "password" or the like could empty it, and Ctrl+L did nothing during a save.
- On Windows, a save that had to wait for another program could overwrite what that program had just saved.
- Two devices that each deleted something before their first sync could never merge again.
- On the Mac, changes to a file that was read-only when it was opened were kept, but never offered again.
- An export from Enpass was imported wrongly: a login could be missing and a password could become the name of a field. Beta 5 refuses these files. If you imported one, compare the entries with Enpass.
- Android: the keyboard could learn from what you typed in the filling pages, and files you had never unlocked were offered for filling.
- The iPhone app could crash when you came back to it while the window for saving an attachment was open. The Android app could crash when it filled a login from a locked database on Android 9 and possibly 10.

If a password seems to have gone back to an old one, or a field is empty, look in the history of the entry first.

Beta 1 also wrote databases with the AES-KDF key derivation in a form that KeePassium refuses. No data is lost.
Open and save such a file once to repair it. Databases with Argon2, the default for new ones, are not affected.

## Check the Windows download

Download SHA256SUMS from the same release. In PowerShell, run the following
in the download folder, substituting the exact filename you downloaded.

```powershell
Get-FileHash .\vaultbadger-setup-1.0.0-beta.7-x64.exe -Algorithm SHA256
```

Compare the entire result with the matching line in SHA256SUMS. Repeat for
the proxy if needed. Stop on any mismatch. Windows SmartScreen may warn
because these files are unsigned. The checksum verifies file integrity only.
Do not run a file if you are unsure of its origin.

## First test

1. Make a separate copy of a [synthetic database](../tests/fixtures/MANIFEST.md)
   outside the source tree. Start with a local file and made-up logins.
2. Edit one entry, save, lock and reopen. Check the change and an unrelated
   entry in a second KeePass reader. Writing a legacy file can upgrade it to KDBX 4.1.
3. Recover the previous version to a different file and verify both copies.
4. Repeat with a disposable synced file. Wait for synchronization, then
   check both devices. Keep all versions if a conflict appears. The iPhone
   beta does not automatically find separate conflict copies.

More checks are available for [Windows](WINDOWS-MANUAL-TESTS.md),
[Android](ANDROID-MANUAL-TESTS.md), [Linux](LINUX-MANUAL-TESTS.md), [Mac](MANUAL-TESTS.md) and [iPhone](IPHONE-MANUAL-TESTS.md).
Browser integration, hardware keys and cloud-provider behavior still need
testing on real devices.

[Report a problem](https://github.com/Balls0fSteel/VaultBadger/issues)
with the version, platform and steps using invented data. Keep passwords,
database files, key files, personal details and private screenshots out of
reports. [Report security issues privately](../SECURITY.md).
