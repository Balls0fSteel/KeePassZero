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
  afterwards. Repeat after another app saves a different edit first.
  Compare both versions. Never discard either until reconciled.
- [ ] In an isolated test profile only, deny creation in the [backup
  folder](WINDOWS.md#recovery) while leaving another NTFS folder writable.
  Save. Expect a locked window and an encrypted draft in memory. Cancel
  the export, decline discard on exit, then export and verify. Restore
  permissions. Skip this check if the profile contains any real data.

## OneDrive first

- [ ] Sync a fresh synthetic duplicate, make it available offline, edit
  on Windows and wait for sync. Open on a second device. Reverse the
  direction and verify both entries. Repeat after downloading an online-only file.
- [ ] Leave an unsaved Windows edit open. Change the same entry elsewhere.
  Wait for that revision to reach the Windows disk before saving. Expect
  the incoming version and a recoverable pending edit. Compare in KeePassXC.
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
  fields and a pending copy for changed edits. Treat **Still unlocked**
  as a failure. Stay with the machine until you retry or cancel and lock.
