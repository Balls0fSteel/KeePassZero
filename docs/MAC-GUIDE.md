# KeePassZero for Mac • testing and recovery

This is a development build. Start with a synthetic database and keep an
independent backup before trying a separate copy of personal data.

## Open, edit and lock

Use Command-O to select a KDBX file, or in Finder right-click a `.kdbx` file
and choose **Open With → KeePassZero**. To use KeePassZero for every double-click,
select a database in Finder, press Command-I, choose KeePassZero under
**Open with**, then click **Change All…** and confirm. Repeat with another
app to switch back.

Provide the password and any required key
file. Keep a safe copy of that key file separately. Use Command-F to find an
entry: the search field is on top of the list, Down or Return moves into the list and
Escape clears the search. Use Command-G and Shift-Command-G to move through matches, Command-C to copy
its password and Command-L to lock the tab. Shift-Command-L locks all tabs.

After you unlock, the app returns to your group or smart list, expanded
folders and selected entry. The Mac remembers these locally for recent
databases. Removing a recent database clears its saved position. With recents
off, the position lasts only for the open tab. Searches, tag filters and
revealed passwords are cleared on lock.

The list shows each entry with its title and user name; the button beside the search
field sorts it. Choose **View → Table with Details on the Right** for a table with
columns instead, or **Table with Details Below** to show the selected entry under it.
The table then gets the full width. The same choice is
in the **Database Options** menu in the toolbar. It applies to every database, and
the app remembers where you drag the divider.

Double-click an entry or select it and press Return or Command-E. Its editor
opens in a separate window. Open another entry to edit both side by side.
Opening the same entry again brings its existing window forward.

The buttons beside a value copy it, show a hidden one or open the website. An address
opens also when it is only `example.com`. The star, **Edit** and the **More** menu are at the
top of the entry page.

The entry page lists attached files with their sizes. The button beside a file saves a copy, which is **not encrypted**:
delete it when you no longer need it. When several files of an entry have the same name, only the first can be saved. The page also says when the entry expires or has expired, and when it was
changed and created. The icon you choose in the editor shows here and in the list.

Control-click an entry for **Add to Favorites**, **Duplicate**, **Move to…** and **Delete**. In the recycle bin
**Restore…** asks for the group the entry goes back to. Favorites have a
list of their own in the sidebar. A favorite is an entry with the tag `Favorite`, so other KeePass apps show it
as a tag. Control-click a group to rename, move or delete it.

**Save** or Command-Return applies that draft to the database. Command-S also
writes the database to disk. Closing a changed editor window with Command-W, **Cancel** or Escape lets you
save, discard or go back. When the database locks by itself, unfinished edits go into
an encrypted recovery copy and are offered after the next unlock; the database file stays as it was. If a newer version prevents saving, copy any edits
you need before cancelling and reopening the entry.

Settings → General → Saving has **Save changes automatically** and **Backups to keep**
(the number of previous versions kept: None, 3, 5, 10, 20 or 50). Settings → Security
holds the locking choices (lock after inactivity, when the Mac sleeps, when the screen
locks, when another user logs in), how long a copied password stays on the clipboard, how
long Touch ID quick unlock works before the password is needed again, and the privacy
choices (search protected fields, hide windows from screenshots and screen sharing).
Turn Touch ID on for a database in the File menu with **Use Touch ID for This Database**;
if already unlocked with your password, it can start immediately. Otherwise
unlock once with your password. The active tab offers Touch ID once per lock.
The default password interval is seven days. A hardware key still requires a touch.
The first edit of an older 3.1 file may request a format upgrade. Keep a copy
in its original format for older clients. A master-key change applies to new
saves. Existing backups still require the credentials in use when they were made.
If the file cannot be saved after the change, the window says so: until a save works, the file
opens with the old key.

**Create…** beside **Key file** makes a new random key file, for a new database and in **Change Master Key…**. It is
always a new file. **Without it the database cannot be opened**, also not with the password. Keep a copy apart
from the database.

**Change Master Key…** starts with the key file in use, so a new password alone does not drop it. The app asks before
the database goes on without its key file, or without a password.

## Check your passwords

**Database → Password Health…** lists passwords that several entries share, weak ones, and entries that have
expired or expire within 30 days. Click an entry to show it. **Don't Check This Password** in its menu leaves an
entry out, for example a PIN that has to be short; other KeePass apps respect that choice, and you can
take it back. The check runs on your Mac and nothing is sent.

## Move from another app

1. In the other app, export your passwords without encryption, as CSV, Bitwarden JSON or 1Password 1PUX. Browsers and
   Apple Passwords write CSV.
2. Choose **Database → Import…** and then the file. A summary shows what is in it before anything changes. Entries you
   already have are skipped.
