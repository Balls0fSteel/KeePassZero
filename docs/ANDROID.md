# KeePassZero on Android

A preview for Android 9 and later: it opens, edits and saves KDBX files, fills passwords
and one-time codes, and keeps passkeys (Android 14 and later). It has not been released.
Why it is built this way: [D34](DECISIONS.md#d34--the-android-app). State of the work:
[android.md](work/android.md). Checks on a phone: [ANDROID-MANUAL-TESTS.md](ANDROID-MANUAL-TESTS.md).

## Using it

- **Open a database** through the system's file picker. OneDrive and other cloud apps on the
  phone appear there if they offer their files to it. The cloud app moves the file; this app
  has no internet permission. "Saved" means the cloud app has the file, not that it has
  uploaded it.
- **Changes made elsewhere** are merged when you save, unlock or come back to the app. If the
  cloud app puts an older file back, the last version this phone saved is merged into it at the
  next unlock. So entries also come back after you restore an older version on purpose: delete
  them in the app instead.
- **Opening from the OneDrive app:** tap the database there and choose KeePassZero. OneDrive only
  lends the file for reading. Choose the same file once with **Open database**; after that,
  opening it from OneDrive can save too.
- **OneDrive shows an empty folder** in the file window: pull the list down, or open the OneDrive
  app for a moment first. The app starts with the database used last, so this is needed once.
- **A second file ending in " 1" in OneDrive** means two devices saved at once. Unlock the database
  on the phone again: its change is then merged into the main file. Look into both files before you
  delete the copy.
- **New databases:** OneDrive does not let other apps create files. Save the new database on the
  phone, move it to OneDrive, and open it from there.
- **If a save does not arrive**, the line at the bottom says so. The change is kept encrypted
  on the phone and tried again. Earlier versions are under **… → Backups**.
- **Locking:** when the screen goes off, a minute after leaving the app, and after five minutes
  without use. Turn on **quick unlock** to open with a fingerprint or face for a few days.
- **Passwords and passkeys in other apps:** **Settings → Autofill** opens the phone's own pages
  to turn both on. On Xiaomi, Redmi and POCO phones look for "Additional services" there.
- **A passkey for another device:** choose "Use a phone or tablet" on the computer, then
  **Scan QR code** here. Bluetooth must be on. The phone's own camera often shows the code
  only as text. Google Play services does the exchange with the computer, and Android asks
  where to keep the passkey: choose KeePassZero.

An entry fills an app's own login form when one of its addresses is `androidapp://` and the
app's id. Otherwise use the search in the suggestion; it warns when an entry belongs elsewhere.

## Building

Needs Java 17 or later, the Android SDK (platform 36, build tools) and the NDK r28 or newer.
Name the SDK in `ANDROID_HOME` or in the untracked `android/local.properties` (`sdk.dir=`).

```bash
rustup target add aarch64-linux-android armv7-linux-androideabi x86_64-linux-android
nice -n 19 tools/build-android.sh                       # Rust core and Kotlin bindings
(cd android && nice -n 19 ./gradlew assembleDebug assembleDebugAndroidTest testDebugUnitTest)
nice -n 19 tools/android-emulator.sh up 36              # also 34 and 36-16k; prints the serial
nice -n 19 tools/android-test.sh emulator-5556          # core, fill and app tests on it
tools/android-emulator.sh down emulator-5556
(cd android && nice -n 19 ./gradlew assembleRelease lintRelease)
tools/check-apk.sh target/android/app/outputs/apk/release/app-release-unsigned.apk
```

`android/local.properties` also takes `kpz.applicationId` and, to sign a release build,
`kpz.storeFile`, `kpz.storePassword`, `kpz.keyAlias` and `kpz.keyPassword`. None of them belong
in a tracked file. `android/fillclient` is a login app for the tests and is never shipped.
