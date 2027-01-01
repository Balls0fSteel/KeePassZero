# Windows manual checklist

Use only disposable copies. Start with the [fast file](../tests/fixtures/k40_aeskdf10_aes_pw.kdbx)
and [codes and references](../tests/fixtures/gen_k41_chacha20_argon2id_pw_otp_refs.kdbx)
in a fresh local NTFS folder outside the repository. The [manifest](../tests/fixtures/MANIFEST.md)
lists test credentials, key files and legacy samples. Keep one untouched copy.
Record build, architecture, Windows and provider versions, pass/fail and the
step where behavior differed. Omit personal details, paths and field values.
Stop on any unexpected overwrite or missing recovery copy.

Tried on virtual machines on 2026-12-29 (Windows Server 2019 and 2025 on x64, Windows 11 on ARM64); the [record](work/done/test-round-2026-12.md) says what worked and what was not tried.
The boxes stay open for real hardware: Windows 10, Hello, a YubiKey, two displays, Narrator by ear, sleep, OneDrive.

## Desktop sessions

- [ ] Use Explorer’s **Open with** for a local KDBX with spaces in its name.
      Test the installed package and the portable executable separately.
      Select a group and entry, lock Windows, return and unlock the database.
      Check that both selections return and the search is blank.
- [ ] Quit and reopen with recent files on. Repeat with Windows Hello. Clear
      the recent list and verify the next launch forgets those selections.

## Setup program and updates (D46)

`tools\windows\test-setup.ps1` covers the silent ways. By hand, on x64 and ARM64 and once on Windows 10:

Done on a virtual x64 PC (Windows Server 2025, 2026-12-28), with a user without administrator rights and an administrator signed in at the
same time: **For all users, two people**, installing for all users, updating such a copy, and No to the administrator prompt
of the setup and of the uninstaller (not of an update).

- [ ] **Setup.** Run the downloaded setup: SmartScreen warns, **More info** > **Run anyway** works. Install for yourself: no
  administrator prompt. Install for all users on another PC or after uninstalling: one prompt, and the app itself runs without administrator rights.
- [x] **For all users, two people.** Sign in as a user without administrator rights, turn on **Start with Windows** and
  Browser support, then uninstall with the password of an administrator who uses VaultBadger, too: the first user's start
  entry and browser entries are gone, and the administrator's settings are still there. With VaultBadger open in the
  session of another user, installing an update asks first.
- [ ] **Look.** The pages at 100 % and 200 % scale; the icon in the Start menu, the taskbar and Settings > Apps.
- [ ] **Open with.** A `.kdbx` file still opens with the program it opened with before; VaultBadger is in the list.
- [ ] **First start.** One question about looking for updates. Answer No: it does not come back, and nothing goes online.
- [ ] **Update.** From an older installed version with an unlocked database and an open entry form: check, download, install. The database is locked, the app comes
  back, says it was updated, and **Recover…** offers the form. Repeat with an all-users installation and answer No to the administrator prompt: the
  old version comes back and says so.
- [ ] **Browser.** With browser support on and the browser open, update: filling works again after the update.
- [ ] **Setup while only the icon is there.** Turn on **Keep running beside the clock**, close the window and run the setup, then the
  uninstaller: each says that VaultBadger is open and names the icon's menu. Quit there, choose **Retry**: it goes on.
- [ ] **Uninstall.** Databases, backups and drafts are still there. **Start with Windows** was on: its entry under `HKCU\...\Run` is gone. With the box ticked, settings and recent files are gone. The browser says that it cannot connect.

## Hardware keys (needs a real YubiKey; the VM has none)

Run on x64 and on ARM64.

- [ ] **Not touched until asked.** Start the app with no key plugged in and the box off: nothing
  USB-related happens. Tick **Use a hardware key**: the list shows the key, or "No YubiKey found.".
- [ ] **KeePassXC database.** A database made in KeePassXC with a YubiKey (slot 2) opens with
  the password and a touch. Edit, save (touch), close; it opens in KeePassXC again with the key.
- [ ] **New database with a key.** Create one with a key only, answer the loss question, reopen
  it with the key. Repeat with a password too.
- [ ] **Change master key.** Add, keep (new password), replace (second key) and remove the key;
  removing with nothing else left is refused; each result opens as expected in KeePassXC.
- [ ] **Slot.** Slot 1 against a slot-2 database gives the wrong-key message, not a crash. Close
  and reopen: the slot is remembered; turn **Remember recent database files** off: it is gone.
- [ ] **Unplug mid-wait.** Start unlock or save, pull the key while it blinks: the app says the key
  is gone within a few seconds, keeps the edits and works again after replugging.
- [ ] **Cancel.** Press **Cancel key wait** during an unlock and during a save: the wait ends at
  once, edits stay.
- [ ] **Lock with the key unplugged.** Unplug, make an edit, press Lock: it locks at once, and
  after unlocking again the edit is offered from the recovery copy.
- [ ] **Unplug and replug (R14).** Unlock with the key, unplug it, plug it into the same port,
  edit and Save: it saves with a touch, no lock and unlock needed. Replug into another port:
  the message asks for the key and a second try after Refresh and a new unlock works.
- [ ] **Lock during a keyed save (R15).** A keyed database with a large KDF (512 MiB): press Lock
  (and the idle timer) while Save runs: the unlock screen appears within about two seconds, the
  window stays responsive, and when the save ends the database is locked with the edit saved
  or in Recover.
- [ ] **Key change on a busy file (R13).** Add a key (and replace it) while a second instance or a
  sync client saves the file in between: the change lands merged, no "File changed" conflict.
- [ ] **Windows Hello buttons.** With a database that Hello can unlock, click **Unlock with Windows
  Hello** and **Forget Windows Hello** with the mouse: both work.
- [ ] **Lock during a key change (R19b).** Change the master key, press Lock at once: unlock with
  the new credentials works, the box is ticked for the key next time, and Windows Hello for the
  old credentials is gone.
- [ ] **Listing (R18).** With a Bluetooth keyboard asleep or a USB hub full of devices, Refresh
  answers within about two seconds; a YubiKey with a Unicode/bidi product name shows plain.
- [ ] **Short read and busy key (R18).** A key that is busy answers "The hardware key failed",
  not "Plug your YubiKey in".
- [ ] **Hello.** Windows Hello is not offered for a hardware-key database.
- [ ] **Weak KDF at unlock (R21).** Open a database below the floor (8 MiB, 1 pass): the status
  line says so once and points to Database settings; nothing is refused.
