# KeePassZero 1.0 Beta 3

[Download the beta](https://github.com/Balls0fSteel/KeePassZero/releases/tag/v1.0.0-beta.3)

Test editing, verified saves and recovery with a disposable KDBX file.
Keep an independent backup. A successful local save does not confirm that
a cloud provider has finished uploading your changes.

## Choose a platform

- **Windows** — Download the unsigned portable app for x64 (Intel or AMD)
  or ARM64. For browser integration only, put the matching proxy next to the
  executable and keep both filenames unchanged. See the [Windows guide](WINDOWS-GUIDE.md).
  The app has no update checker. Return to GitHub for new versions.
- **Android** — Download one of two APK files for Android 9 or later. `keepasszero-android` can sign in to OneDrive,
  Dropbox and Google Drive. `keepasszero-android-offline` has no internet permission and opens files on the
  phone. Android asks before it installs an app from a browser. Both are previews with an app ID of their own: the
  final app may have to be installed anew. See the [Android guide](ANDROID.md).
- **Linux** — Build the [GTK 4 app](LINUX.md) or [terminal tools](LINUX-TERMINAL.md)
  from the tagged source. AppImage and static builds are for local testing.
- **Mac and iPhone** — The existing TestFlight builds are invitation-only and
  have separate version numbers. Independent Apple distribution continues
  through TestFlight. The GitHub release includes Apple source only.

## New in Beta 3

Edit an entry to change or remove its one-time code, or to remove its passkey. On Windows, use **Code, passkey…**.
Please test this with disposable entries: compare a changed code with another authenticator, then check that the
entry's history still has the earlier version. Before you remove a code or passkey from a real entry, make sure that
you can sign in another way.

## Coming from Beta 1

Beta 1 wrote databases with the AES-KDF key derivation in a form that KeePassium refuses. No data is lost.
Open and save such a file once with Beta 2 or later to repair it. Databases with Argon2, the default for new ones, are not affected.

## Check the Windows download

Download SHA256SUMS from the same release. In PowerShell, run the following
in the download folder, substituting the exact filename you downloaded.

```powershell
Get-FileHash .\keepasszero-windows-1.0.0-beta.3-x64.exe -Algorithm SHA256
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

[Report a problem](https://github.com/Balls0fSteel/KeePassZero/issues)
with the version, platform and steps using invented data. Keep passwords,
database files, key files, personal details and private screenshots out of
reports. [Report security issues privately](../SECURITY.md).