3. **Import** adds the rest in a new group named "Imported", with the file's folders. Undo takes it out again.
4. Delete the exported file and empty the trash. Anyone can read it.

Passkeys, attached files and old passwords do not come along; the summary counts them.

**Database → Export as CSV…** writes titles, user names, passwords, addresses, notes and one-time codes
for another app. **That file is not encrypted.** Custom fields, attachments, passkeys and history are not in it, so it is no
backup: copy the `.kdbx` file for that.

## Sync through Finder

Open the file in your provider's Finder folder. For offline use, keep a local
download. Wait for the provider to report that it has finished syncing before
switching devices. A successful local save only confirms the local write.
When the provider reports a conflict, preserve all copies before editing again.

**Database → Merge Another File…** brings a second copy, such as a conflict copy, into the open database. It must be a
copy of the same database with the same master key. The newer version of each entry wins and older ones go to its history.
What was deleted in the copy is deleted here. Undo cannot take a merge back, so check the message above the list. The result is saved like
any other change, with a backup of the file before it, and the copy itself stays as it was.
If the database locks before the merge is done, nothing of the copy is added; a message says so after the next unlock.

## Recover a version

1. Stop editing on other devices. Copy the current database and all conflict
   files to a separate safe folder. Leave the originals in place.
2. Open Settings → General → Saving → **Recover a Backup…**. This works even if the
   original cannot be opened. Look for the date, size and short identifier.
   Copies saved during a failed lock are labelled **Unsaved changes**.
   Shared extension backups are marked **AutoFill**.
3. Choose **Save Copy…** and select an empty writable folder. This creates a
   separate encrypted KDBX file. If the destination already exists, use a different
   folder. Exporting leaves the stored backup and original untouched.
4. Open the exported copy with the credentials used at the time. Check entries,
   history, attachments and one-time codes in another compatible application.
   If a version is missing, check other backups and the provider's version history.
5. For changes kept at lock, reopen the original and choose **Merge Them In**
   when offered. Check the result before resuming synchronization. Keep independent
   copies until every device agrees. Never discard changes to dismiss an error.

A successful export checks the encrypted bytes. Only reopening can establish that
the credentials work and that the file contains the edits you intended. Local
backups live in app containers. Keep an independent copy before removing the app.

## AutoFill

A team-signed build is required. Run the app, enable KeePassZero in System
Settings → General → AutoFill & Passwords, then open the database once in the
app to grant access. Keep the file available locally. Pre-unlock suggestions are
optional and share site and account information with macOS. Turn off **Suggest logins
before unlocking** in Settings → General if you prefer to search
after unlocking.

