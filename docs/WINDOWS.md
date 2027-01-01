# VaultBadger for Windows

Use a disposable copy of a [synthetic test database](../tests/fixtures/MANIFEST.md).
This is an unsigned development executable. Use ARM64 on Windows on Arm and x64
on Intel or AMD machines. Each window edits one database; open more windows
for more databases ([Settings and windows](#settings-recent-files-and-windows)).
Start with the [Windows manual checklist](WINDOWS-MANUAL-TESTS.md). The Mac release process is unchanged.
For users: the [Windows guide](WINDOWS-GUIDE.md).

## Try it

1. Choose **Open database…** (Ctrl+O) and select a KDBX file.
2. Enter the master password, add a key file if required, and choose **Unlock**
   or press Enter in the password field. A blank password with a key file means
   key-file-only access. Cancel stops waiting for an unlock. A file that asks for unusually
   much memory or work is [asked about first](#boundaries).
3. Choose a group on the left. The entry list shows its own entries, without its subgroups. Use
   Ctrl+F to search the whole database. Select an entry to see its [details](#details-and-the-entry-list).
4. Use the copy signs or the entry's menu for a username (Ctrl+B), password (Ctrl+C),
   one-time code (Ctrl+T) or website (Ctrl+U). An entry with a code shows it with the seconds left. Inside a
   text box Ctrl+C copies the selected text as usual. A password
   is fetched on demand. Copied text expires after 30 seconds if still owned by
   this window (the time is a [setting](#settings-recent-files-and-windows)).
   Win+V history and cloud clipboard sync are opted out of in the same step as the copy
   (`CanIncludeInClipboardHistory` and `CanUploadToCloudClipboard` set to 0, besides
   `ExcludeClipboardContentFromMonitorProcessing`).
   Other clipboard utilities may still capture text.
5. Press Ctrl+L to lock (Escape only cancels an edit or clears the search). Minimizing, session lock or disconnect,
   suspend and five minutes without input (a setting) also trigger locking. Another file
   opens in a window of its own. Unlock again to reload changes made elsewhere.

## Settings, recent files and windows

**Menu > Settings…** (Ctrl+,) edits the settings below. They are shared by every
open window and apply at once.

| Setting | Default | Range |
|---|---|---|
| Lock after minutes without input | 5 | 1 to 720, or **never** |
| Clear a copied value after seconds | 30 | 5 to 600 |
| Lock when the window is minimized | on | |
| Backups to keep | 10 | 1 to 100 per database; cannot be off |
| Search also looks in hidden fields | off | the list never shows what was found |
| Remember recent database files | on | |
| At start | Show recent files | or **Reopen the databases that were open**; needs the line above |
| Keep running beside the clock when the window is closed | off | see [Without a window](#without-a-window) |
| Start with Windows | off | turns the line above on; not in the Store edition |
| Browser support | off | starts the browser connection; see Browser support below |
| Look for a new version once a day | off, asked at the first start | installed copies only; see [Updates](#updates) |
| Unlock with Windows Hello | on | needs Windows Hello set up; see below |

"Never lock because of inactivity" is a separate, explicit box and is not
recommended: the status line then says "Does not lock when idle". Locking when
the Windows session locks, disconnects or suspends is always on, in every window,
and is not a setting.

The settings live in `%LOCALAPPDATA%\KeePassZero\settings.json` (version 1; local
on purpose, so database paths never roam to a domain server): numbers,
switches, database paths and opaque group and entry IDs for recent files.
Removing a recent file clears its saved position. No password, search text,
key file name or entry content goes into settings. A missing
or damaged file gives the defaults and never stops the app; a damaged file is
kept as `settings.json.damaged` before the first write. A file written by a newer
version is not overwritten (the dialog says so), and keys this version does not
know are kept when it saves. Writes go to a temporary file in the same folder,
which is flushed and renamed over the old file.

**Move from the roaming folder.** Earlier builds kept the file in
`%APPDATA%\KeePassZero`. At start, if the new file is missing and the old one is a
valid settings file, it is copied the way a save writes, read back and compared,
and only then is the old file deleted. If anything fails, the old file stays in use
and no half-written new file is left. If both files exist, the new one wins and the
old one is left alone, unless it holds exactly the same settings (an earlier delete
failed, for example while a scanner held the file): then it is deleted at a later start,
so database paths do not stay in the roaming profile. The new file is created without
replacing: if two copies of the app start together and both move, the second finds the
first one's file and leaves it alone. An old file that does not parse is never copied or
deleted; the first window says once that the recent list could not be carried over. The Store edition runs the same
code: Windows redirects both folders into the package.

**At start.** The default shows the recent files list in one window. **Reopen the
databases that were open** opens one window per database that was open when the app
last closed, each locked with its unlock prompt; nothing is unlocked by itself.
Only database paths are kept for it (`open_databases` in `settings.json`, never key
files or secrets), and only while the choice is on and **Remember recent database
files** is on; a recovery copy opened from **Recover…** is never put on the list; with recent files off the choice is greyed out with the reason and
nothing is stored. A window you close yourself leaves the list, except the last one,
because closing it is the app closing. Files that are gone are skipped quietly and
dropped from the list. Nothing at start connects to a network: a path on a network
location (`\\server\share`, `\\?\UNC\`, WebDAV) is not reopened and not even looked at
(the first window says so); local paths are checked on a worker for at most two seconds,
and a drive that does not answer in time counts as missing.

**Recent files.** The unlock screen lists the last ten databases opened or
created (file name and folder). Click one, or press Enter on it, to choose
it. A file that is gone is removed with a message. Only databases are listed:
never key files, and not backups or pending copies opened through
**Recover…**. **Clear list** (also in the menu) empties it.
The list shows where your databases are stored, to anyone who can read your
profile. Switch **Remember recent database files** off in Settings to clear it and
stop recording.

**Several windows.** **Menu > New window** (Ctrl+Shift+N) opens another window in
the same process. Each has its own database, lock state, change monitor, pending
saves, drafts, clipboard copy and idle timer; locking or closing one does not
touch the others. Opening a database that another window already holds, open or
locked, brings that window forward instead (same file under any name or link;
the files are compared when asked, since a save can replace a file). Closing a
window follows the single-window rules (an edit in progress is staged as a
pending draft first, a running save finishes); closing the last window ends the
program, or hides it (see below). Session lock, disconnect and suspend lock every window. A dialog or
file picker over one window delays the other windows' queued actions (including
an idle lock) until it closes, as it did for the one window before. Shown values and copies
still go on time in every window.

**One program.** A second start of the same program file, from Explorer, the Start menu or by
hand, gives its request to the program that runs and ends (`single.rs`). A database that is open
already brings its window forward; else an empty window takes it, or a new one opens. Without a
file every hidden window comes back and the one used last is in front. A mutex named after the
logon session and the path of the file decides who is the one, so another copy in another folder
is another program, as is one that runs as administrator. The request is a `WM_COPYDATA` message
with a path or nothing. The sender checks that the receiver runs from the same file. The receiver
takes exact requests only and checks a path as it checks its own argument (a local `.kdbx` file
that exists), so nothing can be asked that a double click could not. If there is no answer within six seconds the second
start becomes a program of its own. While the first one closes for an update the second start
just ends, so that the setup finds the file free; while it quits, the second start waits for it. A window that was closed and only
waits for its save stays, locked if closing had locked it, when a second start or the icon asks for it again.

## Without a window

With **Keep running beside the clock when the window is closed** on, the program has an icon in the notification
area, and closing the last window hides it (`tray.rs`, `away.rs`). A hidden window is a window that is not
shown: idle lock, Windows lock, sleep, copy expiry, saving and the browser connection go on as ever, so
an unlocked database stays unlocked until it locks as usual, and the browser can fill from it.

- **What hides.** Only the last window; one of several closes. An untouched form is dropped. A changed form
  becomes a draft and the database locks first, as closing does. During a save the window stays until the save has
  ended, and stays for good when the save was refused. A draft that is only in memory asks as
  before. Without an icon (Explorer does not answer) nothing hides.
- **The icon** says only "VaultBadger: locked" or "unlocked", and is grey while locked. A click or Enter shows the
  windows again. Its menu has **Open VaultBadger**, **Lock all databases** and **Quit VaultBadger**. Quit
  closes every window as its X does without the setting. A window that refuses comes forward, and the program goes on.
- **Questions from the browser** appear alone, on top, and have the usual two minutes. An update is not offered
  while the window is hidden; the menu has it afterwards.
- **Start with Windows** writes `VaultBadger` under `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`: the
  quoted path and `--background` (`autostart.rs`). Such a start shows only the icon. It unlocks and asks nothing;
  with **At start: reopen** the locked databases are there when the window is shown. The registry is the truth, not
  `settings.json`. If Windows turned the entry off (Settings > Apps > Startup, or Task Manager), the
  app says so and leaves it. If the program file was moved, the next normal start corrects the
  path, but only in an entry this app wrote whose old file is gone while its drive is there. `--unregister` (the uninstaller) removes the
  entry when it names this file. In the Store edition the switch is greyed out: Windows ignores such entries of a package.

## Details and the entry list

Above the details are the group and the title. Below them is one read-only list: username,
password, one-time code, website, custom fields, notes, files, tags, a passkey, the expiry date,
and when the entry was last changed and created. The text of each line is "label: value", for
screen readers; a hidden value is never in it.
Empty fields and the fields behind one-time codes and passkeys are left out. Long values are
broken to the width of the list. Times here are in the time zone of the PC, to the minute.

- **Show password** (Ctrl+Shift+R) shows the password in the list, and **Hide password** hides
  it. With a protected custom field chosen in the list, the command is about that field; the eye of a line is about its own. One value
  shows at a time. It is hidden again after 30 seconds, when another entry is chosen, when the
  editor opens or a save starts, when the window is minimized, and on lock. The time counts on
  behind an open dialog, menu or file dialog, as it does for a copied value. References are
  followed, as they are for a copy. The list is no text box, so a shown value reaches the
  clipboard only through the copy commands and their rules.
- **Copy the chosen value** (Enter, the copy sign, Ctrl+C or a double-click in the list) copies all of the chosen value.
- **Open website** (Ctrl+Shift+U) hands the address to Windows (`ShellExecuteW`) for the default
  browser. Only an `http://` or `https://` address opens, without spaces, quotes or
  other characters that could end the argument on a command line (`details.rs`). An address without
  a scheme (`example.com`) opens as `https://`. The button is grey for anything else. **Copy website** (Ctrl+U) copies any address.

The list on the left starts with **All entries**, **Favorites**, **One-time codes**,
**Passkeys** and **Expired or expiring** (within 30 days, as in Password health). The groups
follow, then the tags. A group shows only its own entries. Entries in the recycle bin show only
when it, or a group in it, is chosen.

With text in the search box the list shows what matches in the whole database outside the recycle bin,
whatever line is chosen on the left. With the recycle bin or a group in it chosen, the search covers
the whole recycle bin instead. The status line says which. Clearing the text goes back to the chosen
line.

The sort button above the entries sorts them by title, username, website or last change (newest first) and
turns the order around. It is kept in `settings.json` (`entry_sort`, `entry_sort_reversed`).
Text sorts by the rules of the user's language, and entries without the value come last.

**Undo** (Ctrl+Z) and **Redo** (Ctrl+Y) in the bar above take back the saved changes since the
unlock, up to 50, one save at a time. Each is a verified save of its own. In the search box the
two shortcuts act on the text. The steps go away when the database locks, when a change of the
file is merged, and when the master key, key derivation or cipher changes. An undo exchanges the
whole content, so it is not merged: if the file changed on disk first, the status says
**The file changed elsewhere. Nothing was undone.**, and the changes are then merged as usual.

## Editing

Choose **New entry** (Ctrl+N) in the selected group or **Edit** (Ctrl+E).
Edit the title, username, website, password and notes (see
[Passwords and attachments](#passwords-and-attachments)). Protected non-password
fields are disabled. The masked password box accepts a replacement only.
Leave it blank to keep the current password. Tick **Expires** and set a date and time to let the
entry expire; untick it to clear the date. **Cancel** or Escape leaves the form, after a question when there are changes.
Ctrl+S saves to the open file. If a save is refused before anything is written
(for example a tag that is too long, or encryption failed), the form stays open
with the edit in it and the status line says why. A read-only file says so when you
start an edit. Writing uses KDBX 4.1 and editing a 3.1 file
requires upgrade consent. Declining leaves it untouched.

## Passwords and attachments

**Generate…** (Ctrl+G in the editor) sits beside the password box. The dialog
offers characters (length 1 to 1024; lowercase, uppercase, digits, symbols;
leave out look-alikes) or a passphrase (1 to 64 words, separator, capitalize,
add a digit). It shows a fresh candidate and updates it with every change;
**Generate again** makes another. **Use** puts the candidate in the masked
password box, so it is saved with the entry like a typed password. Cancel
changes nothing. The choices last until the window closes and are never written
to disk. The generator and the strength estimate are the core's.

Menu > **Password generator…** (Ctrl+G outside the editor) opens the same dialog by itself, also
while no database is open. **Copy** replaces **Use** and leaves the dialog open. The copy goes
through the clipboard rules of every other copy: it clears after the set time, on lock and when the
window closes. Ctrl+C in the candidate box copies the whole candidate the same way.

Under the password box a line rates what is typed (very weak to very strong,
estimated bits, the first weakness). It never shows the password. An empty
box says the current password stays.

The details pane lists the selected entry's attachments with their sizes.
**Add…** attaches any file up to 16 MiB. The name is the file's name. An
entry that already has an attachment of that name refuses the add: remove the
old one first. **Save as…** writes a copy through a temporary file and a
rename on a worker thread, after warning that the copy is not encrypted. It
refuses the open database, the key file in use and anything in the backups
folder (compared by file identity, so links and spellings do not matter), and
removes its own stale temporary files in the target folder. **Remove** asks first.
Add and remove save at once through the same verified, merging write as an
entry edit (backups, consent before upgrading a 3.1 file, lock and watch
behavior). If a merge keeps another version of the entry and the attachment
change is not in it, the change stays in **Recover…** as a pending draft.
Add and remove are off for entries in the recycle bin and while browsing a
recovered copy. Large attachments make saving slower and count toward the
512 MiB database limit. Replacing an attachment's bytes in place, protected
attachments and drag and drop remain open.

## One-time codes and passkeys

**One-time code, passkey or QR image…** opens the code setup. If the selected
entry already has a code or passkey, a menu offers the available actions first.
You can replace or remove a code, set up browser sign-in or remove a passkey. Removing asks first,
and the entry's history keeps what was removed. The setup takes the setup link of a website (`otpauth://totp/...`) or its
Base32 key, typed or pasted, and stores it in the selected entry or in a new entry named
after the link. It asks before it replaces an entry's earlier code, which stays in the history.
Counter-based codes and the export links of Google Authenticator are refused in words.
The main menu's **Read QR code…** opens the same setup directly. Choose a PNG, JPEG or BMP
or paste a screenshot. Decoding runs off the UI thread. Only an authenticator setup link
reaches the masked box. A nearby-device request offers desktop sign-in help first.
You can also show the QR code for a phone. It disappears on close, lock or after
90 seconds. The details pane counts down the selected entry's code.

An entry with a passkey offers browser setup in its code menu. The installed and
portable editions can [create a passkey](WINDOWS-GUIDE.md#create-a-passkey-on-this-computer)
and [sign in with it](WINDOWS-GUIDE.md#sign-in-with-a-saved-passkey)
through VaultBadger or KeePassXC-Browser (D50, D51, D55). The Store edition has no browser support (D25).
Editing the entry leaves the passkey as it is.

## The look

The window is plain Win32 with ordinary child controls, so screen readers, Tab and the tests work
on them; only their drawing is ours. `theme.rs` has the colours (light, dark and, with a contrast
theme, only those of Windows), the fonts, the buttons and the frames of text boxes, `draw.rs` the
shapes and text, `glyphs.rs` the signs of the entry icons, `panes.rs` the lists and the table, `scroll.rs` their thin scroll
bar, `layout.rs` and `editpage.rs` the places of the controls on the pages, `menus.rs` the menus and
`widgets.rs` what dialogs and the form are made of: cards, switches, the slider, the segments, the strength bar. A dialog gets the look from `modal::arm`. The app follows a change of
the mode while it runs. Dark menus and scroll bars need Windows 10 version 1903 or later. A debug
build takes another scale from `KPZ_TEST_DPI` (for example 144) for a look at a larger display.

## Small windows, scaling and the keyboard

The window cannot be made smaller than its controls need (764 x 600 units plus the
frame) and starts no larger than the screen. A test checks that nothing is cut off or overlaps in each state. Each window
is drawn in the scale of its display (per-monitor awareness, version 2) and follows `WM_DPICHANGED`;
`theme::scoped` sets the scale for a piece of work. A dialog takes the scale of the display it opens on
and keeps it. Tab goes through the editor from top to bottom. AltGr (Ctrl+Alt)
types characters and never runs a shortcut.

## Tags, custom fields and entry history

The editor has a **Tags** box (commas or semicolons, trimmed, repeats removed
ignoring case) and a **Custom fields** list with **Add…**, **Edit…**,
**Remove** and **Protect on/off**. Both save with the entry (Ctrl+S) in the
same edit, so they follow the same verified, merging write as the other boxes.
The details pane shows an entry's tags. Search already matches tags, custom
field names and the values of unprotected fields, and protected ones if the settings say so.

A name must not be empty, longer than 256 characters, hold control characters,
repeat another custom field or be one of Title, UserName, Password, URL and
Notes. Fields that carry one-time codes or passkeys (`otp`, `TOTP Seed`,
`TimeOtp-*`, `KPEX_PASSKEY_*`) are not listed and their names are refused, so
an edit cannot break a code or a passkey. A protected value is masked, shown
as "protected" in the list and replace-only: a blank replacement keeps it. A
new value is typed into a masked prompt. Renaming a protected field or turning
protection off reads the stored value for that step only; turning protection
off asks first and then shows the value in the list.

**Earlier versions…**, in the menu of the entry, opens the entry's earlier versions, newest
first, with the modification time (in the time zone of the PC), title and user name. No password or
other protected value is read for the list. Choose a version, then:

- **Compare with the current entry** lists field names as changed, added or
  removed since that version, plus tags and attachments. It never shows values.
- **Show or copy its password** opens a dialog with the version's password as dots. **Show
  password** shows it for 30 seconds, and **Copy** uses the clipboard rules of every other copy.
  A lock, a suspend or the idle time closes the dialog.
- **Restore this version** asks first. The version becomes the current entry
  and the present one goes to history. It saves at once like any edit.
- **Delete this version** asks first and saves at once.

Restore and delete are off for entries in the recycle bin and for recovered
copies; compare and the password still work. Restore and delete carry no field edit, so a merge
with a changed file follows the core merge rules and keeps no separate draft.
When a merge keeps another version of an edited entry and its custom fields, tags,
attachments or standard fields differ from what was saved, the edit stays in
**Recover…** as a pending draft.

## New database, master key and settings

**New database…** (Ctrl+Shift+D, also on the unlock screen) asks for a new
`.kdbx` file name, a database name (blank: the file name), the master password
twice and a key file: none, an existing file, or a new one. A key file (or a hardware key)
without a password is asked about first, with No as the default answer. A password, a key
file or both are needed; mismatching passwords and blank credentials are
refused inside the form. The file must not exist: the form refuses an existing
name and the write itself never replaces anything (the same create-only,
read-back-checked write as **Save recovered copy…**, so it needs a local NTFS
folder). The database is KDBX 4.1 with the core's default key derivation
(Argon2id). A **new key file** is an XML 2.0 file with 32 random bytes, written
the same create-only way before the database. Keep it safe: without it the
database cannot be opened, and nothing else holds a copy. If another
database is open it is locked first; the form is refused while an edit is in
progress. The new file then opens unlocked, with the same checkpoint and
monitoring as an unlock.

Menu > **Master key and database settings…** offers seven actions. Those that
change the database save at once through the verified, merging write, with backups
and the consent before upgrading a 3.1 file.

- **Change master key…** takes a new password twice and a key file choice, as
  above. The form starts with the key file the database was opened with, so that a new password
  alone does not drop it. Going on without that file is asked about, and so is going on without
  one when the window was opened with Windows Hello and cannot tell. Answering No goes back to the
  form. Blank password with no key file is refused. The previous version stays
  in Backups and still opens with the old key. The window goes on with the new
  key and offers the new key file at the next unlock. For a hardware-key
  database the form can keep, replace or remove the key (see Hardware keys). The change also
  removes the Windows Hello file of the old key.
- **Database settings…** edits the name, description, default user name,
  recycle bin on or off and the history limits (versions per entry, size per
  entry in MiB; blank is no limit), plus the key derivation function
  (Argon2id, Argon2d or AES-KDF with its numbers) and the cipher (AES-256,
  ChaCha20 or Twofish). Boxes left alone keep the stored values exactly. The
  form refuses numbers that would make the app [ask](#boundaries) at every unlock: Argon2 memory 8 to
  1024 MiB, iterations 1 to 1000, parallelism 1 to 64, memory times iterations at
  most 16 GiB, AES-KDF 10000 to 200 million rounds. The core offers no time
  estimate, so the form only says that bigger numbers slow every unlock. When
  you change the function also change the numbers: the boxes keep the old ones.
- **Empty the recycle bin…** asks first (the default answer is No) and removes
  everything in the bin for good.
- **Move the selected group…** lists every group except the group itself,
  everything below it, its present parent and the recycle bin. Groups cannot
  move into or out of the recycle bin (deleting is the way in). The root
  cannot move.
- **Password health…**, **Import…** and **Export as CSV…** are in the main menu;
  the [guide](WINDOWS-GUIDE.md#password-health-import-and-export) describes them.

**Merge on save.** The merge keeps the disk copy's header, so a key, key
derivation or cipher change would be lost if the file changed on disk first.
The save therefore merges the snapshot from before the change into the new
disk copy and then applies the change again to the merged database. After a
master key change the disk copy still has the old credentials until the save
lands, and only that old-credential snapshot opens it. If the disk copy cannot
be opened with them (another program changed the key), the save stops with
the usual conflict message, the file stays as it is and the encrypted local
version is kept under **Recover…** as a pending file.

## Groups, moving and deleting

**New group** is under the group list, with the group's menu beside it (**Rename…**, **Delete**).
**Move to…** and **Delete** are in the menu of the entry. **New group** adds a group inside the selected one (inside the root
when another list or a tag is selected). Not inside the recycle bin. Press F2 in the
group list to rename and Delete in the entry or group list to delete.
Delete does nothing inside a text box.

Deleting uses the core's recycle bin rule. Entries and groups go to the
recycle bin, where they stay recoverable. Deleting something already in
the recycle bin, the recycle bin itself, a group that holds it, or anything
in a database with the recycle bin turned off removes it for good. That
case asks first, and Cancel is the default. The root group cannot be deleted.
**Move to…** lists every other group except the recycle bin. For an entry in
the recycle bin a button reads **Restore…** and asks for the group to restore it to. Move a group with **Master key and database settings…**.

### Several entries at once

The entry list is a list box with extended selection (`LBS_EXTENDEDSEL`), so Shift and Ctrl work as in
Explorer and a screen reader gets the states and events of an ordinary Windows list. `listpick.rs` adds what
that list box lacks: Ctrl+A, Ctrl+Space, Ctrl with the arrows, Home and End, a press on one of several that does
not drop the others, and dragging. `Control::index` finds no line while several are chosen, so every command for one entry
finds none; the shortcuts for copying, showing and editing say in the status line that one entry is needed.

`chosen.rs` fills the right side: the number of chosen entries and **Move to…** or **Restore…**, **Add tag…**,
**Remove tag…**, the favorite button and **Delete**. The same commands are in the menu of the right click. A drag of the
choice, or of one entry, onto a group moves it there; onto the recycle bin it deletes. Escape or the right
button ends a drag, and so does a lock. The headings on the left take no drop. With entries from inside and outside the recycle bin together every command is off,
because deleting would recycle the ones and destroy the others.

An action on several entries is one change of the vault: one verified save, one hardware-key touch, one undo step, and no change at
all when a part of it fails. The rules are in `crates/ffi/src/desktop/batch.rs`, without Win32. If the file changed meanwhile,
they hold for each entry as for a single one (`redo.rs`): tags are added to and removed from the ones the entry has by
then, and an entry that was to go for good stays when it was changed or restored elsewhere.

The choice is kept by entry, not by line, over a sort, a save and a merge. Entries that are gone or no longer
listed drop out of it. Another group, a search and a lock end it.

### Saving

Every one of these commands saves exactly like an entry edit: the same
verified write, backups, merge with a changed file, lock and watch
behavior, and the same consent before upgrading a 3.1 file. If the core
refuses a change, the window says so and stays unlocked. A change that loses
to a newer change on disk follows the [core merge rules](SECURITY_DESIGN.md#saving-d11).

Saving encrypts a snapshot, stages a verified pending file, checks the
source version, verifies the temporary file and previous-version backup,
and calls ReplaceFileW. The client checks the resulting contents before
retiring the pending file. A successful save confirms local storage only.

Database paths longer than 260 characters work without the Windows long-path setting.
At log-off or shutdown the window locks and Windows is held for up to four seconds while
an open edit is staged as a pending draft.

## Automatic merging on save

If the file changed on disk, Windows opens that revision with the current
credentials and checks the database root and key derivation limits. It merges
the local snapshot into the disk version, preserving disk encryption settings,
then verifies the result and retries replacement once against that exact revision.
Independent entries combine. The latest whole entry wins and equal timestamps
favor the disk version. History limits apply. Moves and recorded deletions
follow the [core merge rules](SECURITY_DESIGN.md#saving-d11).

When the merged entry lacks the edited values, a separate local draft stays
in **Recover…**. If the file is missing, credentials or identity differ, merging
is unsafe or the file changes again, inspect the pending draft and the disk
copy. Windows waits up to two seconds for a cooperating writer. Another
program can race the last check.

## Changes arriving after a save

After unlocking a KDBX 4 database, VaultBadger monitors the open file and
recognized copies in the local OneDrive folder or any other folder. The provider handles
syncing. VaultBadger uses no account connection. The monitor checks file
metadata every two seconds and
content at least every 30 seconds. It waits for the same changed contents
twice before merging. A byte-identical download causes no update.

- **Updated from disk** means the incoming database already contained the
  local changes. The view refreshes without writing another file.
- **Merged changes from disk** means the incoming file was missing local
  data. Windows backed up the incoming version and verified the combined save.
- If the last edited entry loses values, **Recover…** retains the preceding
  encrypted local file. If the file stays unavailable for three checks, or
  merging fails, Windows tries to preserve the local copy and locks. Check
  the recovery notice before continuing.

A change detected while editing waits for Save or Cancel. A lock stops
monitoring and lets an in-progress merge finish without reopening the session.

## Changes while locked or closed

Unlock the primary at the same path using its current credentials. Windows
compares it with the last authenticated encrypted copy kept locally for that
path. It merges missing changes and backs up the incoming file before a
verified replacement. A complete incoming file needs no rewrite. The app
can update the primary on unlock without a separate Save. No credentials
are saved to perform a merge while locked or after exit.

For an intentional rollback, use **Recover…** and export to a new name in
a separate folder. Restoring an old version over the monitored path can bring
newer entries back. A rename or a different Windows profile starts a new
checkpoint. If the primary is missing or its credentials have changed, use
**Recover…** to inspect the local checkpoint with its original credentials.
Recovery previews never start sync. Upgrade 3.1 files explicitly before sync.

## Conflict copies

For a primary named `Vault.kdbx`, Windows checks the same folder at unlock
and while browsing. Recognized examples include `Vault-DESKTOP-123.kdbx`,
`Vault-LAPTOP-456.kdbx`, `Vault-PC2.kdbx` and
`Vault (conflicted copy 2026).kdbx`. Keep intentionally independent branches
outside these patterns. File names alone cannot prove how a copy was made.

For a custom computer name, a numbered duplicate or an unexpected suffix,
open the primary and use **Merge a copy…** to select the other KDBX. Check
the status and inspect the resulting entries. Keep the original copy until
you have independently verified the result. The app never moves or deletes
a conflict file. Unchanged copies can stay in place.

Only compatible KDBX 4 copies with matching credentials and the same database
root qualify. Automatic discovery considers up to eight regular files and
512 MiB total per scan. If more than eight files match, review the entire
set manually. Links are skipped. Review skipped or incompatible
copies separately. The primary keeps its encryption settings.

## Recovery

Lock and choose **Recover…**. The default folder is
`%LOCALAPPDATA%\KeePassZero\Backups`. Sort by modification time.

- `checkpoint-*.bak` holds the most recent encrypted revision per primary
  path, including databases opened without edits. The name uses a digest of
  the path. Checkpoints remain until replaced or removed. When a checkpoint
  needs its own backup, up to three prior generations are retained separately.
- `kpz-backup-*.bak` holds previous encrypted versions. Successful replacement
  triggers rotation to ten per source path. A failed replacement can leave an
  extra backup.
- `pending-*.bak` holds encrypted edits from a conflict, interrupted save or
  unfinished edit on lock or close. Lock clears the interface immediately
  while a private worker finishes staging. Closing waits for that work. The app
  does not save every keystroke. A crash before staging can lose changes.

Unlock a copy with its original password and key file as applicable.
Browse it read-only and use **Save recovered copy…** with a fresh .kdbx
name on local NTFS. New files require hard links. Reopen the export and
compare with the current database before reconciling changes. Export leaves
the backup in place. Remove stale pending files manually only after verification.

If backup storage fails, a verified draft may be available only in memory.
Export it before quitting. If preparation or encryption fails before a
verified draft exists, the app still locks and clears the edit. **Draft may
be lost** means you should check the last saved file and **Recover…**.
There is no plaintext fallback.

## Build and test

Use the Windows MSVC Rust toolchain with the Visual C++ build tools and Windows
SDK. Run from the repository root in PowerShell.

```powershell
$env:CARGO_INCREMENTAL = "0"
cargo build --locked --release -p kpz-ffi --features windows-ui --bin vaultbadger-windows
cargo test --locked -p kpz-ffi --features windows-ui --bin vaultbadger-windows
.\target\release\vaultbadger-windows.exe
```

For a build intended to leave the machine, use a fresh PowerShell session and
set `$env:CARGO_ENCODED_RUSTFLAGS = "--remap-path-prefix=$env:USERPROFILE=build"`
before compiling. Inspect the resulting binaries for personal paths. Keep
debug symbols private.

The native control test requires a logged-in Windows desktop. It creates a
hidden window without sending input to another app or changing the clipboard.
CI runs noninteractive session, store, crash policy and save tests and builds
the executable. Run the full client tests on a logged-in desktop as above.

## Locking while a dialog is open

A form, prompt, generator, browser question, file dialog or message box runs its own message loop,
so the main loop does not run behind it. The window procedure therefore also raises a "lock now"
flag (`modal.rs`) for a locked session, a disconnect, a suspend, a log-off and minimise-locks, and
every dialog checks it (and the idle time, judged by the last input in the program) twice a second:
our dialogs take their Cancel path, which empties masked boxes and their undo buffers; file dialogs
are closed by a timer on their owner, and questions and messages by their own (as No, the safe
answer). A dialog that the idle time closed is no input: the window locks at once. The queued lock then runs. Anything typed into the form is not kept (it never reached
the vault); a save that is already running continues as it did.

## Hardware keys

`hwkey.rs` talks to a YubiKey in challenge-response mode through the HID feature reports of
its keyboard interface, using the shared `kpz-hwkey` protocol through the FFI `HidReports` trait.

- **Enumeration** (`SetupDiGetClassDevsW`, HID class): every interface is probed with access 0
  (no read or write rights, so Windows' exclusive keyboard interfaces do not matter). Kept:
  vendor 0x1050, usage page 1, usage 6. Several interfaces of one device are listed once; two
  keys with the same name get "(2)". Nothing is enumerated until the user ticks the box or opens
  a database remembered as using a key.
- **Open:** read and write first, access 0 as fallback (feature reports go through anyway).
- **Framing:** `HidD_SetFeature` / `HidD_GetFeature` with a 9-byte buffer: report ID 0 and the
  8-byte report. Buffers are wiped after use; a wrong length is an error. A Win32 error of
  2, 6, 31, 55 or 1167 (gone, bad handle, not working, unavailable, not connected) means "no
  key"; anything else is a failed exchange.
- **Remembered:** `settings.json` `hardware_keys`: path and slot only (at most 50, newest
  first, cleared with the recent list).
- **Snapshots with a key.** A keyed vault is edited and saved like a plain one: through a
  private copy (`edit_snapshot`) that is written, verified and swapped in. The copy carries
  the device (shared, so Cancel reaches it), the base parts, the stored composite key and the
  kept transformed keys, and the open proof with its checked flag, so a different key still
  cannot write the file and a no-renew save (locks, drafts: R1) needs no key while its key
  is cached. A renewing save asks the key (a touch). A failed save, or a refused or failed
  key change, is dropped with the copy: the visible vault never sees it. An outside change
  is rebased with `merged_for_save`, which asks the key only if the incoming file's KDF seed
  differs from the stored one (a touch, ended by Cancel, a lock or a close); if the key is
  missing then, the update reports it and stays open. Key changes (a new password,
  key file, or a key added, replaced or removed) rebase on a changed disk copy (R13): the
  disk copy still has the old protection, so it is merged from a snapshot taken before the
  change, and the change is applied again to the merged copy. Applying it again may ask the
  new key for one more touch; if that fails the encrypted version stays in Recover and the
  message says the file changed.
- **Unplug and replug (R14).** The report channel keeps the device path (not secret). A call
  that finds the handle dead opens the path again once, checks that it still is a YubiKey
  OTP interface (vendor 0x1050, usage page 1, usage 6) and repeats the call; a different
  device there is "no key", and the open proof still stops a different key writing. The key
  must come back on the same USB port (the path changes with the port).
- **Listing is bounded (R18).** The HID listing runs on a worker the window waits for at most
  two seconds (one at a time; a stuck driver cannot pile up threads). Other vendors' devices
  cost one `HidD_GetAttributes`; at most 2048 interfaces are looked at. A short feature read
  (fewer than 8 bytes, by `IOCTL_HID_GET_FEATURE`'s byte count) is an error, `ERROR_GEN_FAILURE`
  is "the key failed" (not "plug it in"), and product names lose control and format
  characters (bidi, zero-width) and are cut at 64 characters.
- **Lock during a save (R15).** Lock waits at most two seconds for a running hardware-key save.
  If the save is still running (it may be deriving the key), the window shows the unlock
  screen at once, the clipboard is cleared, and the vault and an open form stay in memory,
  hidden, until the save reports; then the lock finishes, staging a draft first if the save
  failed. Nothing is lost and the message loop is never blocked for longer than that.
- **Lock during a key change (R19b).** If the window locks while a key change is saving, the
  remembered slot is updated and the Windows Hello file of the old credentials is removed
  when the save lands.
- **Weak key derivation (D27).** The Database settings form warns once on Save (same words as
  the Mac) and passes the second time; it never refuses. A database that is already below
  the floor says so once in the status line after unlock, pointing to Database settings
  (R21).
- **Remembered slot (R19a).** The path-to-slot memory is kept only for paths in the recent
  list and is pruned with it (a path that falls off, Clear, forget, recent files off).

## Short file errors

Antivirus and indexers sometimes hold a file for a moment right after it was written. Removing a
recovery copy, writing the checkpoint, replacing the database (`ReplaceFileW`) and reading the settings
file are therefore tried up to eight times, 20 ms to 1 s apart (about 2.3 s), for "access denied",
"sharing violation" and "lock violation" (measured in the VM: the first five tries within 300 ms
were not always enough). A recovery copy that still cannot be removed is kept (an extra copy is
harmless). A settings file that cannot be read for another reason than "not there" is not treated
as missing: the defaults are used for the session and the file is never overwritten.

## Packaging

Three artifacts per architecture (D22, D46): the portable programs, the setup program and the
MSIX package. They come from one script, run from the repository root in PowerShell 7 or
Windows PowerShell 5.1. The setup needs NSIS 3: `makensis.exe` in `PATH`, or named in the variable
`MAKENSIS` (its unpacked zip is enough):

```powershell
.\tools\windows\package.ps1            # x64 and ARM64, everything but the bundle
.\tools\windows\package.ps1 -Arch x64 -SkipMsix -SkipSetup
.\tools\windows\package.ps1 -Bundle    # also one .msixbundle
```

It builds with `--locked` and the path-remapping flags above (plus `/PDBALTPATH`, so the
debug directory holds only a file name), builds the client and the browser relay
(`vaultbadger-proxy`, `-p kpz-browser`), copies the executables to
`dist\vaultbadger-windows-<version>-x64.exe` and `...-arm64.exe` and, beside each,
`dist\vaultbadger-proxy-<version>-x64.exe` and `...-arm64.exe`, makes
`dist\vaultbadger-setup-<version>-x64.exe` and `...-arm64.exe`, writes
`dist\LICENSE.md` and `dist\THIRD-PARTY-NOTICES.md`, writes `dist\SHA256SUMS` (`sha256sum`
format: every program and the two text files) and scans every shipped
file for the builder's user name and home path. It also checks that the C runtime is inside the
programs (a new Windows has no `VCRUNTIME140.dll`), that the client and the relay use no network
library, and that the updater has no test channel. A match fails the run. The MSIX packages land in
`dist\store\` and need `makeappx.exe` from the Windows SDK. `dist\` and
`packaging\windows\build\` are untracked. The GitHub workflow `windows-package.yml` runs
the same script on manual dispatch and `v*` tags and uploads `dist\` as an artifact. It
publishes nothing.

**Verify a download.** In PowerShell, in the folder of the files:

```powershell
Get-Content SHA256SUMS
(Get-FileHash -Algorithm SHA256 .\vaultbadger-windows-<version>-x64.exe).Hash
```

The hash must equal the one in `SHA256SUMS`, compared case-insensitively. **Portable layout:**
download the client and the proxy of the same version and architecture into the same folder and
keep their names; Browser support looks for `vaultbadger-proxy.exe` next to the client and, for
`vaultbadger-windows-<version>-<arch>.exe`, for `vaultbadger-proxy-<version>-<arch>.exe`
(no rename needed). Verify both hashes. Without the proxy the program works, and switching
Browser support on says the proxy is missing. The portable
executable is unsigned, so Windows SmartScreen warns on first start ("Windows protected
your PC"). Choose **More info**, then **Run anyway**, only after the hash matches. The
Microsoft Store package is signed by the Store and does not show this warning.

**The Store identity.** `packaging\windows\AppxManifest.xml` is a template with
placeholders. Partner Center's identity values (package name, publisher, publisher
display name) are passed with `-IdentityName`, `-Publisher`, `-PublisherDisplayName`, the
variables `KPZ_MSIX_NAME`, `KPZ_MSIX_PUBLISHER` and `KPZ_MSIX_PUBLISHER_DISPLAY_NAME`, or an
untracked `packaging\windows\store-identity.local.json`
(`{"Name": "...", "Publisher": "CN=...", "PublisherDisplayName": "..."}`). Never commit
them. Without them the package carries `Placeholder` values and cannot be submitted.

**Testing an MSIX on a machine.** The package is unsigned, and `Add-AppxPackage -AllowUnsigned`
does not take it: Windows refuses unsigned packages that start a program of their own. Sign a
copy with a throwaway certificate. Create the certificate locally, never commit it, and
remove it afterwards. The publisher in the certificate subject must equal the package's
`Publisher`:

```powershell
$cert = New-SelfSignedCertificate -Type Custom -Subject "CN=Placeholder" `
  -KeyUsage DigitalSignature -FriendlyName "KPZ test" -CertStoreLocation Cert:\CurrentUser\My `
  -TextExtension @("2.5.29.37={text}1.3.6.1.5.5.7.3.3", "2.5.29.19={text}")
# Trusting it installs it in the machine store (administrator): a test machine only.
Export-Certificate -Cert $cert -FilePath $env:TEMP\kpz-test.cer
Import-Certificate -FilePath $env:TEMP\kpz-test.cer -CertStoreLocation Cert:\LocalMachine\TrustedPeople
signtool sign /fd SHA256 /sha1 $cert.Thumbprint .\copy-of.msix
Add-AppxPackage .\copy-of.msix
# Clean up: Remove-AppxPackage, delete the certificate from both stores.
```

The owner's release steps are in [work/windows-release.md](work/windows-release.md).

## Setup program

`packaging/windows/vaultbadger.nsi` (NSIS 3, English). For the current user, without administrator
rights, into `%LOCALAPPDATA%\Programs\VaultBadger`, or for all users into Program Files, which asks
for an administrator. A later setup finds the installation and replaces it in the same place. It needs Windows 10
version 1809 or later; the ARM64 one needs Windows on ARM.

A new installation includes the client as `VaultBadger.exe`, the relay, the updater, the licence and the notices, a Start menu
entry, a desktop shortcut if wanted, an entry in Settings > Apps, and **Open with** for `.kdbx` files. The
program that opens them now stays the default. Settings and backups are the ones the portable app
uses, so both can be used side by side.

An upgrade from KeePassZero keeps the installation directory and the original
program filenames (`KeePassZero.exe`, `keepasszero-proxy.exe` and
`keepasszero-updater.exe`). Existing startup entries and browser registrations
can then still launch the same files for every user. Shortcuts and the Apps
listing show VaultBadger. Both layouts keep the existing data and Hello keys.

| Switch | Meaning |
|---|---|
| `/S` | silent; no desktop shortcut unless `/DESKTOPSHORTCUT` |
| `/CURRENTUSER`, `/ALLUSERS` | for whom; without one, as the installation that is there, else the current user |
| `/D=<folder>` | another folder; must be the last switch, without quotes |
| `/UPDATE=<process>`, `/MARK=<handle>` | used by the updater: wait for that process, and start the app afterwards; until then a start of the app ends at once |

- **Nothing is ended.** While VaultBadger runs, also with only its icon beside the clock, the setup asks to close it
  (**Quit VaultBadger** in the menu of the icon); a silent one waits 15 seconds and gives up. The relay and the updater may be in use by a browser: they are moved aside (`*.old0`) and deleted by a later
  setup or the uninstaller.
- **All or nothing.** New files are written beside the old ones first and then take their places, the client before the others.
- **Uninstalling** first runs the installed client with `--unregister`, which takes out the browser entries that start this folder's relay and the start with Windows of this copy.
  A box, not ticked, also removes settings, recent files and Hello data. Both are for the user who uninstalls, also when
  another one gives the administrator rights: what other users of the PC have stays. Databases, backups and drafts always stay;
  backups and drafts are in `%LOCALAPPDATA%\KeePassZero\Backups`.

`tools\windows\test-setup.ps1` runs a real installation, an update from a local server, files in use and the
uninstaller on the PC it is started on (`-AllUsers` as administrator). It refuses a PC where VaultBadger is
installed. The packaging workflow runs both.

## Updates

D46. Only a copy the setup program installed updates itself. `vaultbadger-updater.exe` (`crates/update`) does everything that
touches the network, through WinHTTP. The client starts it and reads its words; what is asked and
shown is in `update.rs` and `ui.rs`.

1. **Check:** by **Menu > Check for updates…**, or once a day if the user allowed it. It fetches
   `update.txt` from the website and checks its signature with the keys in `crates/update/src/keys.rs`.
2. **Download:** after a yes. The setup of this architecture comes from the GitHub release into
   `%LOCALAPPDATA%\KeePassZero\update`, and its size and SHA-256 must be those of the list.
3. **Install:** after another yes. Every window closes as if the user closed it, so open forms become drafts. Then the updater
   checks list and file once more, holds the file against changes and starts the setup with `/S /UPDATE`.
   The setup waits for the client to end, replaces the files and starts it again. The first window says how it went. If anything
   fails, the old version starts.

A second running copy, or a window that cannot close, stops step 3 before anything happens. If another user of the PC has
a VaultBadger open, a copy for all users asks first: Windows does not say whether it is the same one, which would stop the setup. A start
of the app during step 3 ends at once, because it would keep the file busy; the app comes back by itself. The settings
`update_check`, `update_asked`, `update_last`, `update_seen` and `update_installing` belong to this.

**The list** is plain text; the format is in `crates/update/src/list.rs`. `kpz-release` makes the key and signs:

```
cargo run --release -p kpz-update --features release-tool --bin kpz-release -- sign KEY-FILE update.txt DIST-FOLDER
```

`DIST-FOLDER` contains both architectures and `SHA256SUMS`. After Beta 6, publish
each setup twice, as `vaultbadger-setup-<version>-<arch>.exe` and
`keepasszero-setup-<version>-<arch>.exe`. The signing tool checks both filenames,
hashes and identical contents. Earlier updaters construct the old download URL
locally. Builds through Beta 6 use the former Pages URL and need a manual
upgrade to the first VaultBadger build.
A second folder can be given to list a release and a test version together. The
list must always name **every** version that is still to be offered: signing only a test version takes the release out. `show update.txt` checks
a list with the keys of this source. `-` as `KEY-FILE` reads the key from standard input.

**The key** is the owner's. It is a PEM file outside the repository with a copy in a password manager, and never on GitHub or in a
workflow. To change it, make a new one (`keygen`), add its public half to `TRUSTED` beside the old one, ship that version,
and sign with the new key only when nobody runs an older version any more. A leaked key needs the same, at once.

**Test channel.** With the feature `test-channel` the updater takes the list, the files and the key from `KPZ_UPDATE_TEST_LIST`, `_FILES` and
`_KEY`, also from `http://127.0.0.1`. `package.ps1` never builds it and refuses an updater that has it.

## Editions

D25, D46. One binary, three ways to get it: the setup program installs the portable program together with its updater. At run time the program asks Windows whether it has a package
identity (`GetCurrentPackageFullName`); nothing a user can set changes the answer, and any error
counts as the portable edition.

| | Portable exe (GitHub) | Microsoft Store (MSIX) |
|---|---|---|
| Browser support | Yes | No: the setting is greyed out with the reason, Menu > Browser integration explains it, no pipe is ever opened |
| App data (settings, backups, Hello files) | The real `%LOCALAPPDATA%\KeePassZero` (settings, backups, Hello files), shared with every portable copy | The package's private store (`%LOCALAPPDATA%\Packages\<package family>\LocalCache\Roaming` and `...\Local`; Windows redirects the app's own `AppData` file and `HKCU` writes); removed when the app is uninstalled |
| Start with Windows | Yes | No: greyed out with the reason. The icon beside the clock works |
| Windows Hello | Key `<SID>//KeePassZero//Hello1` | Key `<SID>//KeePassZeroStore//Hello1`; the key store is not redirected, so each edition has its own key and turning Hello off in one never breaks the other |
| Settings | Its own | Its own; changing one edition does not change the other |
| Updates | Manual download; the copy of the setup program [updates itself](#updates) after asking | Through the Store |
| SmartScreen | Warns on first start (unsigned) | No warning |
| Databases | Anywhere | Anywhere; written normally, never inside the package, and untouched by uninstalling |

Both editions can edit the same database. Each has its own save lock, so the safety is the one every
KeePass app has: the file identity check before replacing it and the merge on save (see "Automatic
merging on save"). In the Store edition the Recover hint adds: "Backups and drafts are kept inside the
app and are removed if you uninstall it." Export or recover what you need before uninstalling.

For people who install from the Store without reading the download page, the Store edition shows a
short guide, "About the Microsoft Store version", once at its first start (after the first window is
visible) and keeps it under Menu > "About the Store version…". It names the two differences: no
browser support, and settings, recent files, Hello, backups and drafts living inside the app and
going away on uninstall (databases are untouched). The `store_guide_shown` key in `settings.json`
records that it was shown; if the file cannot be written, the guide simply shows again next start.
The portable edition never shows it and has no menu item. The text is one constant
(`edition::GUIDE_TEXT`).

## Windows Hello quick unlock

D23. After a password unlock, and when Windows Hello is set up for the Windows user,
the client asks for one Hello gesture and keeps the quick-unlock material of D20
(composite key, transformed key and KDF fingerprint) on this PC. Next time the unlock
screen offers **Unlock with Windows Hello** (Enter with an empty password box does the
same); on success the database opens through the quick-unlock path, which skips the KDF
while the file's KDF is unchanged. **Forget Windows Hello** on the same screen deletes the
file of that database.

- **How it is kept.** The material is encrypted with DPAPI for the current user
  (`CryptProtectData`, no UI) with entropy equal to the SHA-256 of a Hello signature over a
  random 32-byte challenge stored beside it. The signing key is an RSA 2048 key in the
  Microsoft Passport key storage provider (NCrypt through `windows-sys`, no new
  dependency); it never leaves the key store, and every signature needs the Hello gesture.
  RSA PKCS#1 v1.5 signatures are deterministic, so the same gesture gives the same entropy
  (ECDSA would not). No cipher, hash or KDF is written by us (D3).
- **Where.** `%LOCALAPPDATA%\KeePassZero\quick\<32 hex>.bin`; the name is a hash of the
  database's canonical path, so no path or title appears in the folder. Format in
  `crates/ffi/src/bin/windows/hello.rs` (88-byte header with magic, version, challenge,
  dates and KDF fingerprint, then the DPAPI blob that repeats the header and holds the
  97-byte material); writes go to a temporary file that is flushed and renamed.
- **Setting.** One switch for the app, default on, **Unlock with Windows Hello**
  in Settings (not asked per database). Where Hello is not set up nothing is written and
  nothing is shown. Switching it off deletes every file and the Hello key.
- **Written.** After each password unlock (not for a database opened through
  **Recover…**, one with a hardware key, or one without credentials): new challenge, new
  dates, one gesture on a worker thread. Cancelling the prompt leaves the database
  unlocked and says so on the status line.
- **Refreshed.** After every save that was written and verified (a save draws a new KDF
  seed, D18) and after a quick unlock that had to run the KDF because another app renewed
  the seed. The session keeps the entropy in memory (wiped on lock) so these need no second
  gesture; the dates stay those of the last password unlock.
- **Expires** 7 days after the last password unlock (fixed; not a setting yet). An expired
  file is not offered and is deleted when found.
- **Removed.** When the master key is changed (after the save), when the setting is
  switched off, with **Forget Windows Hello**, and whenever a file can never work again:
  damaged or altered, Hello key gone or replaced (Hello reset), or the file rejects the
  stored key (credentials changed by another app). A cancelled or unavailable prompt keeps
  the file. Every failure falls back to the password with the same neutral line.
- **Tests.** The Hello key and DPAPI sit behind two traits; unit tests use fakes for the
  key, the real DPAPI for the encryption, and the real FFI quick-unlock path. The real
  prompt needs a machine with Hello: see [WINDOWS-MANUAL-TESTS.md](WINDOWS-MANUAL-TESTS.md).

## Boundaries

Databases are limited to 512 MiB and key files to 16 MiB. An unlock that needs more than 1 GiB of
Argon2 memory, more than 16 GiB of memory times iterations or more than 200 million AES-KDF rounds
is asked about first, because a hostile file can ask for them before its password is checked
(`desktop/cost.rs`). The default answer is No. A yes holds for exactly that cost until the program
ends, and the same unlock then runs again: the typed password is kept in memory for that and wiped
on No, Cancel, lock and close (Windows Hello asks for its gesture again). Native edit controls and the OS
clipboard can retain copies outside Rust's wiping guarantees. Clearing the
clipboard is best effort when another program holds it open. Use test data.

Editing passkey fields and in-place attachment replacement
remain open. The [1.0 beta](BETA.md) offers the portable executable
on GitHub. Microsoft Store distribution is planned for the stable release (D22).

## Browser support

Browser support (M8, D16, D24, D55) is off by default. The [VaultBadger preview](EXTENSION.md)
for Brave, Chrome and Firefox and the optional KeePassXC-Browser extension use the same local proxy.
Use `tools/package-extension.py --store` with Python 3.11 or later for the Chrome Web Store ZIP.
Use `--firefox` for Firefox Add-ons. Firefox 153 or newer supports the document IDs
used for filling and passkeys. The Firefox native manifest allows only the VaultBadger add-on ID.
Use `--windows dist` instead for the Windows downloads after packaging both architectures.
For local development, load the source `extension/` folder unpacked in a separate Chromium
profile or temporarily load the Firefox ZIP in a separate Firefox profile.

**Switching it on** (Menu > Settings…) starts one named-pipe server for the whole program, not
one per window; switching it off stops it and disconnects every browser. If it cannot start,
a message says why and the setting stays off: `vaultbadger-proxy.exe` is missing next to the
program, or another program (or another copy of VaultBadger) already owns the pipe. With the
setting on at launch the server starts then, with the same message on failure.

**Menu > Browser integration and passkeys…** shows the listener state, whether any currently
connected proxy has received a reply, each registration and the open database's pairings.
Reopen the dialog to refresh the snapshot. **Register** writes a registry value under HKCU
and a manifest in `%LOCALAPPDATA%\KeePassZero`. It leaves the opt-in setting unchanged.
VaultBadger uses `org.vaultbadger.browser`. The optional **Set up** page manages the host
shared with KeePassXC. Replacing another program's registration requires
confirmation with No selected by default. **Remove** only removes our registration.
[Install the extension separately](WINDOWS-GUIDE.md#browser-support-not-in-the-store-edition).

**Brave and Chromium** share `Software\Chromium\NativeMessagingHosts` on Windows.
[Brave 1.101.68](work/done/windows-browser-setup.md) did not find the Beta 7 BraveSoftware key.
Only explicit registration writes the shared key. Registration and removal clean up the old
Brave key if it points to VaultBadger's manifest. Linux still uses separate browser folders.

**Which database answers.** A browser connection is bound with its first request to the unlocked
window that was used last (in front, or taking input; a window unlocked later counts as used
then). A locked window never answers, nor does a window that is saving, locking or closing. With
no unlocked window every request is answered "Database not opened", and the next request looks
again. A click on the extension's icon then also brings the window used last forward (shown if it
was hidden), so that the database can be unlocked; loading a page does not. The browser is not asked to choose. When
the answering window saves (any save replaces its vault), locks or closes, the connection stays
and its next request goes to whichever window answers then, if that database holds the pairing. A
request that arrives during a save waits for it, at most three seconds.

**Questions.** Pairing (names the connection, shows "Asked by <program>" and the key
fingerprint) and Consent (site, kind: fill, save or one-time code, and the connection) are
modal to the window that answers and **Deny is the default button and has the focus**. Only a click
on Allow or Pair says yes; Enter, Escape, the close box, two minutes without an answer, the
window locking, closing or running out of idle time, or the browser leaving all refuse. A
window never locks silently under a question: the question is refused first. Limits as on the
Mac: 8 clients, one open question per connection, 4 open questions overall.

**Who is asking.** "Asked by" shows the parent program's product name only when its
executable has a valid embedded Authenticode signature (`WinVerifyTrust`, no revocation or
network lookup; looked up only when a question is shown, because it can take a second and
would keep other programs waiting at the pipe) and the parent started before the proxy. Chrome and
Edge start the proxy through `cmd.exe`: when the parent is the one in the system folder, the
program above it is named instead, by the same rules. The name comes from the signed
file's version resource, never from a command line. Otherwise it reads "Unverified program"
with the file name on a second line (and the default pairing name is "Browser"). Programs
signed only by catalog count as unverified.

**Idle connections.** A client that sends no complete frame for 60 s before its first
completed request is disconnected (a watchdog looks every 0.5 s); after one it stays. When
all 8 slots are taken, a new client replaces one that never asked, else the one that has waited
longest for its next frame; clients busy with a question are not replaced.

**Edits from the browser** (a new login, a pairing) change the open vault outside the edit form.
They are saved through the normal verified path (`saving::Flush`: encrypt, recovery copy, replace
only the file this session read, verify the readback; a changed disk copy is merged, and the merge keeps
the browser's edit). Whether a save is due is read live from the vault's revision against the revision
the last save covered, never from a flag, so a missed event cannot lose an edit. A flush waits
while an edit form is open (the form's own save includes the browser's changes). It also waits
until the browser has been quiet for a second, at most ten seconds in all: the extension sends its
next request right after a pairing or a new login, and saving in between would refuse it. The
file watch waits for a request that is inside in the same way. A **gate** per open
database keeps edits from landing behind a save: before any save snapshot the window refuses new
browser requests ("Database not opened"), refuses waiting questions and waits (up to 1.5 s) for
requests already inside. A request that does not leave in time makes the snapshot **busy**, not
failed: the gate stays shut, the window asks again on the next tick (for up to 20 s) and never locks
or drops an edit because of it. When the save ends the vault is replaced; the old gate stays shut
until the new one attaches, so no request can enter the vault that is about to be discarded.
Locking or closing refuses requests first, waits (up to 5 s) for the ones already inside, then
saves what the browser changed (a lock request from the browser does the same), checks the revision
once more, then locks; if a request still has not left, what the vault holds is staged in Recover as
a draft instead of being discarded. A file that still needs the upgrade to KDBX 4 is not saved
silently: the status says so, and a lock stages the encrypted copy in Recover.

**Packaging.** The portable download and each MSIX hold the proxy (`package.ps1` builds it for both
architectures; the MSIX carries it as `vaultbadger-proxy.exe` beside `VaultBadger.exe`). Inside an MSIX the image path itself is not the risk:
`QueryFullProcessImageNameW` returns the real install path under `C:\Program Files\WindowsApps\<package>`,
the same path `current_exe` gives, so the peer comparison holds if the proxy sits next to the
exe. The risk is **virtualisation**: a full-trust MSIX app's writes to HKCU\Software and to
`%LOCALAPPDATA%` are redirected to a per-package store that the browser never reads, so Install
would silently register nothing. The manifest needs registry and file-system write virtualisation
turned off (the `unvirtualizedResources` restricted capability) before Install is useful there.
None of this could be checked here (no MSIX is installed); it is an owner hand check in
[WINDOWS-MANUAL-TESTS.md](WINDOWS-MANUAL-TESTS.md).

**The proxy checks the pipe's owner.** After connecting, `vaultbadger-proxy` asks Windows which
process owns the server end of the pipe and relays only when that process runs as the same user;
otherwise it exits as "not listening" (code 3). While every pipe instance is taken it waits up to five seconds. The accept loop of the app survives clients that
connect and drop at once, and only the stop event ends it.

Details and the transport: [work/m8-browser.md](work/m8-browser.md). Code: `browser.rs` (pipe
server), `browser_ui.rs` (hub, prompts, integration dialog), `browser_gate.rs` (gate, which window
answers, dirty), `browser_manifest.rs` (registry).
