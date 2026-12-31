# VaultBadger on iPhone

Local files, editing, locking and the pages were tried in simulators on 2026-12-29; see the [record](work/done/test-round-2026-12.md). The boxes stay open for real devices.

## Install the internal beta

- [ ] In TestFlight, check that VaultBadger **1.0 (14)** is the iPhone build.
  Install it on iOS 26 or newer. Keep a separate verified copy of every
  database elsewhere. Uninstalling the app can remove all local recovery files.
- [ ] Use **only disposable databases** until the tests below pass, especially
  the two-device save, offline and recovery checks. Start with a local file,
  then OneDrive, then the other providers you use.

This version edits existing KDBX files one at a time. For files chosen in
Files, Files handles downloads and synchronization. A successful write means the file passed local checks.
Check the desktop copy separately to confirm the provider has uploaded it.
New databases can be made on the phone (from 1.0 (12)). Phone AutoFill fills passwords and time-based
codes. Passkeys and the QR scanner come with 1.0 (9). Hardware keys
remain outside this version.

<details>
<summary>Optional local development build</summary>

- [ ] On the Mac, run `nice -n 19 tools/build-xcframework.sh` from the repository
  root with the iOS device and Apple Silicon simulator Rust targets installed.
  A Mac-only framework lacks the iOS slices.
- [ ] Open `apple/VaultBadger-iOS.xcodeproj`. Use the **VaultBadger-iOS** scheme.
  Use the team and unique bundle prefix in the ignored `apple/Config/Local.xcconfig`
  (see the example alongside it). Check signing on the app and extension.
  Use the existing app identifier and its `.autofill` extension. Both targets
  need AutoFill Credential Provider and the same first Keychain access group.
  The phone app shares a device-only bookmark index and Quick Unlock through
  the Keychain. No iOS App Group is required.
- [ ] Choose your paired iPhone in Xcode and run the app. A simulator build or
  unsigned device build cannot be installed on your phone.

</details>

## First pass with disposable files

Use copies of the [synthetic fixtures](../tests/fixtures/MANIFEST.md) or a
throwaway vault with a dummy login for a site you control. Keep the original
on your Mac. Never enter real credentials in the test vault.

- [ ] Start with `k40_aeskdf10_aes_pw.kdbx` from On My iPhone. Choose **Open
  Database**, cancel once, then select the file. Try a wrong password, then
  `demopass`. Also open it from Files using **Open With**.
- [ ] Try `k40_argon2d_aes_pw_keyfile_xmlv2.kdbx` with `demopass`. Without
  the key file it must stay locked. Select `keyfile_xmlv2_a.keyx` and try again.
  Test remembering and removing the key file.
- [ ] Tap the name above the list to choose another list or group. Swipe an entry to
  either side, and hold it: user name, password and one-time code can be copied from there,
  and a message says when the clipboard is cleared.
- [ ] Search, clear search, expand a group, select an entry, reveal and hide
  its password. Check a narrow screen, rotation, larger text and VoiceOver.
  Lock, unlock and confirm the group and entry return with secrets hidden.
- [ ] Switch apps from an entry and from the group sheet. Check the app
  switcher hides the vault. On return require authentication. Repeat after
  locking the phone and after five idle minutes with a detail open.
- [ ] Under **Settings → Locking** set **Lock after inactivity** to 1 min: the database locks by itself after a minute.
  With **Never** it stays open, but switching apps still locks it. Set **Clear copied passwords after** to 10 s and check that too.
- [ ] Copy a test password, switch to another app and paste it. Wait until its time is up: pasting gives nothing.
  Copy again and let the app lock itself by the idle time: the value is gone at once, while someone else's newer clipboard item survives.

## Editing and saving

- [ ] In **… → New Group**, create a group, then tap **+**. Cancel a new
  entry and confirm no blank entry appears. Create one with a title, login,
  generated password, URL, multiline notes, tags, expiry, a protected custom
  field and a small attachment. A missing or duplicate field name must block
  Save. Confirm the new entry appears in the intended group.
- [ ] Open the entry and tap **Edit**. Change a field and cancel. Check the
  original remains. Save another change, lock, reopen and inspect it. Exercise
  **… → Undo** and **Redo**. Verify the same file in a desktop KeePass reader,
  including custom fields, the attachment and unrelated entries.