**Create a passkey with AutoFill.** Use a writable KDBX 4 database. Choose
**Add passkey** in the website's security settings and select KeePassZero in
AutoFill. Check the site, user name and database. Choose an existing login
under **Save in** if offered, or pick a group for the new entry. Choose
**Save Passkey** and wait for confirmation on the website. You can also
[create one through the paired browser extension](#create-a-passkey-through-the-browser-extension).

**Sign in with a saved passkey.** On the website, start passkey sign-in and choose
KeePassZero in AutoFill. Choose the account you want. You can do this entirely on
the Mac. If you see **Use your phone or tablet**, close that prompt and try again.
**How to Sign In…** under the passkey in the entry opens a guide and a shortcut
to AutoFill settings. For browsers using KeePassXC-Browser, see
[Browser extensions](#browser-extensions-keepassxc-browser).

KeePassZero lists only the saved passkeys a site accepts, and says so
when it accepts none of them. That happens when the passkey was removed on the site
or never registered there. Versions up to 1.0 (6) could save a new passkey that
macOS then refused, so the site never got it. Sign in another way, delete that
saved passkey entry and create a new passkey in your account settings on the site.

**Setting up one-time codes.** On the same settings page, choose KeePassZero under
**Set Up Codes In**. A site's setup link, or a QR code opened from Safari, then opens
KeePassZero. Unlock a database if none is open, pick the entry you sign in with (or
**New Entry**) and choose **Add Code**. The entry shows the code the site asks for
next. A link that is not used within ten minutes is dropped.

**Reading a screenshot.** Choose **Entry → Read QR Code…** or **Read QR Code…** in the
entry editor. The QR button also appears in **Passkeys** and **One-Time Codes**.
Choose an image or press Control-Shift-Command-4, drag around the code
including its white border, then click **Paste Screenshot**. For an authenticator QR,
check the account and choose **Add Code**, or review the current code in the editor and save.
Delete setup screenshots and clear any clipboard history when you finish. They contain the setup key.

A browser's **Use your phone or tablet** QR connects a nearby device while the browser waits.
It contains no passkey to save. For your own live request, choose **Show QR Code for Phone**
and scan it with KeePassZero on the phone with Bluetooth on. The picture closes after
90 seconds. If the browser stopped waiting, start again there. Never scan a code someone
sent you. Reading the image leaves your database unchanged.

**Changing or removing codes and passkeys.** Edit the entry. Under **One-Time Code**, paste
the setup key or link, change the settings or choose **Remove One-Time Code**. Under
**Passkey**, choose **Remove Passkey**. First make sure that you can sign in another way: the
website does not know that you removed it here. The entry's history keeps the earlier version.
**Passkeys** in the sidebar lists every entry that has one.

## Browser extensions (KeePassXC-Browser)

Needs a team-signed build (the proxy and the app meet in the app group's folder) and
is off until you turn on **Allow browser extensions (KeePassXC-Browser)** in
Settings → Browser & Passkeys. Then:

1. Unlock the database. Browsers talk to the database you used last (else the first
   unlocked one); a locked app refuses them.
2. In Settings → Browser & Passkeys, under Connect a browser, press **Install…** for your browser,
   choose the folder the open
   panel suggests (its `NativeMessagingHosts` folder, or the folder that contains it)
   and press Choose. KeePassZero writes one small file there that points at its helper
   program. It replaces the same file written by KeePassXC, so use one app per browser.
   Restart the browser.
3. In the KeePassXC-Browser extension press Connect. KeePassZero asks to pair: check the
   key fingerprint, name the browser, press **Pair** (or **Refuse**).
4. When a site has a login, KeePassZero asks before it hands it over: **Allow Once**, **Allow
   Until Locked** or **Deny**. Until locked means this browser, this site and the entries that
   match now. Saving a login asks every time. Nothing is allowed by default.
5. Revoke a browser in Settings → Browser & Passkeys, under Paired browsers, with **Revoke** (the
   database is then saved like after an edit).

**Passkeys through the extension.** In KeePassXC-Browser settings, choose
**General → Passkeys → Enable passkeys**. Return to the website and start passkey
sign-in. In KeePassZero, check the website and paired browser, choose the account
and click **Sign In**. Verify your identity on the Mac if asked. Each sign-in asks
again. **Deny** cancels the request. With **Enable passkeys fallback** on, the
browser can offer other ways to sign in after a refusal or a missing match.

### Create a passkey through the browser extension

Open **Settings → Browser & Passkeys**, pair the extension and enable
passkeys as above. Unlock a writable KDBX 4 database. No phone is needed.
For [macOS AutoFill](#autofill), choose **AutoFill Settings…** in the same tab.

1. Sign in to the website and choose **Add passkey** in its security settings.
2. In KeePassZero, check the website and account. **Save to** suggests a
   matching login if there is just one with that user name. Keep it to add
   the passkey alongside your password, choose another login for the site
   or select a new entry in **Browser Passwords**.
3. Choose **Create Passkey** and verify your identity on the Mac if asked.
   KeePassZero saves immediately, even with auto-save off. Wait for the
   website to confirm, then try signing in with the passkey.

If the browser closes during the save, check the site's passkey list before
removing a local key. Keep another way to sign in until you have tested it.

## Hardware keys

KeePassZero supports a YubiKey in challenge-response mode (HMAC-SHA1, slot 1 or 2), the setup
KeePassXC uses. The key becomes part of the master key: without it nobody can open the database.
Keep a backup key with the same secret. **The checks with real keys are still open, so try it
only on a copy of your database.**

- **Unlock.** Turn on **Use a hardware key** under the key file, plug in the key and choose the slot (slot 2
  is the usual one). Type the password if the database has one, unlock, and touch the key if it blinks. For
  recent databases the Mac remembers the slot. If macOS denies access to the key, allow KeePassZero in System
  Settings → Privacy & Security → Input Monitoring.
- **New database.** Turn on the same switch. The password and key file are then optional.
- **Change Master Key…** has a **Hardware Key** section: add a key, keep it, use another key or slot, or
  remove it. Removing it needs a password or key file.
- **Every save** asks the key again. If it is not there, the save fails and your edits stay; plug it in and save
  again. **Locking never waits for a touch:** unsaved edits are kept in an encrypted recovery copy.
- Touch ID and AutoFill do not work with these databases. Open them in KeePassZero.

## Supporting KeePassZero

KeePassZero is free and nothing in it is locked. If you like it, Settings → Support offers
optional App Store purchases that only help its development and unlock nothing. The Support
pane appears only in builds that have the purchases set up. If the App Store is not
reachable it says so. A subscription adds **Restore** and, once active, **Manage
subscription**. Nothing else in the app asks for money.
