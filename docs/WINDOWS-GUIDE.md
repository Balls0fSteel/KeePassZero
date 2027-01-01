# VaultBadger for Windows • user guide

VaultBadger opens, edits and saves KeePass databases (KDBX). It has no account and does not
connect to the internet, except to look for updates if you allow that. Until you have checked your own routine, practise on a copy
of a database and keep an independent backup of the real one. Developers: see
[WINDOWS.md](WINDOWS.md).

## Three ways to get it

The [current beta](BETA.md) offers the setup program and portable app.
The Microsoft Store column describes the planned edition for the stable release.

| | Setup program (GitHub) | Portable (GitHub) | Microsoft Store |
|---|---|---|---|
| Get it | `vaultbadger-setup-<version>-<arch>.exe` | One `.exe` per kind of PC | The Store app |
| Browser support | Yes | Yes (needs `vaultbadger-proxy-<version>-<arch>.exe` in the same folder) | No: the setting is greyed out and says so |
| Updates | [Offered by the app](#updates) | You download a new file; the app never checks | Through the Store |
| First start | SmartScreen warns about the setup, because it is not code-signed | SmartScreen warns, for the same reason | No warning |
| Settings, backups, Windows Hello | Kept for your Windows user | The same ones as the setup program's copy | Kept inside the app's package and **removed if you uninstall it** |
| Your databases | Anywhere you put them | Anywhere you put them | Anywhere you put them; never inside the package and untouched by uninstalling |

Take the x64 file for most PCs and the arm64 file for PCs with an ARM processor, such as Snapdragon. If in doubt, take the setup program.

**The setup program** installs VaultBadger for you alone, without an administrator, or for everyone who uses the PC. To remove it, use Windows
Settings > Apps. Your databases, the backups and unsaved changes stay; a box removes the settings too.

You can use the Store version beside the others. It keeps its own settings and its own Windows Hello setup, and both
can open and save the same database safely. The Store version shows a short guide the first
time it starts; Menu > **About the Store version…** shows it again.

### Updates

This is about the version from the setup program. The first time it starts, it asks whether it may look for a new version once a day. You can change the
answer in **Settings**, and look at any time with Menu > **Check for updates…**. It asks the VaultBadger website for a list of versions. Nothing about
you or your databases is sent.

When there is a new version, VaultBadger asks before it downloads it and again before it installs it. All its windows then close: databases are
locked, and an open form is kept as a draft that **Recover…** offers. After a few seconds VaultBadger starts again and says that it was updated. If it was installed for
all users, Windows asks for an administrator. The app installs only a setup file that is named in a list signed by the project. A setup file you
download yourself is not checked this way: compare it with `SHA256SUMS`.

**Check a download.** Each release has a `SHA256SUMS` file. In PowerShell, in the
download folder, run `Get-FileHash .\vaultbadger-windows-<version>-x64.exe -Algorithm SHA256`
and compare the long number with the line for that file. If it differs, delete the file and
download it again. SmartScreen may warn about unsigned files. A matching checksum
alone cannot verify the publisher. If you are unsure where the file came from,
do not run it. The release also has `LICENSE.md` and
`THIRD-PARTY-NOTICES.md`.

## The window

Until you choose a database the window offers **Open database…**, **New database…** and the
recent ones. An open database has three parts: lists, groups and tags on the left, the entries in
the middle, and the chosen entry on the right. The bar above has **New entry**, the search box,
undo and redo, the lock, and the **…** button (or F10, or Alt) for the menu, which this guide calls
**Menu**. The **…** beside an entry's star, or a right click on the entry, opens the menu of that
entry; the **…** under the groups, or a right click on one, that of the group. Colours follow the
light or dark mode of Windows, and its contrast themes. Moved to a display with another scale,
the window follows it.

## Open and unlock

Use **Open with** on a local `.kdbx` file in Explorer or choose the portable
executable as its handler. After authentication, recent databases return to
the saved group and entry. Clearing the recent list clears those positions.
To reopen the files themselves at launch, choose **At start** in Settings.

1. Choose **Open database…** (Ctrl+O) and select a KDBX file, or pick one under
   **Recent** (a click, or Enter).
2. Type the master password under **Master password**. If the database needs a key file,
   choose **Add a key file…**. A blank password with a key file means key-file-only access.
3. Choose **Unlock**, or press Enter in the password box. **Cancel** stops waiting.
   The eye shows what you typed, for 30 seconds at most. **Another database** goes back.

If a database asks for unusually much memory or work to unlock, VaultBadger asks before it goes on.
Choose **Yes** only if you know the file. The answer holds until you quit the program.

Keep a safe copy of any key file somewhere else: without it the database cannot be opened.
**Clear list** (also in Menu) empties the recent list. The list shows where
your databases are stored, so you can switch it off in Settings.

**Several windows.** Menu > **New window** (Ctrl+Shift+N) opens another window. Each window
holds one database and has its own lock, edits and idle timer. **Open database…** while one is
open uses a new window too. Opening a database that
another window already has brings that window forward. Starting VaultBadger again, or opening a
database from Explorer, uses the program that runs already. Closing the last window ends the
program, unless you let it keep running (below). Locking the Windows session, disconnecting or suspending locks every window.

**Beside the clock.** Turn on **Keep running beside the clock when the window is closed** in Settings, and
closing the last window only hides it. The icon beside the clock (Windows may put it behind the
small arrow there) shows whether a database is unlocked; it is grey while all are locked. Click it to open the window. A right
click has **Lock all databases** and **Quit VaultBadger**. The database stays as it was: it locks after the
usual time without input, and until then the browser can go on filling. If you were in the middle of an
edit, it is kept as a draft and the database is locked.

**Start with Windows** shows only the icon after you sign in. Nothing is unlocked or asked until you open
the window. If Settings says that Windows has turned it off, turn it on in Windows Settings > Apps > Startup.

## Browse, search and copy

Choose a line on the left. **All entries** shows everything, and **Favorites**, **One-time
codes**, **Passkeys** and **Expired or expiring** (within 30 days) pick the entries that fit. Your
groups follow (a group shows its own entries, not those of its subgroups), then your tags. The number
beside each line counts its entries. The arrow before a group (or the **Left** and **Right** keys) hides and shows
the groups in it. VaultBadger remembers that until the window closes; a database with more than 20 groups starts with only the first
level. The button with
the two arrows above the entries sorts them by title, username, website or last change, and **Reverse order** turns it
around. The same menu switches between **List** and **Table**; click a heading of the table to sort by it, and again
to turn it around. In a narrow window the table shows as the list, and the status line says so when you choose it. These choices are remembered. Type in the search box (Ctrl+F) to find entries by title, user name,
website, tags, custom field names and the values of unprotected fields; a setting adds passwords and
other protected fields. A search covers the whole
database except the recycle bin, whatever line is chosen; to search the recycle bin, choose it first.
The Down arrow or Enter goes on to the entries. Clear the text, or press Escape, to go back to the chosen line. On the right is what the selected
entry holds: its group and title, then username, password, one-time code, website, notes, custom
fields, files, expiry date, tags, and when it was changed and created. Signs at the end of a line
copy, show, open or save it.

- The eye beside a password (Ctrl+Shift+R) shows and hides it. So it does for a protected custom
  field; for the keys, choose its line first. Digits and symbols of a shown password have their own
  colours. A shown value is hidden again after 30
  seconds, when you choose another entry, and when the window locks or is minimized.
- The copy sign copies the value of its line, all of it even if it takes several
  lines. A double-click, Enter or Ctrl+C in that list does the same.
- **Open website** (Ctrl+Shift+U, or the sign beside the address) opens it in your browser. It works for addresses that
  start with `http://` or `https://`, and for ones without either, such as `example.com`, which open
  with `https://`. **Copy website** (Ctrl+U) copies it.
- **Copy username** (Ctrl+B), **Copy password** (Ctrl+C) and **Copy one-time code** (Ctrl+T) put the
  value on the clipboard. The clipboard is cleared after the time in Settings (30 seconds by default) if
  VaultBadger still owns it. VaultBadger asks Windows to keep the copy out of the clipboard
  history and cloud sync, but other clipboard tools may still capture it.
- An entry with a one-time code shows the code and the seconds left. For a saved passkey,
  choose **Set up browser sign-in with a saved passkey…** from the entry's code menu.
  [Browser support](#browser-support-not-in-the-store-edition) lets you sign in on this PC.
- In the main menu choose **Read QR code…**, then **Choose QR image…** or **Paste screenshot**.
  Windows+Shift+S copies a selection. Include one QR code and its white border. For an
  authenticator setup, confirm with **OK** and choose where the code goes. Delete setup
  screenshots and clear any clipboard history when you finish. They contain the setup key.
- A passkey QR connects a nearby phone while the browser is waiting. For sign-in on this PC,
  choose **Open Browser integration…** and follow the steps below. To continue on a phone,
  choose **Show QR code for phone** only for a request you started on this computer.
  With Bluetooth on, scan with VaultBadger on your phone. The picture closes after 90 seconds.
  If the browser stopped waiting, start again there. Never scan a code someone sent you.
- **One-time code, passkey or QR image…**, in the entry's menu, adds a one-time code. Paste the setup link or type the key the website shows
  (often under "Can't scan the code?"), then pick the entry it belongs to or a new one.
  If the entry already has a code or a passkey, a menu lists the available actions,
  including browser setup for saved passkeys in the desktop editions. Before removing
  a code or passkey, make sure that you can still sign in to the website.
- **Lock** (Ctrl+L) locks the window. It also locks when it is minimized (a
  setting), when the Windows session locks, disconnects or suspends, and after minutes
  without input (a setting).

Escape goes one step back: it closes a dialog, cancels an edit, or clears the search. It does not lock.

Unlock again to see changes made elsewhere.

## Entries, groups and more

**New entry** (Ctrl+N) and **Edit** (Ctrl+E) open the editor: **Title**, **Username**,
**New password** (or **Password**), **Website**, **Notes**, **Tags**, **Expires**, **Custom fields**. Leave the password
box blank to keep the current password. The eye shows what you type, and a line below rates it. **Save**
(Ctrl+S) saves; **Cancel** (or Escape) leaves the form,
and asks first when something was changed. If something cannot be saved, the form stays
open and the line at the bottom says why.

- **The sign beside the title** is the entry's icon. Choose it to pick another: the 69 standard ones of
  KeePass, and the pictures already kept in the database.
- **Generate…** (Ctrl+G) opens **Generate password**. **Characters** has a length (1 to
  1024; the slider covers the usual ones), Lowercase a-z, Uppercase A-Z, Digits 0-9, Symbols and Leave out look-alike
  characters. **Passphrase** has a word count (1 to 64), a separator, Capitalize words and
  Add a digit. A fresh candidate and its strength show at once; **Generate again** makes
  another and **Use** puts it in the password box (save the entry to keep it).
  Menu > **Password generator…** (Ctrl+G outside the editor) opens it by itself, also while no database is
  open; there **Copy** puts the password on the clipboard, which is cleared as after any copy.
- **Tags** are separated by commas or semicolons. **Custom fields** have **Add…**,
  **Edit…**, **Remove** and **Protect on/off**. A protected value shows as "protected" and
  can only be replaced: leave a replacement blank to keep it. One-time-code and passkey
  fields are not listed, so an edit cannot break them.
- **Expires**: turn it on and set the date and time, for example for a card or a password that
  must be changed. Turn it off to remove the date. An expired entry still works; it is only marked.
- **Undo** (Ctrl+Z) and **Redo** (Ctrl+Y), in the bar above, take back your last saved changes, one
  at a time, until the database locks. Each saves at once. If another program or device
  changed the file, nothing is undone, and what came before can no longer be undone.
- **Files** are lines of the entry. In its menu are **Add a file…** (up to 16 MiB), **Save file
  as…** (a copy written to a folder of your choice, also the sign on the line; the app warns first
  that the copy is not encrypted) and **Remove file…** (asks first). They save at once. With several
  files, choose the line first.
- **Earlier versions…** lists an entry's earlier versions, newest first. **Compare with the current
  entry** lists which fields changed without showing values. **Show or copy its password** shows the
  password that version had, hidden until you choose **Show password**. **Restore this version** and
  **Delete this version** ask first and save at once.
- **New group** is under the groups; **Rename…** (F2) and **Delete** (Del) are in the group's menu.
  **Move to…** and **Delete** (Del) are in the entry's menu. You can also drag an entry or a group onto another group:
  a frame shows where it would go, a closed group opens when you wait on it, and **Esc** gives up. Deleting sends items
  to the recycle bin, where they stay recoverable: choose the entry there and **Restore…**, then the group it
  should go to. Deleting something already in the
  recycle bin (or anything when the recycle bin is off) removes it for good and asks first;
  the default answer is Cancel.
- **Several entries at once.** Ctrl+click adds an entry to the choice or takes it out, Shift+click and Shift
  with the arrow keys choose a range, and Ctrl+A chooses the whole list. By keyboard, Ctrl with the
  arrows moves without choosing and Ctrl+Space chooses. The right side then shows how many are chosen, with **Move to…**,
  **Add tag…**, **Remove tag…**, **Add to favorites** and **Delete** for all of them; a right click on one of them has the same.
  Each is one save, and one **Undo** takes it back. Deleting for good asks once and names the number. In the recycle bin there are **Restore…** and
  **Delete**. A click or an arrow key goes back to one entry. Copying, showing and editing need one entry.
- **Drag** an entry, or all chosen ones, onto a group to move them, or onto the recycle bin to delete them. Escape
  stops a drag.
- **Duplicate** in the entry's menu makes a copy of the selected entry beside it, without its history, and
  selects the copy. The star puts the entry in the **Favorites** list, under **All
  entries**; the star again takes it out. A favorite is an entry with the tag `Favorite`,
  so other KeePass apps show it as a tag. Both save at once.
- A new entry starts with the **default user name** of **Database settings…**, if there is one.
- Menu > **Master key and database settings…** has **Change master key…**, **Database settings…**, **Empty the
  recycle bin…**, **Move the selected group…**, and the three commands of the
  [next section](#password-health-import-and-export).

**New database…** (Ctrl+Shift+D) asks for a new `.kdbx` file
name, a database name, the master password twice, and a key file: **None**, **Use an
existing key file** or **Create a new key file**. The file must not exist; nothing is ever
overwritten. The eye shows what you typed; a shown master password cannot be copied out of the box. New databases use KDBX 4.1 with Argon2id. Keep a new key file safe: nobody,
including VaultBadger, can open the database without the master key. With a key file and no
password, the app asks first: anyone who gets both files can open the database.

**Database settings…** edits the name, description, default user name, whether deleted
entries go to the recycle bin, the history limits, the key derivation function (Argon2id,
Argon2d or AES-KDF and its numbers) and the cipher (AES-256, ChaCha20 or Twofish). Higher
key-derivation numbers slow every unlock, for you and for an attacker. Change the numbers
when you change the function. **Change master key…** starts with the key file you unlocked with, and
asks before the database goes on without it. After Windows Hello the app cannot tell whether there
is a key file: choose it there if the database uses one. The change saves at once; the previous version
stays in the backups and still opens with the old key.

Opening a KDBX 3.1 file works. The first change asks before upgrading it to 4.1, and
declining leaves the file untouched. Keep a copy in the old format if another app needs it.

## Password health, import and export

These are in Menu. They are off while the database is
locked, being saved or edited, and in a recovered copy.

**Password health…** lists, in groups: reused passwords (entries with the same set number share one), weak
passwords with the reason, passwords that have expired or expire within 30 days, and entries that
are not checked. **Go to entry** (Enter, or a double-click) shows the entry. **Don't check this
password** leaves an entry out, for example a PIN that has to be short, and **Check this password
again** takes it back. That choice is saved in the database, so other KeePass apps can respect
it. The check runs on this PC and nothing is sent.

**Import…** reads an export of a browser or another password manager: a CSV file, Bitwarden JSON
or 1Password 1PUX, up to 64 MiB. A summary comes first: how many entries there are, how many are
already here and are skipped, and what does not come along. **Import** puts the new ones in a new
group, "Imported", with the folders of the file below it, and saves at once. The exported file
is not encrypted, so delete it afterwards.

**Export as CSV…** writes all entries outside the recycle bin to a new file, for a move to
another program. The file is **not encrypted**: anyone who gets it can read all your passwords.
Custom fields, attachments, passkeys and the history are not in it. An existing file is never
replaced. Delete the export when you are done.

## Saving, merging and Recover

Every save is checked before it replaces your file. VaultBadger encrypts the database,
checks the result, keeps the previous version as a backup (ten per database, or as many as you set), replaces the
file and reads it back. "Saved" means the local write succeeded; wait for your sync provider
(for example OneDrive) to finish before switching devices.

**If the file changed meanwhile.** After unlocking, VaultBadger watches the open file and
the sync copies beside it. If another device or program changed it, VaultBadger merges: the
newest version of each entry wins, independent changes combine, and nothing is thrown away
silently. The status line says what happened:

- **Updated from disk**: the incoming file already held your changes; nothing was written.
- **Merged changes from disk**: the incoming file lacked some of your data; the incoming
  version was backed up and the combined database saved and verified.
- **Merged. Another version won. Your edit is in Recover → pending.**: your latest edit
  lost to a newer one. It is kept as an encrypted draft.

Files your sync provider names as conflicts (for example `Vault (conflicted copy 2026).kdbx`
or `Vault-LAPTOP.kdbx` next to `Vault.kdbx`) are merged in too. For any other copy, use
Menu > **Merge a copy…** and pick the other file. Copies are never moved or deleted; keep them until
you have checked the result.

A save puts a new, checked file in the place of the old one. Another hard link to the old file
therefore keeps the old content; use a symbolic link or a shortcut instead.

**Recover…** (on the first page, and under a locked database when edits wait there) opens the backup folder. It shows three kinds of encrypted
`.bak` files: **checkpoints** (the last version seen of each database), previous versions
(`kpz-backup`, as many as the settings say) and **pending** edits (kept from a conflict, a failed
save, or an unfinished edit when you locked or closed). The button shows how many pending
files there are. Choose one and unlock it with the password and key file it had at the
time. You can browse it, read-only, and choose **Save recovered copy…** to write a new
`.kdbx` under a new name in a local folder. Then open that copy and compare it with your
current database before you merge anything by hand. Exporting leaves the backup in place.
Locking or closing keeps an unfinished edit as a pending draft, but a crash before that
can lose it. If the status says **Draft may be lost**, check the last saved file and
**Recover…**.

## Windows Hello

If Windows Hello is set up for your Windows user, the first password unlock of a database
asks for one Hello gesture. After that the unlock screen offers **Unlock with Windows
Hello** (Enter with an empty password box does the same). The stored unlock material is
encrypted for your Windows user and your Hello key, stays on this PC and expires after 7
days. If Hello is cancelled or fails, you are asked for the password. **Forget Windows
Hello** deletes it for that database. It is also deleted when you change the master key or
switch Hello off in Settings. It is not used for databases opened from Recover. Each
edition (portable or Store) has its own Hello setup.

## Browser support (not in the Store edition)

The portable and installed desktop editions support browser extensions.
**Browser support** is off by default.

### VaultBadger extension for Brave, Chrome and Firefox

Follow the [preview setup guide](EXTENSION.md) with the matching desktop build.
Register the connection under **VaultBadger extension**, install it from Firefox Add-ons
or the Chrome Web Store in the registered profile, then choose **Pair database**. For passkeys turn on
**Use passkeys on this site**, allow access and reload. Enable only one passkey
extension for a given site. The published Beta 7 build supports the option below.

### Optional KeePassXC-Browser setup

1. Portable app only: keep `vaultbadger-proxy-<version>-<arch>.exe` in the same folder. The setup program has already
   installed it.
2. Turn on Browser support in Menu > **Settings…**.
3. Choose Menu > **Browser integration and passkeys…**. Under **Other extension** choose
   **Set up** for KeePassXC-Browser, then **Register** beside your browser.
   **Brave and Chromium** share a connection on Windows. If you registered only Brave in Beta 7,
   register this shared connection once. VaultBadger asks before replacing another program's
   registration, including KeePassXC's. **Remove** removes only VaultBadger's registration.
   Choose **Repair** if you moved the app.
4. Install **KeePassXC-Browser** separately. **Open store** opens the listing in your default browser.
   Make sure you install it in the profile you use. Choose the [Chrome Web Store](https://chromewebstore.google.com/detail/oboonakemofpalcgghocfoadofidjkkk)
   for Chrome, Chromium, Brave or Vivaldi, [Microsoft Edge Add-ons](https://microsoftedge.microsoft.com/addons/detail/keepassxcbrowser/pdffhmdngciaglkoonimfcmckehcpafo)
   for Edge or [Firefox Add-ons](https://addons.mozilla.org/firefox/addon/keepassxc-browser/) for Firefox.
   Restart the browser.
5. Close Browser integration, unlock the database and press **Connect** in the extension.
   Check the key fingerprint and choose **Pair** in VaultBadger. The default is **Deny**.
   Reopen Browser integration to check whether VaultBadger has answered a request on any
   active connection. The list below shows the pairings saved in this database and lets you revoke them.
6. When a site has a login, VaultBadger asks before it hands it over: **Allow once**, **Allow
   until locked** or **Deny**. Until locked means this browser, this site and the entries that
   match now. Saving a login asks every time. Nothing is allowed by default, and the question is refused if you do nothing for two minutes or the
   window locks.

Browsers talk to the unlocked window you used last; a locked window never answers.

### Sign in with a saved passkey

1. Enable passkeys on this site in VaultBadger and reload, or in KeePassXC-Browser
   settings choose **General → Passkeys → Enable passkeys**.
2. On the website, start passkey sign-in. If the browser already shows a phone QR,
   close it and start again. You can leave your phone out of this.
3. Check the website and browser shown in VaultBadger. Select the account,
   enter the database master password when required and click **Sign in**.
   If you use a key file, keep it available. After a Hello unlock, reopen with
   the password and key file so VaultBadger knows which file to use.

Each sign-in needs your approval. **Deny** cancels it. When **Enable passkeys fallback**
is on in KeePassXC-Browser, the browser may then offer another method. The same happens
if there is no matching passkey. A database without a master password
can answer only requests that allow you to skip user verification.

### Create a passkey on this computer

Use the installed or portable app and a writable KDBX 4 database.
Pair your extension and enable passkeys as above. No phone is needed.

1. Sign in to the website. In its security settings, choose **Add passkey**.
2. Check the website, browser and account in VaultBadger. Under **Save to**,
   keep the suggested login, pick another login for this site or choose a
   new entry in **Browser Passwords**. If there are no eligible logins,
   VaultBadger offers a new entry. Existing passwords and passkeys stay intact.
3. Enter the database master password when required and choose **Create passkey**.
   Keep your key file or hardware key available if you use one. Wait for the
   website to confirm, then try signing in with the saved passkey.

If the browser closes during the save, check the site's passkey list before
removing a local key. Keep another way to sign in until you have tested it.

## Hardware keys

VaultBadger supports a YubiKey in challenge-response mode (HMAC-SHA1, slot 1 or 2), the
same setup KeePassXC uses. The key is a second part of the master key: with it the database
cannot be opened without the key plugged in, and nobody, including VaultBadger, can open a
database whose key and other secrets are lost.

- **Unlock.** Turn on **Use a hardware key** on the unlock screen (it is off by default and the
  app does not look at USB devices until then). Pick the key and the slot (slot 2 is
  the usual one) and use the refresh button after plugging in. Type the password if the database has
  one, press Unlock and touch the key if it blinks. **Cancel key wait** ends the wait. The
  slot is remembered for that database (a path and a slot number only, and only while
  **Remember recent database files** is on). Windows Hello is not used with a hardware key.
- **New database.** Turn on **Also protect it with a hardware key**. The password and key file are
  then optional, and you confirm that losing the key loses the database.
- **Change master key.** Add a key, keep it, replace it or remove it. Removing it needs a
  password or key file to remain.
- **Saving** asks for a touch each time (the status line says so) and does not freeze the
  window. If the key is unplugged the save fails, says why and keeps your edits; plug it in and
  save again. **Locking never waits for a touch:** unsaved edits are kept in an encrypted
  recovery copy that needs the same password and key.
- Exactly one YubiKey should be attached for new databases and key changes.

## Settings

Menu > **Settings…** (Ctrl+,) applies to every open window at once:

- **Lock after this long without input** (1 to 720 minutes), and **Never lock because of
  inactivity** (not recommended).
- **Lock when the window is minimized**.
- **Clear a copied value after** 5 to 600 seconds.
- **Backups to keep**: 1 to 100 earlier versions per database. They cannot be turned off.
- **Search also looks in hidden fields**: finds text in passwords and other protected fields. The list
  never shows what was found there.
- **Remember recent database files**. Turning it off clears the list.
- **Keep running beside the clock when the window is closed**, and **Start with Windows** (not in the
  Store edition). The second needs the first and turns it on.
- **Browser support** (not in the Store edition).
- **Unlock with Windows Hello after a password unlock**.
- **At start**: show the recent files, or reopen the databases that were open (each one locked).
  It needs **Remember recent database files**.

Settings hold numbers, switches and database locations only: never a password, key file
name or entry. Locking when the Windows session locks, disconnects or suspends is always on.

## Backups

Backups are encrypted copies, made by the app, and use the master key that was current when
they were made. Set up your own independent backup of the database as well. The Store
edition keeps backups and drafts inside the app, so use **Recover…** to export what you
need **before** you uninstall it.
