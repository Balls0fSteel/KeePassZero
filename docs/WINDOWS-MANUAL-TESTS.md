# Windows preview manual checklist

Use only disposable copies. Start with the [fast file](../tests/fixtures/k40_aeskdf10_aes_pw.kdbx)
and [codes and references](../tests/fixtures/gen_k41_chacha20_argon2id_pw_otp_refs.kdbx)
in a fresh local NTFS folder outside the repository. The [manifest](../tests/fixtures/MANIFEST.md)
lists test credentials, key files and legacy samples. Keep one untouched copy.
Record build, architecture, Windows and provider versions, pass/fail and the
step where behavior differed. Omit personal details, paths and field values.
Stop on any unexpected overwrite or missing recovery copy.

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

If the provider creates a separately named conflict copy, keep both files
and record that result separately. Only the original path is monitored.
Changes arriving while locked or closed require checking on reopen.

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
  desktop folder. No provider sign-in is needed inside KeePassZero.

## Desktop behavior

- [ ] Resize and change display scaling. Check Tab, Shift+Tab, Enter,
  arrow keys, high contrast and Narrator in browse, edit and recovery.
  Check long names and that warnings and action buttons remain visible.
- [ ] Copy synthetic values. Check 30-second expiry, lock and exit. Replace
  the clipboard text before expiry and confirm the replacement survives.
  Check Win+V and clipboard sync on a test account.
- [ ] Try sleep, Windows lock, switching accounts and five minutes idle
  during browsing, unlock and editing. Expect a fresh unlock, cleared
  fields and a pending copy for changed edits. If **Draft may be lost**
  appears, confirm the editor is locked, check the last saved file and
  inspect **Recover…**. Record any visible secrets or automatic reopening
  as a failure.
