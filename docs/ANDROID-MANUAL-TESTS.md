# Android checks on a real phone

Use **only disposable databases** until every part below passes, and keep another copy of each.
What the emulators cover is in [android.md](work/android.md).

Tried on emulators on 2026-12-29 (Android 9, 14, 15 and 16); see the [record](work/done/test-round-2026-12.md). The boxes stay open for a real phone.

## First: does this phone allow it?

- [ ] **Settings → Autofill → Passkeys** opens a page where KeePassZero can be turned on. On
  HyperOS look under "Additional services" too. Restart the phone: it is still on.
- [ ] The same for filling passwords.

## Files

- [ ] Open a synthetic database from the phone's storage, change an entry, lock, unlock.
- [ ] The same from **OneDrive**. Then check on the OneDrive website that the file is new, and
  open it on a computer. Repeat with the other cloud apps you use.
- [ ] Change one entry on the computer and another on the phone while the phone is offline.
  Go online, open the app: both changes are in the file on both devices.
- [ ] Restart the phone. The database still opens from the recent list without the picker.
- [ ] Remove the app from the recent apps right after tapping Save. The change is there after
  the next unlock.

- [ ] Export made-up entries from a browser as CSV and import them with **… → Database → Import…**, once from the phone's
  storage and once from a cloud app. The summary is right, and a second import has nothing to add.
- [ ] **… → Database → Export as CSV…** to the phone's storage and to a cloud app. The file opens in a spreadsheet. Delete it.
- [ ] Make a disposable database with **Create a new key file**, the key file once on the phone's storage and once in
  a cloud app. Restart the phone: the database opens without choosing the key file again. It also opens on a
  computer with a copy of that file, and not without it.
- [ ] Restart the phone, unlock with **Remember this key file** off, and change the master password. It works, and after
  locking the key file has to be chosen again.
- [ ] On a tablet or an unfolded foldable, turn the device while the window for a new key file or an export is open. The file
  is written and the app says so.
- [ ] Before Android 13 only: allow screenshots, open the password generator and go to the recent apps. The picture shows no password.
- [ ] Change the master key of a disposable database to a new key file. Cancel the file window once: nothing changed.
- [ ] Copy a disposable database, change one entry in each, and use **… → Database → Merge another file…**. Both changes are there.
- [ ] **… → Password generator**: copy a password and paste it in another app. It is gone after the set time.
- [ ] Add an entry to the favorites with its star, sort by the last change, and lock. Both are there after the unlock.
- [ ] **… → Password health** names the entries that you expect.

## Passkeys and filling

- [ ] On the phone, create a passkey for a test account on `webauthn.io` in Chrome, choose
  KeePassZero, and sign in with it. Repeat in Firefox.
- [ ] On a computer without that passkey, choose "Use a phone or tablet" when creating one.
  Scan the code with **Scan QR code** in KeePassZero. Android asks where to keep the passkey,
  the site accepts it, and signing in the same way works.
- [ ] The same code with the wrong things off: Bluetooth, then KeePassZero as a provider.
  The scanner names the cause and opens the right page.
- [ ] Edit an entry: scan a code, change it, save, remove it. Remove a disposable passkey. The
  phone no longer offers it, and the entry's history still has it.
- [ ] With filling turned on and Chrome's own setting still off, **Settings → Autofill** shows **Filling in
  Chrome** as off, set apart from the other lines. Tap it: Chrome's page opens. Choose **Autofill using another
  service**, restart Chrome if it asks, and come back: the line says **On**, and KeePassZero is offered at a
  login form in Chrome. With filling by KeePassZero turned off, the line is gone. Repeat with Chrome Beta if
  you use it, and once with KeePassZero Offline.
- [ ] Fill a user name, password and one-time code in a browser and in an app, with the
  database locked and unlocked. Save a new login from a browser.
- [ ] In an app without a linked entry, choose **Search in KeePassZero**, tick the box, pick an entry. Next time it is
  offered at once.

## Locking and screen

- [ ] Turn on quick unlock under **… → Database**. Unlock with a finger, after a restart too. Add another finger to
  the phone: the app asks for the password again.
- [ ] Switch the screen off and on: the database is locked. A copied password is gone from the
  clipboard after 30 seconds, also when the app is in the background.
- [ ] Change a password in the entry form, leave for another app until the database locks, come back and unlock.
  The app asks whether to save the edit; the file has it only after a yes.
- [ ] TalkBack reads every button, and says the title of an entry without its letter tile. Largest text, dark theme and rotation keep everything usable.