- [ ] Delete a disposable entry. Check the confirmation and the recycle bin
  where enabled. Verify Undo before locking. Try rotating the phone and
  using large text with the keyboard up.
- [ ] Enable Quick Unlock before saving, then check Face ID after saving
  and again after force-quitting and reopening. Verify the new password
  through AutoFill with the main app closed.
- [ ] Use a disposable KDBX 3.1 file. Confirm an upgrade is required before
  writing. Check that the old file remains on disk until you approve, and
  that an encrypted copy of the previous version is available afterward.

## New databases, password health, import and export

- [ ] On the home screen choose **New Database**. Different passwords must block **Create…**. Create it, cancel the Files
  picker and check that the form still has what you typed. Then save it to On My iPhone. It opens unlocked and empty.
  Add an entry, lock, reopen and check it. Repeat in iCloud Drive and at one provider, and once with a key file.
- [ ] Open the new file in a desktop KeePass app.
- [ ] **… → Import…**: choose a made-up CSV file from Files. The summary must appear before anything changes. Import, check the
  "Imported" group, then Undo. Import the same file twice: the second time there is nothing to import.
- [ ] **… → Password Health**: open an entry from the list, change its password and go back. The list must follow. Leave
  an entry out and take it back.
- [ ] **… → Export as CSV…**: read the warning, cancel, then export a throwaway database to On My iPhone and delete the file.
  Lock the phone while the picker is open: on return the database is locked and the picker is gone.

- [ ] In **New Database** choose **Create…** beside the key file. Cancel the picker: the key file is still "None". Save it to On My
  iPhone: its name and a warning show. Create the database, lock it, and check that it opens with that file and not
  without it. Do the same in **Change Master Key**.
- [ ] In **New Database** give only a key file and no password: a question comes before the file is made.
- [ ] Open a database with a key file, then **… → Change Master Key**: the key file is chosen already. Change only the password:
  the database still needs the file. Remove the key file in the form: a question comes first. Without **Remember this key file**, unlock with
  Face ID and change the password: the app says that it cannot tell whether a key file is in use.

- [ ] Choose **Password Generator** on the home screen and in **…** of an open database. Change the kind and the length, tap
  **Copy** and paste into an entry's notes. Switch apps with it open: the copied password can be pasted there until its time is up, and on return the generator is closed.
- [ ] Copy a throwaway database, add an entry to the copy in a desktop app, then choose **… → Merge Another File…** and that copy.
  A question comes first. The entry appears, the top of the list says what was merged, and Undo is off. Choose the same
  file again: there is nothing to merge. A database with another password is refused and changes nothing.
  Lock while it merges: after the next unlock the top of the list says that nothing was merged.
- [ ] Show a password that refers to another entry (`{REF:…}`): the real value appears. **Edit** still has the reference.

## Licences

- [ ] **Settings → Licences** shows the VaultBadger licence and the third-party notices. Both scroll smoothly to the end,
  also with the largest text size, and web links in them open.

## Moving, earlier versions and database settings

- [ ] Open an entry with an attachment, an expiry date and an icon of its own. The page shows them, and at its end when the entry was
  changed and created. Save the attachment: a question about the missing encryption comes first. Lock the phone while the picker is open: on
  return the database is locked, and the picker and the app's own temporary copy are gone.
  Do the same by switching to another app, from the entry page and from the edit form: the app must not close itself.
- [ ] In the recycle bin open an entry, then **… → Restore…** and choose a group. The entry is there again.
- [ ] Open an entry, then **… → Move to…**. The present group is marked and cannot be chosen. Move it, then Undo.
- [ ] **… → Duplicate** opens the copy. **… → Delete** goes back to the list; the entry is in the recycle bin. There, Delete
  asks first, and so does **Empty Recycle Bin…**.
- [ ] **… → Add to Favorites**: the entry has a star and is in the **Favorites** list. Take it out again; its other tags stay.
- [ ] In the group list hold a group: rename it, move it into another group, delete it. The top group can only be renamed.
- [ ] Change an entry twice, then **… → Earlier Versions**. Open one, show its password, go back: it is hidden again. Restore it.
- [ ] **… → Database Settings**: change the name and a limit, save, reopen and check them.
- [ ] **… → Change Master Key** on a throwaway database with Face ID on. Afterwards the old password must fail, the new one
  must work, and Face ID must ask for the new password first. Check AutoFill and a desktop app with the new password.