- [ ] **Weak KDF.** Database settings: 8 MiB, 1 pass: first Save warns, second saves. A file that
  is already weak shows the note and saves other changes without a question.

## Local round trip

- [ ] Run the [matching build](WINDOWS.md) on a physical PC if available.
  Try an incorrect password, cancel an unlock and retry. Repeat with a
  password plus key file and a key-only sample. Reopen after every save.
- [ ] Select a subgroup. Use Ctrl+N, enter non-Latin text, a synthetic
  password, website and multiline notes. Save with Ctrl+S. Confirm the
  group, fields and password in KeePassXC. Check search and group filters.
- [ ] Use Ctrl+E to edit just the title. Leave the password blank. Confirm
  the password survives. Replace it on the next save. Check entry history,
  references, attachments, protected fields and codes in KeePassXC on
  samples containing those features. Protected fields should stay hidden.
- [ ] Cancel an edit. Reopen and check the original. Decline an upgrade on
  a 3.1 file and check the same. Accept on another copy, save, verify 4.1
  in KeePassXC and recover the original 3.1 version below.

## Groups, moving and deleting

- [ ] **New and rename.** Select a group, choose **New group** and enter a
  non-Latin name. Confirm it appears inside the selected group, then in
  KeePassXC after the save. With "All entries" selected the group goes in
  the root. Rename it (button and F2 in the list). An empty name is refused.
  Cancel in either prompt writes nothing. New group is disabled in the
  recycle bin.
- [ ] **Move.** Select an entry and choose **Move to…**. The list omits
  the entry's own group and the recycle bin. Pick a subgroup and check the
  list, the status line and KeePassXC. Move one back out of the recycle bin
  and check it is restored.
- [ ] **Drag.** Drag an entry onto a group, and a group onto another. A
  frame marks a group that takes it; its own group and the recycle bin
  do not. Hold it over a closed group until that opens. Esc and letting
  go elsewhere change nothing.
- [ ] **Delete to the recycle bin.** Delete an entry with the button and
  with the Delete key in the entry list. No prompt appears, it shows under
  the recycle bin group and in KeePassXC. Delete a group the same way.
  Typing Delete in the Search box must not delete anything.
- [ ] **Permanent delete.** Delete an entry inside the recycle bin. The
  prompt names a permanent delete and Cancel (No) is the default. Choose No
  and nothing changes. Repeat and choose Yes. Check KeePassXC. Repeat for the
  recycle bin group and for a database with the recycle bin turned off.
- [ ] **Several entries.** Choose with Ctrl+click, Shift+click, Shift with the arrows, Ctrl+A and Ctrl+Space.
  The right side shows the number and no value of any entry. Ctrl+C, Ctrl+B, Ctrl+E and Ctrl+Shift+U
  only say that one entry is needed, and the clipboard is unchanged. Sort: the same entries stay chosen. Search,
  choose another group, or lock and unlock: they are not.
- [ ] **Actions on several.** Move, add a tag, remove it, add to favorites, delete and restore. Each
  is one save, and one Ctrl+Z takes it back. Delete for good inside the recycle bin: one question
  with the number, and Enter is Cancel. With a hardware key each action asks for one touch at most.
- [ ] **Several, changed elsewhere.** Choose entries in the recycle bin, change one of them in KeePassXC, then delete
  them for good at once: the changed one stays, and the status says so.
- [ ] **Dragging.** Drag one entry, then several, onto a group: the group under the mouse has a frame.
  Drag to the lower edge of a long group list: it scrolls. Drop on a list or a tag, press Escape, or
  press the right button: nothing moves. Drop on the recycle bin: they are deleted into it.
- [ ] With Narrator, the entry list says which entries are chosen, also after Ctrl+Space and Shift with the arrows.
- [ ] **Safe saving.** Do a group command with a changed file on disk
  (add an entry in KeePassXC first). Expect a merge message with both
  changes, a backup in **Recover…** and no pending file. Try it on a 3.1
  copy: declining the upgrade writes nothing. Lock right after choosing
  Delete group and check the file after unlocking.
- [ ] **Screen reader and keyboard.** The group commands and the two
  prompts (name, move target) are reachable with the keyboard, have spoken names and
  work with Enter and Escape. Narrator reads each line of the details as "label: value" and says
  nothing of a hidden value.
- [ ] **Escape.** In the editor it cancels the edit, with text in the search box it clears the search,
  and otherwise it does nothing. It never locks.
- [ ] **Look.** Switch Windows between light and dark while the app and a dialog are open: both follow.
  Turn on a contrast theme: only its colours show, and everything can be read. Try 150% scaling and
  a window of the smallest size: nothing is cut off.

## Generator, strength and attachments

- [ ] **Generator.** In the editor choose **Generate…** (and Ctrl+G).
  A candidate appears at once and changes with each setting. Try a length
  of 8 and 64, only digits, look-alikes off and on, then passphrase with a
  separator, capitalize and add a digit. Zero, a blank length and no
  character class show a message and disable **Use**. **Use** fills the
  masked box. Cancel leaves it as it was. Reopen the dialog in the same run:
  the last choices are back. After restarting they are the defaults.
- [ ] **Generator by itself.** Press Ctrl+G with no database open, and again with one open (also
  Menu > Password generator). **Copy** says when the clipboard clears and the dialog stays open. Paste
  in Notepad, wait for the time in Settings and paste again: nothing comes. Select part of the
  candidate and press Ctrl+C: the whole candidate is copied, and it clears too. Lock Windows with the dialog open: it closes.
- [ ] **Strength line.** Type `password`, a short word, then a long random
  one. The line moves from very weak to strong and never shows the text. An
  empty box on an existing entry says the current password stays.
  Save a generated password and confirm it in KeePassXC.
- [ ] **Add and list.** Select an entry. Add a small text file, a file with
  a non-Latin name and one of about 15 MiB. Each appears with its size and
  saves at once. A file over 16 MiB is refused with no save. Adding the same
  name again is refused. Open the database in KeePassXC and check names and
  bytes.
- [ ] **Save as.** Choose **Save as…**. The warning names an unencrypted
  copy and No is the default. Save over an existing file (Windows asks), then
  compare the bytes with the original. No `.tmp` file stays behind. Try a
  read-only folder: a message, no partial file.
- [ ] **Remove.** Choose **Remove** and answer No, then Yes. The list
  empties and the saved file has no attachment. The earlier version is in
  the entry history in KeePassXC.
- [ ] **Safe saving.** Add an attachment while the file changed on disk
  (add an entry in KeePassXC first): expect a merge message, both changes
  and no pending file. Change the same entry in KeePassXC later than the
  attachment and expect the pending-draft message and a file in
  **Recover…**. Lock right after **Add…** and check the file after unlocking.
  Add and Remove are not offered in the recycle bin or a recovered copy.
