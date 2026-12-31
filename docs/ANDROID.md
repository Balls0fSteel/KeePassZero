# VaultBadger on Android

A preview for Android 9 and later: it opens, edits and saves KDBX files, fills passwords
and one-time codes, and keeps passkeys (Android 14 and later). [1.0 Beta 7](BETA.md) has it as a download.
Why it is built this way: [D34](DECISIONS.md#d34--the-android-app). State of the work:
[android.md](work/android.md). Checks on a phone: [ANDROID-MANUAL-TESTS.md](ANDROID-MANUAL-TESTS.md).

The [Google Play listing and icon](../packaging/STORES.md) use the longer store title.
Keep the application ID and signing key for each edition. Android remembers the
full names of the launcher activity, autofill service and credential provider.
Their original package names preserve shortcuts and system settings on upgrade.

## Using it

- **OneDrive:** tap **Open database**, then **Sign in to OneDrive**. The browser shows Microsoft's
  page. After that the app lists the databases it finds in your OneDrive, and your folders. New
  databases can go there too. The app starts with the database used last.
- **Dropbox:** the same way, with **Sign in to Dropbox**. Each service needs a build with its
  [registration](#registering-with-the-services); one without it is not offered.
- **Google Drive:** tap **Sign in to Google Drive** and choose the database on Google's page. The app sees only
  the files you choose there and those it makes; **Choose a database in Google Drive** adds another. New databases
  go to the top of your Drive.
- **Without a connection** the last version seen on this phone opens. Changes wait, encrypted, and
  are merged into the file at the next save or unlock with a connection.
- **VaultBadger Offline** is the same app without any internet access (D38): it has no sign-in to cloud services, and
  Android refuses it every connection. It opens files on the phone, and those another app offers in the file window.
- **Other places:** **This phone or another app** opens the system's file window, which shows
  others when their apps are installed. There "Saved" means the other
  app has the file, not that it has uploaded it.
- **Changes made elsewhere** are merged when you save, unlock or come back to the app. If the
  cloud app puts an older file back, the last version this phone saved is merged into it at the
  next unlock. So entries also come back after you restore an older version on purpose: delete
  them in the app instead.
- **OneDrive through its own app** also works, with limits. Its folder may look empty in the file
  window until you pull the list down. A database tapped in the OneDrive app is lent for reading
  only, unless you chose the same file once in the file window. And when two devices save at
  once it makes a second file ending in " 1": unlock on the phone again to merge, bring in
  the second file with **… → Database → Merge another file…**, and look into both files before you delete one.
  Signing in to OneDrive in VaultBadger has none of these.
- **Saving** happens by itself after each change; the app says "Saved" for a moment.
- **If a save does not arrive**, a red line at the bottom says so and stays until it does. The change is kept
  encrypted on the phone and tried again. Earlier versions are under **… → Database → Backups**.
- **… → Database** has all that concerns the file as a whole: its settings, the master password, quick unlock,
  backups, merge, import and export.
- **Locking:** when the screen goes off, a minute after leaving the app, and after five minutes
  without use. Turn on **quick unlock** under **… → Database** to open with a fingerprint or face for a few days.
  An entry you were editing is kept, encrypted, and offered after the next unlock. The same copy is
  made when you only switch to another app, in case Android ends VaultBadger there.
- **Passwords and passkeys in other apps:** **Settings → Autofill** opens the phone's own pages
  to turn both on. On Xiaomi, Redmi and POCO phones look for "Additional services" there. Chrome ignores such
  a service until you also choose **Autofill using another service** in Chrome, under **Settings → Autofill
  services**. While filling is on, **Settings → Autofill** in VaultBadger says whether Chrome has it, and
  opens that page when tapped. When you pick an
  entry that is not linked to the app or site, tick the box above the list to have it offered from then on. A new
  passkey can go into the login you already have for the site.
- **One-time codes and passkeys of an entry:** edit the entry to add a code by QR code, key or
  link, to change it, or to remove the code or the passkey. Make sure that you can still sign
  in before you remove one. The entry's history keeps the earlier version.
- **Favorites:** the star at the top of an entry. They have a list of their own, and the first page shows some of them
  with the entries changed last. In the file a favorite has the tag `Favorite`, which other KeePass apps show as
  a tag; this app shows only the star. **… → Sort by last change** in a list applies to all lists.
- **Copying:** tap a value or the button beside it, a code too.
- **Long lists** have a handle at the right edge; drag it to move quickly. The letter beside it shows where you are.
- **… → Password health** checks for reused, weak and expired passwords on the phone.
- **Import and export** are under **… → Database**. **Import…** reads CSV, Bitwarden JSON and 1Password 1PUX files, and
  **Export as CSV…** writes a file that is not encrypted.
- **A key file:** **Create a new key file**, for a new database or under **… → Database → Change master
  password**, asks where to save the file, reads it back, and only then uses it. It never replaces a file.
  Without that file the database cannot be opened, so keep a copy of it apart from the database.
  A KeePass database is refused as a key file, because every save changes it. Leaving the password empty makes the
  key file the whole key, so the app asks first, as it does before you stop using a key file.
- **Values that refer to another entry** (`{REF:…}`) are copied resolved, and a hidden value such as a password is also
  shown resolved. A user name, an address or notes show the text as stored, and so does the edit page.
- **… → Password generator** makes a password and copies it without an entry. The copy is cleared like any other.
- **… → Database → Merge another file…** brings in another copy of the open database, such as one a cloud app made. The copy
  must have the same master key and is only read. This cannot be undone, but **Backups** keeps the file as it was.
  Another database, even with the same password, is refused.
- **A passkey for another device:** choose "Use a phone or tablet" on the computer, then
  **Scan QR code** here. Bluetooth must be on. The phone's own camera often shows the code
  only as text. Google Play services does the exchange with the computer, and Android asks
  where to keep the passkey: choose VaultBadger.

Android does not say which port a web page has. So for an address without a domain name, such as
`http://localhost:8123` or `https://192.0.2.7:5001`, every entry for that host is offered, whatever its port.

A database is offered for filling and for passkeys once it has been unlocked in the app.

An entry fills an app's own login form when one of its addresses is `androidapp://` and the
app's id. Otherwise use the search in the suggestion; it warns when an entry belongs elsewhere.

## Building

Needs Java 17 or later, the Android SDK (platform 36, build tools) and the NDK r28 or newer.
Name the SDK in `ANDROID_HOME` or in the untracked `android/local.properties` (`sdk.dir=`).

```bash
rustup target add aarch64-linux-android armv7-linux-androideabi x86_64-linux-android
nice -n 19 tools/build-android.sh                       # Rust core and Kotlin bindings
(cd android && nice -n 19 ./gradlew assembleDebug assembleAndroidTest testDebugUnitTest testOnlineDebugUnitTest testOfflineDebugUnitTest)
nice -n 19 tools/android-emulator.sh up 36              # also 34 and 36-16k; prints the serial
nice -n 19 tools/android-test.sh emulator-5556          # all device tests on it, of both apps
tools/android-emulator.sh down emulator-5556
(cd android && nice -n 19 ./gradlew assembleRelease lintRelease lintOnlineRelease lintOfflineRelease)
tools/check-apk.sh target/android/app/outputs/apk/online/release/app-online-release-unsigned.apk
tools/check-apk.sh --offline target/android/app/outputs/apk/offline/release/app-offline-release-unsigned.apk
```

The app comes in two versions: `online` and `offline`. For one of them name it in the task, as in
`assembleOfflineRelease`. Tasks without a name, such as `lintRelease`, may skip the app.

`android/local.properties` also takes `kpz.applicationId` and, to sign a release build,
`kpz.storeFile`, `kpz.storePassword`, `kpz.keyAlias` and `kpz.keyPassword`. None of them belong
in a tracked file. `android/fillclient` is a login app for the tests and is never shipped.

## Registering with the services

A build can reach a service only with an ID, which whoever publishes the app gets from that
service. Forks need their own. No service needs a secret in the app; do not create one.

### Registering with Microsoft

1. Open <https://entra.microsoft.com>, then **App registrations → New registration**. Choose
   accounts in any organisation **and personal Microsoft accounts**. The name is shown to users.
2. Under **Authentication → Add a platform → Android**, enter the application ID and the
   signature hash of the signing key. Each signing key needs its own entry:
   `apksigner verify --print-certs app.apk | sed -n 's/.*SHA-1 digest: //p' | xxd -r -p | base64`
3. Put the **Application (client) ID** into `android/local.properties` as
   `kpz.oneDriveClientId`.

The [iPhone app](IPHONE-MANUAL-TESTS.md#registering-the-iphone-app) uses the same registrations, with additions.

### Registering with Dropbox

1. Open <https://www.dropbox.com/developers/apps>, then **Create app**: **Scoped access**, **Full
   Dropbox**. The name must not contain "Dropbox".
2. Under **Permissions** tick `account_info.read`, `files.metadata.read`, `files.content.read`
   and `files.content.write`, and submit. This comes before the first sign-in.
3. Under **Settings** add the redirect address `<application ID>://dropbox`, word for word, and
   keep public clients (PKCE) allowed.
4. Put the **App key** into `android/local.properties` as `kpz.dropboxAppKey`.

At first only the account that made the registration can sign in; anyone else reads that the app
"has reached its user limit". **Enable additional users** allows 500. Dropbox reviews an app for
production only from 50 users on, unless there is a strong reason for an early review, and from
then on the approval must come within two weeks or nobody new can sign in. The review wants an icon;
[icons and text](work/dropbox-approval.md) are ready.

### Registering with Google

1. Open <https://console.cloud.google.com>, make a project, and turn on the **Google Drive API** and the
   **Google Picker API** in it. No billing account is needed.
2. Under **Google Auth Platform** give the app name, a support address (people who sign in may see it) and
   **External** as the audience. Ask for no more than `drive.file`: anything wider needs a review by Google.
3. Under **Clients** create one of the type **Android** with the application ID and the SHA-1 fingerprint of the
   signing key (`apksigner verify --print-certs app.apk`). Under **Advanced settings** turn on **Custom URI
   scheme**. Each signing key needs its own client.
4. Put the **Client ID** into `android/local.properties` as `kpz.googleClientId`.

While the status is **Testing**, only the listed test users can sign in, and each sign-in ends after seven days.
**Publish app** under **Audience** opens it to everyone; it first wants a home page and a privacy policy under **Branding**.