## Backups and recovery

- [ ] Set **Settings → Backups** to two. Save three distinct changes to a
  local file. From the home screen select **Recover a Backup**. Expect two
  regular backups for this database, newest first. Export each via **Save
  Copy** into a writable folder. Open each with the credentials used at that
  time and check the previous values. The live file must be unchanged.
- [ ] While editing an entry, type a valid change and switch apps before
  tapping Save. Expect a lock and an encrypted recovery copy. Verify the
  original remains unchanged. Reopen from Recents, **Merge Recovered Changes**
  and confirm the edit persists after another unlock. Keep the recovered copy
  separately if you want to compare versions before merging.
- [ ] Repeat with an incomplete custom field. The app must cover the editor
  and require device authentication to correct the draft. Authenticate,
  correct the field and wait five minutes without interacting. Check that the
  idle lock runs again and offers recovery after unlocking. If both recovery
  and saving fail, keep the app open, free space and retry locking. Do not
  force-quit during a failed lock. Unsaved changes may exist only in memory.
- [ ] On a disposable copy, remove the original or revoke write permission
  while editing. Save and lock. Check the warning and export the encrypted
  **Unsaved changes** copy from the home screen even if the original won't
  open. Confirm it contains your edit. Restore a known good original before
  attempting a merge. Failed merges must retain the recovery copy.
- [ ] With recovered changes waiting, change the master key, then choose **Merge Recovered Changes**. Expect a message that
  they need another master key. **Discard Recovered Changes…** asks first, then removes the message and the copy.
- [ ] With Remember databases off or after forgetting a file, check **Recover
  a Backup** by date, size and short identifier. Recovery files can outlive
  their recent-list entry. A newly selected file may have a different ID.

## OneDrive first, then other providers

- [ ] Sign in to OneDrive in its own app. In Files, use **Browse → … → Edit**
  to enable its location. Pick a disposable online-only database there from
  VaultBadger. Unlock, close, force-quit and reopen from Recent Databases.
- [ ] Change a dummy entry on the Mac. Wait for OneDrive to sync. Close and
  reopen the database on the phone and confirm the change appears. Check the
  phone left the file unchanged and no conflict copy was created.
- [ ] Save a new test entry on the phone and confirm it reaches the Mac.
  Edit different entries on the two devices, reconnect and verify both edits.
  For changes to the same entry, inspect history and keep both files if
  OneDrive creates a conflict copy. Automatic discovery of separate conflict
  copies is outside this beta.
- [ ] Switch apps immediately after Save. Check the reopened file or the
  recovery list before repeating. Cancel the Files folder picker during
  export and confirm a later retry succeeds.
- [ ] Repeat online and offline with a downloaded file. Try an unavailable
  file, a rename, removal of access and reselecting it from Files. Expect
  either the provider's available copy or a clear error without revealing
  an old session. Repeat with iCloud Drive, Google Drive and Dropbox as used.

## Cloud services

Not in 1.0 (14). A build offers only the services whose ID it holds; without any, the home screen has no
**Open from Cloud Storage**. These checks need real accounts: the automatic tests use simulated services.

### Registering the iPhone app

`<bundle ID>` is the iPhone app's own, without `.autofill`. Use the registrations of the
[Android app](ANDROID.md); each needs an addition. The IDs go in `apple/Config/Local.xcconfig`,
see the example beside it.

1. **OneDrive:** under **Authentication → Add a platform → iOS / macOS** enter the bundle ID. The page then shows
   the redirect address `msauth.<bundle ID>://auth`. The ID is `KPZ_ONEDRIVE_CLIENT_ID`, the same as on Android.
2. **Dropbox:** under **Settings** add the redirect address `<bundle ID>://dropbox`, word for word. The app key is
   `KPZ_DROPBOX_APP_KEY`, the same as on Android.
3. **Google:** under **Clients** create one of the type **iOS** with the bundle ID, in the same project. Its client ID is
   `KPZ_GOOGLE_CLIENT_ID`, and its own, not Android's. Google documents its file chooser for mobile apps
   without naming this client type, so check it first.