- [ ] **Screen reader and keyboard.** The generator controls, the attachment
  list and its three buttons are reachable with Tab and have spoken names.

## Tags, custom fields and entry history

- [ ] **Tags.** In the editor type ` work; bank, WORK ;; ` and save. The
  details pane shows `work; bank`. KeePassXC shows two tags. Clear the box and
  save: the tags are gone. Search for a tag finds the entry.
- [ ] **Custom fields.** Add a plain field (`Pin`) and a protected one
  (`Token`). The list shows the plain value and "protected" for the other,
  never its value. Save and check both in KeePassXC, the second as protected.
  Edit again: leave the protected value blank and save a rename only; the
  value is unchanged in KeePassXC. Replace it, toggle **Protect on/off**
  (the unprotect question defaults to No), remove a field. Standard names
  (`Title`, `Password`...), an empty or repeated name and `otp` are refused
  with a message that never repeats the value.
- [ ] **Draft safety.** Edit a custom field or tags, then lock: the edit is in
  **Recover…** as a pending draft with the field and tags. Change the same
  entry in KeePassXC later and save the Windows edit: the merge message says
  another version won and the edit is in **Recover…**.
- [ ] **History list.** After several edits in KeePassXC and Windows choose
  **Earlier versions…**. Versions come newest first with time, title and user name and
  no password. An entry with no versions says so.
- [ ] **Compare.** Pick a version and **Compare**: changed, added and removed
  fields and tags are named, the time is the one in the list, and no value appears. Cancel returns to the list.
- [ ] **Password of a version.** Change a password twice, pick the older version and **Show or copy its
  password**: dots first, then the old password for 30 seconds, also a long one on several lines.
  **Copy** pastes it, and it clears. Lock Windows with it on screen: the dialog closes.
- [ ] **Restore.** Answer No, then Yes. The entry holds the old values, the
  old current version is in the history (KeePassXC) and the status says
  restored. Lock right after and reopen: the file is as saved.
- [ ] **Delete version.** Answer No, then Yes. The version is gone from the
  list and from KeePassXC. Restore and delete are refused in the recycle bin
  and in a recovered copy.
- [ ] **Screen reader and keyboard.** The tags box, the custom field list and
  its four buttons, the history button and the two choice dialogs are
  reachable with Tab, have spoken names and work with Enter and Escape. The
  editor and the details pane fit at the smallest window size.

## Automatic conflict merging

Use two windows on the same local test file. Open both before editing.
Keep both visible so minimizing does not lock the editor. Save one window
at a time unless testing simultaneous saves.

- [ ] **Different entries.** Add a different entry in each window. Save A,
  then B. Expect a merge message in B. Reopen in KeePassXC and check both.
  Recover the newest backup from B and confirm it contains A’s version.
  Save another edit in B and check both previous additions still exist.
- [ ] **Same entry.** Use a database with history enabled. Enter different
  synthetic passwords for one entry. Save A, wait two seconds, then save B.
  Expect B’s password as current and A’s in history. Compare the whole
  entry in KeePassXC. Separate changes to one entry are resolved as versions.