### Checks, for each service

- [ ] Sign in, turn back once, then sign in fully. Open a disposable database: from the list, from a folder, and in
  Google Drive by choosing it on Google's page. Close the app fully and reopen it from the recent list.
- [ ] Save an entry and see it on another device. Change different entries on both, then save on the phone: both stay.
- [ ] Turn on Airplane Mode and open the database again. The app says that it shows the last version seen. Edit, lock,
  unlock, merge the recovered change, go online and tap **Try Again**. The change arrives.
- [ ] Lock right after a save on a slow connection. The change is in the file or in the recovery copy.
- [ ] End the app's access on the service's account page. The app asks to sign in again and still opens the last version.
- [ ] Fill a login from the cloud database with the app closed, first online, then in Airplane Mode. Save a passkey to it.
- [ ] Sign out. After signing out of Google Drive here, check whether the Android app must sign in again, too.

## Face ID

- [ ] With Remember databases on, unlock by password. In the entry list,
  choose **… → Use Face ID**. Accept the system prompt. Background and return,
  then close and reopen the same recent database. Expect one automatic prompt.
- [ ] Cancel or fail Face ID. The vault must stay locked, with password and
  manual Face ID retry available. A different vault must need its own opt-in.
- [ ] Set **Require password after** to one day. After the interval, require
  full credentials. Disable Face ID for the database and verify the shortcut
  disappears. If biometric enrollment changes, check fallback to the password.

## AutoFill on the device

- [ ] While AutoFill is off, the home screen offers **Turn On in Settings**. It opens the
  system's page; once VaultBadger is on, the offer is gone.
- [ ] Enable VaultBadger under **Settings → General → AutoFill & Passwords**.
  With the main app closed, invoke VaultBadger from a sign-in field in Safari
  and in another app. Test password unlock, then Face ID. Confirm the right
  login fills. Cancel an unlock and a selection and confirm nothing fills.
- [ ] Test the remembered OneDrive file and key file separately. Repeat after
  restarting the phone, after revoking Files access, and with an offline file.
  A denied or missing file must fail safely. Reselect it in the main app.
- [ ] Use `gen_k41_chacha20_argon2id_pw_otp_refs.kdbx` with `fixturepass` or
  a disposable TOTP login. Check a code field and repeat after rollover.
  Compare with the Mac while both clocks agree. Each request must authenticate.
- [ ] Choose VaultBadger under **Set Up Codes In** on the same settings page. Open a
  disposable account's setup link in Safari and scan a QR code with Camera. Unlock,
  add the code to an entry and check that the site accepts it.
- [ ] Edit an entry and tap **Scan QR Code** under **One-Time Code**. The rest of the draft
  is still there after the scan and after a cancelled scan. Save, then remove the code.
- [ ] Passkey from another device (1.0 (9) or later, Bluetooth on for both). On a computer,
  open a passkey demo site such as webauthn.io, register, and choose to use a phone or
  tablet. In VaultBadger tap **Scan QR Code**, scan, continue, and choose VaultBadger.
  Unlock, save, and check that the site accepts it and the entry is in the database.
  Turn on **Suggest matching logins**, unlock once, then sign in the same way.
  Repeat the registration with the Camera app.
- [ ] Register and use a passkey in Safari on the phone itself. Cancel once: the site must
  report a failure and the database must stay as it was.
- [ ] Saving a login (iOS 26.2 or later): type a made-up user name and password on a test page in Safari and send the form. When iOS offers
  to save it in VaultBadger, unlock and save. The entry has the site's address and fills the next time. Send the form with another
  password: the entry is proposed for an update and keeps the old one in its history. Cancel once: nothing is saved.
- [ ] Switch away while the provider is unlocked. It must not return an old
  credential on resume. Test a larger synthetic vault. Record any extension
  termination or memory refusal and try again with Quick Unlock enabled.
- [ ] Opt into **Suggest matching logins**, unlock again, and check matching
  sites and an unrelated site. Turn suggestions off and check removal.
  Swipe a recent database to **Forget** it. Check AutoFill and Quick Unlock
  no longer offer it. Turning off **Remember databases** should clear all.

When reporting a problem, include the iOS version, provider, step and outcome.
Omit account details, paths, database contents, screenshots and signing data.