- [ ] **Groups and file settings.** With a local edit open, add a group
  and move an unrelated entry into it in KeePassXC. Change the database
  encryption settings within the [preview limits](WINDOWS.md#boundaries).
  Save there first, then in Windows. Check the refreshed group list, moved
  entry, local changes and settings after reopening.
- [ ] **Refused merge.** In KeePassXC change the disposable database’s
  master password while the old session has edits. Save there first.
  Save in the old window. Expect a lock and a pending copy. The disk file
  must open with the new credentials and the draft with the old ones.
  Repeat by substituting an unrelated test database with the same password.
- [ ] **Overlapping saves.** Save different new entries almost simultaneously.
  Expect both on disk, or a clear warning with the uncommitted edit in
  **Recover…** if the other writer stays busy. Check both versions before
  discarding any test copies.
- [ ] **Lock during merge.** Repeat the first test, immediately pressing
  Ctrl+L after B saves. The editor must clear immediately and stay locked
  after completion. Unlock and check the merged entries.

The VM tests cover equal timestamps, a newer permanent deletion and a
forced encryption refusal. No clock changes or deliberate disk failures
are needed. A tie keeps the disk entry current. If a local value loses,
look for its encrypted draft under **Recover…** even if history was pruned.

## Backups and interrupted edits

- [ ] Lock and choose **Recover…**. Sort by date and unlock the latest
  `kpz-backup-*.bak` with its original credentials. Check the prior revision.
  Try **Save recovered copy…** with an existing test filename. Expect refusal.
  Export under a fresh .kdbx name and reopen both files independently.
- [ ] Change a title without saving. Press Ctrl+L. Confirm the original
  is unchanged and **Recover…** shows a pending copy. Export it under a
  new name, then verify the draft in KeePassXC. Repeat with minimize,
  Escape and closing the window. Restart before checking the close case.
- [ ] Save and immediately lock or close during encryption. Reopen and
  verify the committed revision or the pending copy if the save failed.
  A forced termination before staging can lose an edit.
- [ ] Mark a disposable copy read-only after unlocking. Save a change.
  Expect the original intact and a pending copy. Remove the attribute
  afterwards. Verify the draft before removing it.
- [ ] In an isolated test profile only, deny creation in the [backup
  folder](WINDOWS.md#recovery) while leaving another NTFS folder writable.
  Save. Expect a locked window and an encrypted draft in memory. Cancel
  the export, decline discard on exit, then export and verify. Restore
  permissions. Skip this check if the profile contains any real data.

## Late arrivals through OneDrive

**Already checked with UTM.** The Windows VM saved through a shared
subfolder of the Mac’s active OneDrive folder. A divergent replacement
merged on ARM64. A complete replacement refreshed on emulated x64 without
a rewrite. macOS reported both results uploaded. The shared mount briefly
returned old bytes, so allow extra time when repeating through WebDAV.

**Still to check with two independent sync clients.** The shared-folder
trial delivered changes locally on the Mac. The checks below exercise
cloud delivery, provider conflicts and version history.

Use two devices and a fresh synthetic test file. On Windows, mark the file
**Always keep on this device**. Keep the window visible, unlocked and on
the entry list after saving. Do not press Save again to trigger detection.
Start timing when the replacement reaches the local folder. Allow about
4 seconds normally, or 35 seconds if the timestamp and size were preserved,
plus decryption and verification time.

- [ ] **Remote addition.** Save a new entry on Windows. After sync completes,
  open that version on the second device, add a different entry and save.
  Both entries should appear automatically on Windows. Expect **Updated from
  disk**. Check OneDrive version history for an unexpected repeat upload.
- [ ] **Divergent copies.** Keep an older duplicate outside OneDrive. Add
  a local entry on Windows and save. On the other device add a different
  entry to the older duplicate and put it back at the same synced filename
  once the Windows revision has uploaded. Expect **Merged changes from disk**.
  Wait for upload, then reopen in KeePassXC on the second device. Verify
  both additions and recover the incoming version from Backups.
- [ ] **Stale download.** Repeat with the untouched older duplicate. Confirm
  the Windows entry survives even though the download added nothing.
  Wait a minute and check that uploads settle without a loop.
- [ ] **Competing password.** After a Windows save, update the same entry
  on the other device using a different synthetic password. Wait at least
  two seconds between saves. Check the newer password, history and the
  previous local copy in **Recover…**. Verify the old copy independently.
- [ ] **Editing and locking.** Start another edit after saving. Deliver a
  remote addition. Confirm typing stays intact. Cancel and check automatic
  refresh. Repeat with Save. Lock during a merge and check that the window
  stays locked. With no input, remote updates must not delay idle locking.
- [ ] **Unavailable or unrelated file.** Move a disposable test copy away
  after saving. Leave it absent for ten seconds. Expect a lock, a pending
  local copy and no automatic recreation. Repeat with an unrelated KDBX
  at the watched path. Confirm that file remains untouched.

## Locked, closed and conflict copies

**Already checked.** Native VM tests cover lock, a wrong password, a fresh
window, live conflict detection and repeat unlocks. In a separate shared
OneDrive trial we closed the Windows process, supplied a stale primary and
a device-suffixed copy on the Mac, and reopened in a new process. Both edits
survived on ARM64. On x64 we tested a sibling named with “conflicted copy”.
Both trials used synthetic siblings. KeePassXC confirmed both edits and
another restart left each file unchanged. Use two independent sync clients
for the following checks.

Start each test with a fresh disposable KDBX 4 copy. Keep the primary at
the same path. Wait for each device to finish syncing before evaluating
the result. Leave real databases out of the test folder.

- [ ] **Locked.** Save a new entry on Windows and press Ctrl+L. On the other
  device, replace the primary with an older branch containing a different
  new entry. Confirm Windows stays locked. Try a wrong password. Confirm
  no upload. Unlock correctly and verify both entries without pressing Save.
- [ ] **Closed.** Repeat after completely quitting. Once the remote revision
  arrives, launch Windows again and open the primary. Check both edits in
  KeePassXC. Reopen twice. Expect no duplicate entries or repeated uploads.
- [ ] **Conflict while closed.** For `Vault.kdbx`, put an independently
  edited sibling called `Vault-DESKTOP-123.kdbx` beside the primary. Reopen
  the primary. Expect a conflict merge notice. Verify the sibling is unchanged
  and both entries reach the other device. Repeat with a conflict created by
  OneDrive itself. Record the name pattern with device names removed.
- [ ] **Conflict while open.** Deliver an additional `Vault-LAPTOP-456.kdbx`
  during editing. Verify typing survives. Cancel the edit and check the new
  entry appears. Repeat with Save. Leave both copies in place for one minute
  and confirm uploads settle.
- [ ] **Custom name.** Try `Vault (1).kdbx`. Expect no automatic import.
  Choose **Merge a copy…** from the primary and select the duplicate. Confirm
  both edits, then select it again and verify no extra revision is created.
- [ ] **Rejected copies.** Substitute an unrelated database with the same
  password, a copy with changed credentials and a damaged copy, one at a time.
  Check the warning and verify that neither file was overwritten.
- [ ] **Recovery and privacy.** Repeat with a password plus key file. Verify
  the correct key file is still required. Use **Recover…** to inspect a
  `checkpoint-*.bak` and export under a fresh name outside the trial folder.
  Recovery must leave the primary untouched. Lock during a merge and verify
  the session stays locked when the worker finishes.

## Additional provider checks

- [ ] Sync a fresh synthetic duplicate, make it available offline, edit
  on Windows and wait for sync. Open on a second device. Reverse the
  direction and verify both entries. Repeat after downloading an online-only file.
- [ ] Leave a Windows edit open. Change a different entry elsewhere.
  Wait for that revision to reach the Windows disk before saving locally.
  Expect a merge. Wait for sync and confirm both entries on the second
  device. Repeat the same-entry test above and check history there.
- [ ] With two offline clients, save distinct edits and reconnect. Record
  conflict files and provider version history. Verify both edits can be
  accounted for. A local save cannot detect a change still offline.
- [ ] Repeat on Google Drive and Dropbox if available. Use each provider's
  desktop folder. No provider sign-in is needed inside VaultBadger.

## Desktop behavior

- [ ] Resize and change display scaling. Check Tab, Shift+Tab, Enter,
  arrow keys, high contrast and Narrator in browse, edit and recovery.
  Check long names and that warnings and action buttons remain visible.
- [ ] Make the window as small as it goes, unlocked, editing and locked: every button
  and box is visible and readable. Repeat at 150 percent scaling.
- [ ] **Read QR code…** Choose a PNG, then paste from Windows+Shift+S. Confirm a synthetic
  authenticator code. Check that a browser QR shows only on request, disappears on lock,
  and works with a nearby phone while the browser is waiting. The image never changes the database.
- [ ] With **One-time code, passkey or QR image…** paste a synthetic `otpauth://totp/` link into an entry, then into a
  new entry. The code matches another authenticator, counts down for each entry you select and
  is copied with Ctrl+T.
- [ ] **One-time code, passkey or QR image…** on an entry with both: remove the code, then the passkey. Each asks
  first, the other one stays, and the history still shows the earlier version.
- [ ] On a Polish or German keyboard type AltGr characters in every box: they appear and
  nothing locks, saves or closes.
- [ ] Start an edit, then sign out of Windows without saving. After signing in, the draft is
  under **Recover…**.
- [ ] Copy synthetic values. Check the clipboard expiry (30 seconds by default), lock and exit. Replace
  the clipboard text before expiry and confirm the replacement survives.
  Check Win+V and clipboard sync on a test account: a copied password must not appear in Win+V
  history (turn history on first) and must not sync to a second device.
- [ ] Try sleep, Windows lock, switching accounts and idle time-out
  during browsing, unlock and editing. Expect a fresh unlock, cleared
  fields and a pending copy for changed edits. If **Draft may be lost**
  appears, confirm the editor is locked, check the last saved file and
  inspect **Recover…**. Record any visible secrets or automatic reopening
  as a failure.

- Attachment **Save as…**: choose the open database, its key file and a file
  in the backups folder as the destination. Each must be refused with a
  message that names no path, and the file must stay unchanged.

## New database, master key and settings

- [ ] **New database.** On the unlock screen choose **New database…** (and
  Ctrl+Shift+D while unlocked). Try an existing file name, a name without
  `.kdbx`, two different passwords and both credentials blank: each is refused
  inside the form with a message, and the form stays open. Create one with a
  password only and confirm it opens unlocked, **Lock** and unlock again with
  that password, and check that the file is the only one created.
- [ ] **Key file.** Create a database with a password and **Create a new key
  file**. Lock; unlock without the key file (must fail), then with it. Create
  another with a key file and no password. Choose an existing key file for a
  third. Try to create a key file over an existing one: refused. Check the
  other open database was locked first and an open edit blocked the form.
- [ ] **Change master key.** On a disposable copy choose Menu > **Master key and database settings…** >
  **Change master key…**. Blank credentials and mismatching passwords are
  refused. After the change the window keeps working. Lock; the old password
  must fail and the new one work, the new key file offered. Open the newest
  `kpz-backup-*.bak` through **Recover…**: it opens with the old password.
- [ ] **Key file in use.** Unlock with a password and a key file, then **Change master key…**: the key
  file is already chosen. Choose **None** and a new password: the app asks "Stop using the key file?";
  No goes back to the form with what was typed. Leave the password blank with a key file: "Use no
  password?". Unlock with Windows Hello after a restart and change only the password: the app asks
  about the key file.
- [ ] **Change master key and sync.** With a OneDrive copy, change the key on
  one device, then let a change from the second device (made before it saw
  the new key) arrive: the save must merge or stop with the conflict message,
  never leave a file neither key opens. A hardware-key database refuses with
  a message.
- [ ] **Database settings.** Change name, description, default user name,
  recycle bin and the history limits; reopen and compare. Switch the key
  derivation to AES-KDF with 60000 rounds and the cipher to ChaCha20, save,
  lock, unlock and time it. Enter 1025 MiB, 0 iterations or 9999 AES rounds:
  refused. Leave the dialog untouched and press Save: no write happens
  (no new backup).
- [ ] **Empty recycle bin.** Delete an entry and a group, choose **Empty the
  recycle bin…**, answer No (nothing changes), then Yes. The bin is empty
  after the save and after a fresh unlock. An empty or missing bin says so.
- [ ] **Move group.** Move a group with children into another group. Its own
  subtree, its parent, the recycle bin and the root are not offered; the root
  and groups in the recycle bin refuse the action. Reopen and compare.
- [ ] **Screen reader and scaling.** Open each new form with Narrator and at
  150 percent scaling: every box is announced with its label, the message line
  is readable, Tab order follows the screen and Esc cancels.

## Details, website, expiry, sorting and undo

- [ ] Choose an entry with a password, a protected custom field and long notes. **Details** shows
  dots for both protected values and all of the notes. Show password (also Ctrl+Shift+R) shows the
  password; choose the custom field and Show value shows that one instead.
- [ ] A shown value goes after 30 seconds, when another entry is chosen, when the window is
  minimized (also with **Lock when the window is minimized** off) and on lock. Also when a file
  dialog or **Settings** stays open meanwhile, here or over another window; so does a copied password.
- [ ] Choose any line of the notes and Copy value: all of the notes arrive in Notepad.
- [ ] Open website opens the default browser at the address. `example.com` opens
  as `https://example.com`. It is grey for `file:///C:/`, `mailto:` and an entry without an address.
- [ ] Choose a group with a subgroup: only its own entries show. Search for an entry of another group:
  it is found, and the status line says the whole database was searched. Clear the box: the group is
  back. Choose the recycle bin and search: only what is in it is found.
- [ ] Set 1100 MiB of Argon2 memory in another KeePass app, then unlock the file here. A question
  names the memory, with No as the default. After No nothing opens. After Yes it opens without typing the
  password again, and a second unlock does not ask. Repeat with a hardware key, Windows Hello and
  **Recover…**.
- [ ] Edit an entry, tick **Expires**, choose a date in the calendar with the mouse and then with
  the keyboard (F4, arrows). Escape closes only the calendar. After saving, Details says **Expires**
  or **Expired**, and another KeePass app shows the same time. Untick it: the date is gone.
- [ ] The sort button above the entries: sort by each order, and Reverse order. Restart: the order is remembered.
- [ ] Add an entry, change it, delete it. Undo three times and Redo three times; check the entry after
  each. Change the file in another app and press Ctrl+Z at once: the status says that nothing was
  undone, and the other change arrives.
- [ ] In the search box Ctrl+Z and Ctrl+C act on the typed text.
- [ ] Choose an entry in the recycle bin: Restore entry… puts it into the group you pick.
- [ ] With Narrator, each line of **Details**, the date box and the ticked lines of the sort menu are
  read out.

## Favorites, duplicates and the default user name

- [ ] Select an entry with tags and choose the star. It appears under **Favorites**, its
  other tags are unchanged, and the menu then says Remove from favorites. Another KeePass app shows
  the tag `Favorite`.
- [ ] Give an entry the tag `favourites` in another app: it is under Favorites here, and Remove from
  favorites takes that tag away.
- [ ] Add a tag to an entry on another device, then add the entry to favorites before the change is
  picked up: both tags are there.
- [ ] **Duplicate** in the entry's menu selects the copy, also with Favorites or a search active.
- [ ] Both commands are grey for an entry in the recycle bin, for a read-only file, while editing or
  locked, and in a copy opened with Recover….
- [ ] With Favorites selected, New entry goes into the top group and Rename… in the group menu is off.
- [ ] Set a default user name in Database settings…. New entry shows it. Cancel or lock at once: nothing
  is saved. Type a title and save: the user name is stored.

## Password health, import and export

Use a disposable database and a made-up export, such as a CSV file with the columns
`name,url,username,password` and two entries that share the password `password1`.

- [ ] Menu > Import… offers `.csv`, `.json` and `.1pux`. Choose the CSV file: the summary counts
  match the file, and Cancel changes nothing. Import again and choose Import: the group "Imported"
  holds the entries, and the status line says to delete the file. Reopen in another KeePass app.
- [ ] Import the same file again: the summary says that every entry is already here, and Import is off.
- [ ] Change the database on another device or in another program, then import before the change
  is picked up: both the change and the import are there, each once.
- [ ] Choose a text file and an encrypted Bitwarden export: each is refused in words, and nothing changes.
- [ ] Menu > Password health… lists the shared passwords next to each other with one set number, and
  the weak ones with a reason. Drag the window larger: the list grows. Use only the keyboard: arrows,
  Tab, Enter (Go to entry), Alt+D (Don't check this password), Escape.
- [ ] With Narrator, the list is announced as "Passwords to look at" and each line reads its title,
  user name and problem.
- [ ] Don't check this password: the list comes back with the entry under "Not checked", also after
  a lock and unlock. Check this password again undoes it.
- [ ] Press Win+L while the health list, the import summary, the export warning and each file dialog
  is open: the dialog closes and the window is locked.
- [ ] Menu > Export as CSV… warns first, and Enter on the warning cancels. Export under a new name
  and open the file in a text editor. Export to the same name again: refused, the file is unchanged.
- [ ] While locked, while editing, and in a copy opened with Recover…, the three commands are grey.
- [ ] At 150% scaling, no text or button in these dialogs is cut off.

## One program and the icon beside the clock

- [ ] **Second start.** With a database open, start VaultBadger from the Start menu: its window comes in front, also when it was
  minimized or hidden, and Task Manager shows one VaultBadger. Double-click another `.kdbx` in Explorer (**Open with**): a new
  window of the same program, in front. Double-click it again: the same window. A copy of the program in another folder starts on its own.
- [ ] **As administrator.** With VaultBadger running normally, start it as administrator: a program of its own, no waiting.
- [ ] **Hide.** Turn on **Keep running beside the clock**. The icon appears, sharp at 100, 150 and 200 percent and in the light and the dark
  taskbar. Close the window: it hides, one message says once that it still runs, and the browser still fills. After the idle time the icon is grey.
- [ ] **Icon.** Click, Win+B with the arrow keys and Enter, right click and the menu key. Narrator reads "VaultBadger: locked" or "unlocked".
  The menu closes with Escape and with a click elsewhere.
- [ ] **Unsaved work.** Type in a form and close: hidden and locked, and the form is in **Recover…**. Close during a slow save: the window
  goes when the save has ended.
- [ ] **Browser question while hidden.** Pair or fill with consent: the question appears on top and can be answered with the keyboard.
- [ ] **Quit** in the icon's menu with two databases and **Reopen the databases that were open**: both are back, locked, at the next start.
- [ ] **Explorer** ended and started again in Task Manager: the icon is back.
- [ ] **Start with Windows.** Turn it on (the other switch follows), sign out and in: only the icon, no window and no question. Open it: the
  focus is in the password box. Turn it off in Task Manager > Startup apps: Settings greys it out and says so.
- [ ] **Sign out and shut down** while hidden with an unlocked database: Windows does not wait for VaultBadger.

## Settings, recent files and several windows

Use two disposable synthetic databases.

- [ ] **Settings dialog.** Open **Menu > Settings…** (also Ctrl+,). Enter 0, 721,
  blank, text, 4 and 601 for the two numbers: each is refused inside the form.
  Set lock to 1 minute and the clipboard to 5 seconds, save, and check that
  the status line, the idle lock and the copy expiry follow. Tick **Never lock
  because of inactivity** and confirm nothing locks after several minutes
  (and the status line says so). Quit and restart: the choices remain.
- [ ] **Lock on minimize** off: minimizing no longer locks and the window
  restores correctly. On again: minimizing locks.
- [ ] **Settings file.** Look at `%LOCALAPPDATA%\KeePassZero\settings.json`: no
  password or key file name. Damage it (write garbage): the app starts with the
  defaults and the file becomes `settings.json.damaged` on the next change.
  Set `"version": 2` by hand: the app starts with defaults, says the file is
  from a newer version in Settings and leaves it unchanged. Add an unknown key
  to a valid file, change a setting, and confirm the key is still there.
- [ ] **Settings move.** With an old build's `%APPDATA%\KeePassZero\settings.json`
  (change a number in it first) and no `%LOCALAPPDATA%\KeePassZero\settings.json`,
  start the app: the number is kept, the new file exists and the old one is gone.
  Put a different old file back next to the new one and start again: the new file
  is used and the old one is untouched.
- [ ] **At start.** In Settings choose **Reopen the databases that were open**,
  save, open two synthetic databases (two windows) and quit with both open. Start:
  two windows, each locked and asking for credentials. Move one file away, quit
  and start: only the other reopens, no message. Close one window by hand, quit,
  start: only the one left open reopens. Switch **Remember recent database files**
  off, save and open Settings again: the choice greyed out with a reason, `open_databases` gone from the file.
  Choose **Show recent files**: the next start shows the recent list in one window.
  Put a path to a closed share (`\\\\192.0.2.1\\share\\a.kdbx`) in `open_databases` and start: the
  window appears at once (no network wait), the share is not reopened and the status line says
  network locations were skipped. Open a pending copy from **Recover…**, quit and start: it
  is not reopened.
- [ ] **Settings file edge cases (R20).** Put a damaged `%APPDATA%\KeePassZero\settings.json` next
  to no new file: the first window says the recent list was not carried over. Make a move whose
  delete fails (hold the old file open in another program), then close that program and
  start again: the old file is gone. Start two copies at the same moment with an old file:
  the settings are intact afterwards.
- [ ] **Recent files.** Open three databases: the unlock screen lists them
  newest first with name and folder. Choose one by double-click and by Enter.
  Move a listed file away and choose it: it is removed with a message. Open more
  than ten: only ten remain. Open a key file, a backup through **Recover…** and
  a new database: only databases appear. **Clear list** empties it.
  Switch **Remember recent database files** off: the list empties and stays
  empty after opening files; on again records again.
- [ ] **New window.** Press Ctrl+Shift+N (also **Menu > New window**): a second
  window opens, with no database. Ctrl+N in an unlocked window still makes a
  new entry. Open a different database in each. Edit in one and lock it: the
  other stays unlocked and keeps its search and selection. Let one go idle past
  the limit: only that one locks.
- [ ] **Same database twice.** Try to open the first window's database in the
  second, by Open, by the recent list, by a shortcut or hard link to the same
  file, and while the first is locked and while it is minimized: the first
  window comes forward (restored if minimized) and the second says so. Close
  the first window, then open the file in the second: allowed.
- [ ] **Close and quit.** Close a window with an unsaved edit: its draft is
  staged under **Recover…** like before and the other window is untouched. Close
  during a save: the save finishes first. Closing the last window ends the
  program (check Task Manager). Windows lock (Win+L), switching users and sleep
  lock both windows.
- [ ] **Clipboard with two windows.** Copy a password in each window in turn:
  locking the first never clears the second's copy, and each copy still expires
  on its own.
- [ ] **Dialogs over several windows.** With a dialog open in one window,
  note what the other does (its actions wait until the dialog closes) and that
  nothing is lost or locked wrongly afterwards.
- [ ] **Screen reader and scaling.** The menu, the recent list and the
  Settings form are announced with their labels at 150 percent scaling.
- [ ] **Two displays.** Drag the window to a display with another scale: text stays sharp, nothing is cut off, and a
  dialog opened there has the right size.
- [ ] **Menus on Windows 11** have round corners and a soft shadow, in light and dark mode, with no grey frame.
- [ ] **Backups to keep.** Set 2 and save a disposable database four times: Recover shows two previous versions.
- [ ] **Search also looks in hidden fields.** Off: a part of a password finds nothing. On: it finds the entry, and nothing
  shows where the text was.
- [ ] **List and Table.** Choose Table in the sort menu, sort by each heading in both directions, make the window
  narrow and wide again, restart: the choice stays.
- [ ] **Icon.** Choose another icon for an entry, save, undo and redo. Another KeePass app shows the same icon.

## Windows Hello quick unlock (D23)

Needs a Windows user with Windows Hello set up (PIN, fingerprint or face). The unit
tests cover the file format, expiry, removal and the DPAPI part; the key creation and
the real prompt were not exercised on a machine with Hello yet. Use a demo database.

- [ ] **First unlock.** Settings shows **Unlock with Windows Hello** on. Unlock a database
  with its password: a Hello prompt appears over the window (caption "Unlock VaultBadger")
  and, once confirmed, the status line says Hello can unlock for 7 days. The folder
  `%LOCALAPPDATA%\KeePassZero\quick` holds one `.bin` file with a hex name.
- [ ] **Quick unlock.** Lock (Ctrl+L). Choose the database again: **Unlock with Windows
  Hello** and **Forget Windows Hello** show and the first has focus. Enter, or the button,
  prompts and opens the database without typing; with an Argon2 database it is instant.
  Enter with the password box empty does the same.
- [ ] **Cancel.** Cancel the prompt: the status says to enter the password, the button is
  still there, the password unlocks normally.
- [ ] **Save and lock.** Edit and save, lock, quick unlock again: no second prompt at the save,
  one at the unlock, and it opens.
- [ ] **Another app saves.** Change the file with another KeePass app (same credentials), then
  quick unlock: it opens (the KDF may run once) and the next quick unlock works.
- [ ] **Master key.** Change the master key, save, lock: no Hello button (the file is gone);
  the password unlock asks for Hello again.
- [ ] **Hello reset.** In Windows settings remove and set up Hello again (or use a
  second Windows user): the Hello button fails once with the neutral line, then is gone.
- [ ] **Forget and Settings.** **Forget Windows Hello** removes the button and file. Switch the
  setting off: the folder is empty and no prompt appears after a password unlock.
- [ ] **Expiry.** Set the clock more than 7 days ahead (or edit nothing and wait): the button
  is not offered and the file is deleted when the database is chosen.
- [ ] **Not for hardware keys and recovery.** A database with a hardware key and a backup
  opened through **Recover…** get no prompt and no file.
- [ ] **Two databases, one key.** Quick unlock needs one Windows key shared by every database. Arm
  Hello for database A (password unlock, confirm the prompt) and for database B. Lock both. Quick
  unlock A: it opens. Now unlock B **with its password** (the password unlock checks that Hello is
  available; it must not touch the key), lock, and quick unlock A again: it still opens without
  re-arming. The key is never recreated while it exists (the code no longer overwrites it); a second
  copy of the program doing the same must not break A either.
- [ ] **Old files.** Leave a `.bin` file in `%LOCALAPPDATA%\KeePassZero\quick` of a database nobody
  opens and edit its time to the past, or leave a `.tmp-*` file older than ten minutes there: after the
  next program start both are gone (live files stay).
- [ ] **No Hello.** On a PC without Hello, nothing is asked or written; the setting does no harm.
- [ ] **Other user and PC.** Another Windows user, or the same file copied to another PC,
  cannot use the `.bin` file (DPAPI).

## Browser support (M8, D24)

Use a demo database. Start with the [VaultBadger extension](EXTENSION.md) in Brave,
Chrome and Firefox. For the optional KeePassXC-Browser checks choose **Set up** under
**Other extension** and include Edge and Firefox. Automated tests cover the pipe, the
prompts, the gate and the saves with a fake client. (Edge with the extension, unpacked, has been tried on
virtual PCs with ARM64 and x64: pair, fill, code, save, lock, unlock, generate.) Use a portable `VaultBadger.exe` with
`vaultbadger-proxy.exe` in the same folder.

- [ ] **VaultBadger.** Follow the setup guide. Check fingerprints, pairing,
  lookup, fill, codes on a second page, generation, save, update, locking and
  revocation. Test all three browsers with `node tests/extension/trial.mjs` and
  `http://localhost:17342/`. Enable passkeys, reload, create one, restart the
  desktop app, reopen the database and sign in. Keep the fixture running.
  Check for a verified signature. Disable the switch and reload. Check the
  browser takes over again. Verify an old panel refuses to fill after navigation.
- [ ] **Coexistence.** Register and remove each host independently. Check the
  other host, its pairing and any other browser using the same manifest.
- [ ] **Register with support off.** Start with a clean Brave profile and Browser support off.
  Choose **Register** beside **Brave and Chromium**. Check the off warning, separate extension
  instructions and **Connection registered**. No listener should start. Restart the app and check again.
- [ ] **Settings.** Turn on Browser support, quit and relaunch. Check that the setting is still on
  and the app is listening. With the helper missing, enabling support or launching with it enabled
  should explain the failure, turn support off and leave no listener.
- [ ] **Register with support on.** Check Chrome, Brave and Chromium, Edge and Firefox.
  The corresponding HKCU keys under Google\Chrome, Chromium, Microsoft\Edge and Mozilla should
  point to manifests naming this copy's proxy. A Beta 7 BraveSoftware key alone should leave
  **Register** available. Confirm that registration retires our legacy key and preserves another app's.
- [ ] **Extension.** Check each **Open store** link. Install KeePassXC-Browser in the chosen
  profile and restart the browser. Reopen Browser integration to check that a request has
  been answered. An empty pairing list should remain empty until pairing succeeds.
- [ ] **Wrong IDs.** If a browser says "access to the native messaging host is forbidden", the ids
  in `browser_manifest.rs` are wrong; note the real ones.
- [ ] **KeePassXC installed.** Status says "Connection registered for another program". Register asks and
  defaults to No; Yes replaces it; Remove afterwards removes ours and leaves KeePassXC's key alone if
  it is registered again.
- [ ] **Pair.** Unlock a database, click the extension's Connect: a question appears over that
  window: "Asked by: Unverified program" plus the file name on a second line (a browser from
  a signed installer shows its product name, for example "Google Chrome"; a catalog-signed or unsigned
  one is unverified), a fingerprint, a name box and Deny focused. Enter denies;
  Pair connects. Deny gives an error in the extension and stores nothing.
- [ ] **Fill.** On a site with a saved login: consent shows the site; Allow fills; Deny does not.
- [ ] **Passkeys.** Choose browser setup on a saved test passkey and enable passkeys
  in the paired extension. Sign in from the website with and without an account
  already chosen. Check the origin, connection and account. Test a wrong password,
  the right password, a key file, Deny, expiry and locking while the prompt is open.
  A phone QR offers browser setup first. The Store edition explains the limitation.
- [ ] **Create a passkey (D51).** With passkeys enabled in the paired extension,
  add one in the test site's security settings. Check the account and proposed
  login, deny once, then approve. Try a wrong master password.
  Reopen the file. The original password still works and the new passkey
  signs in without a phone. Try a new entry too. A failed save, a revoked
  pairing or an excluded credential must never report success to the site.
- [ ] **Save a login.** Submit a new login in the browser: consent (save), then the status says
  "Saved changes made from the browser" and the new entry is in the list under "Browser Passwords" and in
  the file after lock and reopen. The extension reconnects by itself afterwards (a save closes its connection).
  Use a real site: when the next page comes at once, as from a server on the same PC, the extension offers nothing.
- [ ] **One-time code.** An entry with a code on the site: consent (one-time code) and the code is filled.
- [ ] **Two windows.** Unlock two databases; the one last in front answers. Lock it: the
  extension reconnects to the other. Lock both: the extension says the database is not open.
- [ ] **Lock under a question.** Leave a consent open and press Ctrl+L, or let the idle time run out:
  the question closes as refused, the window locks.
- [ ] **Edit while the browser saves.** Open an entry for editing, save a login from the browser:
  the edit form is not disturbed; after Save both changes are in the file.
- [ ] **Closing.** Save a login in the browser, then at once close the window: no browser change is lost
  (reopen and check), no prompt stays open.
- [ ] **Another app changed the file.** Save a login in the browser while OneDrive or another program has
  just replaced the file: the status says merged and both changes are there.
- [ ] **Chrome with spaces in the path.** Run the program from a folder with spaces: Chrome starts the proxy.
- [ ] **Brave, Vivaldi, Chromium.** Register and connect. Repeat the [Brave passkey trial](work/done/windows-browser-setup.md) with the store-installed extension.
- [ ] **MSIX.** The Store edition has no browser support (D25); see "Store edition" below.

## Locking behind dialogs, the proxy and the portable layout (review fixes)

- [ ] **Lock behind a form.** Open **Edit** on an entry (or Generate password, New database, a
  question from the browser, a file dialog, a Yes/No box) and press Win+L: after unlocking Windows
  the window is locked and the dialog is gone. Same with suspend (close the lid or Sleep) and with
  the idle time (set it to 1 minute; do not touch anything): the dialog closes after a minute and the
  window locks at once, not a minute later.
- [ ] **Proxy owner.** With Browser support on, start `vaultbadger-proxy.exe` by hand from a command
  prompt of the same user: it waits for the browser (relays). Run VaultBadger as a different user
  with Browser support on and start the proxy as the first user: it must exit at once with
  "VaultBadger is not listening" (the pipe name is derived from each user's SID, so this needs the
  name forced with `--pipe` for the check).
- [ ] **Portable layout.** Download `vaultbadger-windows-<version>-<arch>.exe` and
  `vaultbadger-proxy-<version>-<arch>.exe` into one folder, verify both hashes against `SHA256SUMS`,
  and switch Browser support on: it starts without renaming anything. Remove the proxy file: the
  message says it is missing.
- [ ] **Quick back-and-forth saves.** Save the same database twice within a second a few times and
  open Recover: no `pending-*` copy is left behind and the status never says "Local checkpoint
  unavailable".

## Store edition (MSIX, D25)

Run these in an installed Store (or sideloaded MSIX) package and, for the cross-edition items, next to
the portable exe.

- [ ] **Browser support is unavailable.** Settings shows the Browser support line greyed out with
  "not available in the Microsoft Store version; the portable download from GitHub has it." File >
  Browser integration shows the same explanation in a message box instead of the dialog. No named
  pipe exists (`Get-ChildItem \\.\pipe\ | Where Name -like '*vaultbadger*'` is empty). A
  `"browser_support": true` copied into the package's settings.json is switched back off at the next launch.
- [ ] **Start with Windows is unavailable**: greyed out with the reason. **Keep running beside the clock** works.
- [ ] **Store guide.** At the first start of a fresh Store install, "About the Microsoft Store
  version" appears once, over the visible main window (OK closes it). Restart: it does not appear
  again (`store_guide_shown` is `true` in settings.json). Menu > "About the Store version..." opens
  it again. Locking the session (Win+L) while it is open closes it. In the portable exe there is no
  such menu item and no guide at any start.
- [ ] **Recover note.** After Recover... the status line ends with "Backups and drafts are kept inside
  the app and are removed if you uninstall it." The portable exe does not show that line.
- [ ] **Hello in both editions.** Turn Hello on in the Store edition and in the portable exe (each
  needs one password unlock). Quick unlock works in both. Turn Hello off in one: the other still
  quick-unlocks (the editions use different key names).
- [ ] **Both editions, one database.** Open the same database (outside both app folders) in both,
  edit different entries in each and save: the second save merges, neither edit is lost, and the
  file still opens in both.
- [ ] **Package data location.** Settings and Backups live under
  `%LOCALAPPDATA%\Packages\<package family>\LocalCache\Local\KeePassZero` (settings.json under
  `LocalCache\Roaming\KeePassZero`), not in the real `%LOCALAPPDATA%\KeePassZero` and
  `%APPDATA%\KeePassZero` of the portable edition.
- [ ] **Uninstall.** Remove the app (Settings > Apps) with a database kept elsewhere: the database
  file is byte-identical afterwards (compare hashes); only the package data is gone, which is why
  unsaved drafts must be recovered or exported first.
