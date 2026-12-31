# Linux editor manual checklist

Use only disposable **synthetic** databases. Copy the fixtures out of the
repository before editing. The [manifest](../tests/fixtures/MANIFEST.md) lists
their test credentials. Keep a separate baseline and use a temporary local
folder for recovered files. Disable clipboard history and remote clipboard
sharing for the first pass.

For the static binary, start with the [terminal checklist](#static-cli-and-tui).
Run the [Nextcloud](#nextcloud) and [OneDrive](#onedrive-and-late-changes)
checks in both the AppImage and the static terminal editor.

Tried on virtual machines on 2026-12-29 (GNOME, KDE, Cinnamon, LXQt; the AppImage on six distributions); see the [record](work/done/test-round-2026-12.md).
The boxes stay open for a real computer: suspend, several screens, a YubiKey, Orca by ear.

## Desktop sessions

- [ ] Open two disposable databases through the file manager or AppImage.
      Choose different groups and entries. Test Ctrl+L, screen lock and quit.
      Unlock each file and check its own group and entry return, search is
      empty and secrets are masked. Repeat with One-time codes.

## Priority 1 · Save and recover

- [ ] Follow the [launch steps](LINUX.md). Open a disposable password database.
      Double-click one entry and use **Ctrl+E** on a different entry. Resize
      both editors. Save in reverse order with **Ctrl+S** and the Save button.
      Check that each edit survives and that each password stays masked.
- [ ] **QR Code or Setup Link…** Choose an image, then paste a screenshot under X11 and Wayland.
      Compare a synthetic authenticator preview. For your own live browser request,
      show the QR for a nearby phone. Check that locking closes it without saving anything.
- [ ] Change username, URL and multiline notes without touching the password.
      Then replace the password. Reopen after every save in VaultBadger and
      an independent KeePass reader. Compare the changed fields, history,
      protected custom fields, attachments, tags, references and one-time codes.
- [ ] Try an explicit **Remove the password** and check it persists. Try
      **Cancel** and **Discard** after a different change and verify nothing was written.
      Create a subgroup, rename it with **F2**, add an entry with **Ctrl+N**
      and check the parent. Cancel a deletion, then confirm one. Check the
      recycle bin in a second reader when it is enabled.
- [ ] Repeat with a key file alone and with both credentials. Check that the
      combined file still requires both. On KDBX 3.1, decline the upgrade first.
      Check the source bytes are unchanged. Confirm the upgrade to 4.1,
      save again, then inspect the original 3.1 backup.
- [ ] Press **Ctrl+R**. Pick a backup, try a wrong password, then unlock it.
      Check that editing is unavailable. Use **Save a Copy** and choose an
      existing disposable filename. Even after any system overwrite prompt
      the existing file must remain untouched. Pick a fresh name, open it in a
      second reader and compare with the baseline. Verify the source is unchanged.
- [ ] Make an unsaved change and close the editor with **Cancel** and **Keep a
      Draft**. Repeat with **Alt+F4**, **Ctrl+L**, idle lock and quitting the main window.
      Reopen **Recover**, refresh if necessary and inspect each pending draft.
      The original should be unchanged. Multiple editors produce separate
      drafts. Verify ordinary backup rotation leaves pending drafts alone.
- [ ] Start saving, immediately lock or quit and then reopen. A submitted save
      can finish while locked. The app must stay locked until authenticated.
      Verify the saved file or a recoverable draft before proceeding.

## Priority 2 · Failure and sync tests

- [ ] In a disposable account or test VM, use a read-only database, a moved
      database and a folder that forbids replacement. Save an edit. Check
      that the original stays intact and a pending copy opens in Recover.
- [ ] With disposable storage only, deny access to the recovery directory.
      A normal save must stop before replacement. Restore access and retry.
      Revoke access again and lock during editing. No editor may stay unlocked
      even when the draft cannot be encrypted or stored.
- [ ] Use **two copies of the app** on the same local file. Add an entry in
      one instance, save, then edit another entry in the older instance.
      Confirm both changes, and check the backup contains the first writer's
      revision. Repeat with conflicting changes to the same entry. Inspect
      history, backup and any pending copy before accepting the result.
- [ ] Use an offline-available synthetic file in a synced folder. Change it on
      another device while editing. Allow sync to finish before saving locally.
      Check the merge or pending-copy warning. Try a renamed file, an unrelated
      replacement and a conflict copy. No unrelated file may be overwritten.
      Continue with the two-device checks below.
- [ ] On a disposable small volume, try insufficient space and interruption
      during save. Open the surviving file and check recovery. A process killed
      before staging may have no draft. Never test this on the system volume.

## Nextcloud

### Passed with independent sync clients

The [test report](work/done/linux-nextcloud.md) covers a private server,
three Linux machines with separate sync journals and the real Nextcloud
desktop sync command. Each sync pass ran on demand.

- [x] Reconnect divergent offline writers with the library open, locked
      and closed. Try a wrong password, then unlock correctly. Verify the
      original conflict files, backups and combined database.
- [x] Save a GTK form after another revision arrives. Discard a terminal
      form in a separate run. Recover an offline change from a genuine
      conflict copy with no prior local checkpoint.
- [x] Race three uploads. Check protected field history, an entry move
      alongside a field edit, and a newer deletion versus an older edit.
      Verify a database requiring both a password and a separate key file.
- [x] Interrupt an attachment download, confirm the prior file is intact,
      retry and compare the extracted attachment byte for byte.
- [x] Receive a rename, deletion, damaged database, different database with
      the same password and changed master password. Verify automatic locking
      and restore the old checkpoint to a new path without changing the source.
- [x] Restore from Nextcloud trash and version history. Confirm that a client
      still open at the original path can merge newer edits back into a rollback.
- [x] Check that two extra sync passes leave all 20 server ETags and local
      file hashes unchanged. Compare with a fresh fourth client download.

### Passed with the graphical Nextcloud client

The [continuous sync trials](work/done/linux-nextcloud-desktop.md) used
three Linux desktops, three accounts and folders with different permissions.

- [x] Verify automatic uploads and downloads in both directions. Check
      changes during GTK editing and after locking, then restart the sync
      apps and a whole desktop session without a new browser login.
- [x] Disconnect one client, edit on both sides, then reconnect with the
      editor open, locked or closed. Keep each original conflict copy and
      compare the merged download in KeePassXC.
- [x] Test tray icons and a conflict notification. With the client in
      German, recover an edit from its conflict file without a checkpoint.
- [x] Confirm the private control file stays private. Grant and withdraw
      edit rights, including during an edit and while offline. Recover a
      pending edit to a separate file and verify the server stayed unchanged.
- [x] Revoke a folder share and check automatic locking, local checkpoint
      recovery and loss of further updates. Share it again and edit both ways.
- [x] Pause three sync processes, edit one shared file from all three
      accounts and resume together. Verify each addition appears once
      and each earlier branch remains recoverable.

### Still to test on your desktop

Use a disposable folder and synthetic data throughout. Keep key files and
recovery folders outside sync.

- [ ] On your usual desktop, check tray status and notification visibility
      with your language, display server and notification settings. Check
      your actual conflict filenames and keep all copies until verified.
- [ ] Disconnect one device and edit on both. Try real sleep and wake,
      OS screen lock and reboot. Check that the editor locks, the keyring
      reconnects and each edit appears once in an independent server download.
- [ ] With your normal sync settings, change read-only access and wait for
      the new permissions to reach the local file. Confirm an offline edit
      remains recoverable before discarding any copy. See the [sharing notes](LINUX.md#nextcloud-shared-folders).
- [ ] For an intentional rollback, close every editor and download an older
      revision to a **new path outside sync**. Confirm that it stays separate
      and the active primary on the server is unchanged.

## OneDrive and late changes

### Passed with one OneDrive client

Debian and Ubuntu shared one test folder through UTM VirtFS. Both used the
Mac's OneDrive client. [Trial details and remount steps](work/done/linux-onedrive.md).

- [x] Save through the CLI, GTK AppImage and TUI. Check OneDrive upload
      status and compare the files byte for byte after making them
      online-only and downloading them again on the Mac.
- [x] From the other VM, replace the primary after saving, then add a
      manually named conflict copy. Verify automatic merging, the local
      backup and the untouched sibling in both editors.
- [x] Replace the primary while locked and again after quitting. Check that
      reconciliation waits for unlock. Verify all five edits exactly once
      with KeePassXC and reopen the restored results in both guests.
- [x] Try a CLI edit on an online-only file. Both guests refused the write
      and the original bytes survived. **Download files on the Mac first.**
      A guest read through VirtFS did not trigger a download.

### Passed on three independent Linux machines

- [x] Run the [three-client test](work/done/linux-replicas.md) with separate
      disks and recovery directories. Rotate the open, locked and closed roles.
      Keep both pre-merge revisions, accept duplicate and stale copies, leave
      damaged copies untouched and reopen the complete file without rewriting.
      The harness controlled delivery over SSH.

### Still to test with independent OneDrive clients

Two VMs sharing a folder see each other's writes directly. They cannot
test delivery between separate OneDrive caches or force a provider-generated
conflict. Check those behaviors on two separately synced devices.

Use a **new disposable folder** with two independent sync clients and a
fully downloaded KDBX 4 test database. Keep an untouched baseline outside
the folder. Start both devices from the same file. Give each device its
own private local recovery directory. Save a separate copy of each revision
before resuming sync. [Expected behavior](LINUX.md#automatic-merging-and-onedrive).

- [ ] **After saving.** Pause sync. Add a different entry on each device.
      Save locally and leave the library open. Resume transfers so the other
      revision arrives last. After it settles, wait up to 40 seconds without
      saving or reopening. Both entries must appear. Check that the combined
      file syncs back and that updates stop once the devices agree.
- [ ] **While editing.** Let another revision arrive with a local form open.
      The typed values must stay intact. Try Save and, in a separate run,
      close the editor. Verify the merged file or review the pending copy.
      Repeat with changes to the same entry and a remote deletion. Compare
      history, backup and earlier local revision before accepting the result.
- [ ] **Locked.** Save a new local edit and lock with **Ctrl+L**. Deliver an
      independent revision. The screen must stay locked. Try a wrong password
      first. Only the successful unlock should reconcile both changes. Lock
      during a slow refresh and confirm no late result unlocks the screen.
- [ ] **Closed.** Quit after saving, deliver a different revision, relaunch
      and unlock the same path. Verify both edits and the incoming backup.
      Quit and reopen again. Check that the file is unchanged. Repeat with
      GTK saving and the TUI reopening, then swap roles.
- [ ] **Real conflict copy.** Let OneDrive create a sibling by reconnecting
      divergent offline edits. Record only the anonymized filename pattern.
      Verify that a recognized copy contributes its changes exactly once,
      stays intact and can be reopened. Change the sibling again and repeat.
      Compare custom device names and numbered copies manually.
- [ ] **Failure cases.** Try an online-only file, a rename gap, an unrelated
      same-password database, a new master password and a damaged sibling.
      Check warnings and confirm no unrelated file was replaced. If the
      primary disappears, use **Ctrl+R** to inspect **Checkpoint**, then
      restore to a fresh path with **Save a Copy** or **x** in the TUI.
- [ ] **Independent verification.** After each trial use a separate KeePass
      reader on a copy. Compare fields, protected data, attachments, groups,
      history and codes. Check that both the previous local revision and
      incoming revision are recoverable when they differed. Keep originals
      until all devices agree.

## Priority 3 · Desktop acceptance

- [ ] Test a clean native Intel or AMD installation and an ARM64 desktop with
      GTK 4.10+ and no development packages. Check normal and extraction modes,
      file-manager launch, **Ctrl+O**, picker cancellation and non-ASCII paths.
- [ ] Try GNOME and KDE Plasma on Wayland, plus X11 if available. Check keyboard
      navigation, screen readers, dark and high-contrast themes and resizing at
      100%, 150% and 200%. Check long codes and notes at minimum window size.
- [ ] Search for a title, username, URL and tag, then a password. Passwords
      alone must not match. Check empty groups and recycle-bin exclusion.
- [ ] Compare time-based codes across a rollover. Copy a dummy password and
      verify expiry after 30 seconds and clearing on lock or quit. A newer
      clipboard item from another app must survive. With dummy data only,
      check clipboard-manager history separately and restore your settings.
      Type in the search field and press **Ctrl+Delete** and **Ctrl+Z**: only its text
      may change. In the list the same keys delete the entry and bring it back.
- [ ] Check desktop lock, session switch, suspend, resume and five minutes of
      inactivity. Inspect the first visible frame and the desktop overview.
      No unlocked details or stale clipboard item should return.

### Look and feel

- [ ] Switch GNOME and KDE between light and dark while the app is open. It follows. The
      choices Light and Dark in Preferences stay.
- [ ] Choose files for opening, key files, attachments, import and export with the
      desktop's own dialog. The tests set the paths themselves.
- [ ] Build the AppImage and turn browser integration on from it.

### Browser integration

Use a synthetic KDBX 4 copy and a test account. See the [extension checks](work/done/desktop-passkey-sign-in.md)
for the Firefox sign-in test on X11.

- [ ] Firefox and one Chromium browser from distribution packages: turn the
      feature on, restart the browser, connect, compare the fingerprint in both
      places, pair. Fill a login and a one-time code. Save a new login and an
      updated password, then reopen the file in another app and find both.
- [ ] **Passkeys.** On an entry with a registered test passkey, open **Browser
      Integration…**. Enable passkeys in the paired extension. Test sign-in with
      one account and with several, then with the wrong password, a denied request
      and while locking. Repeat on Wayland. A phone QR should offer setup first.
- [ ] **Create a passkey (D51).** With passkeys enabled in the paired extension,
      add one in the test site's security settings. Check the account and proposed
      login, deny once, then approve. Try a wrong master password.
      Reopen the file. The original password still works and the new passkey
      signs in without a phone. Try a new entry too. A failed save, a revoked
      pairing or an excluded credential must never report success to the site.
- [ ] After each save, and after locking and unlocking, the extension connects
      again by itself or with its reload button. Note which.
- [ ] Deny a request, close the question, let one run out, and lock while one is
      open. Nothing is filled and no question stays.
- [ ] The question comes to the front, or asks for attention, on GNOME and KDE
      Wayland while the browser is in front.
- [ ] With KeePassXC set up in one browser: its file stays until **Use
      VaultBadger…** is confirmed. Turn the feature off. KeePassXC works again.
- [ ] Two databases in two windows, and in two processes: the one used last
      answers. Close it. The other one answers within a few seconds.
- [ ] AppImage: pair, quit, move the file, start it again. The browser connects.
- [ ] A Flatpak and a Snap browser do not connect, and the window says why.
- [ ] Turn the feature off. No file of VaultBadger stays in the browser folders.

### Hardware key

The tests use a simulated key. No real key has been tried on Linux.
Use a synthetic copy made in KeePassXC with a spare YubiKey, with touch required.

- [ ] Add a key with **Change Master Key…**, keep it with a new password, replace it with a
      second key, remove it. KeePassXC opens each result.
- [ ] Between two saves put another YubiKey in: the save is refused, twice. Put the first
      one back: it works.
- [ ] Unlock with slot 2 and with slot 1. A wrong slot, no key and two keys
      each give their own message.
- [ ] Without the udev rules the message about access appears. After
      installing the package and plugging the key in again it opens.
- [ ] Cancel while the key blinks, then unlock again at once.
- [ ] Edit and save with a touch. Open the result in KeePassXC with the key.
- [ ] Do not touch the key during a save: the change stays, and a second try
      works. Unplug and replug the key between opening and saving.
- [ ] Lock while a save waits, once with and once without a touch. The change is
      in the file or in Recover, and the copy in Recover opens with the key.
- [ ] Save in KeePassXC while the database is open here, then touch the key when
      the status line asks. Both changes are there.

Record build checksum, architecture, distribution, GTK version, desktop,
display server, steps and outcome. Keep secrets, database names, paths,
URLs, clipboard contents and personal identifiers out of reports.

## Static CLI and TUI

Use the [terminal guide](LINUX-TERMINAL.md) and synthetic copies only. The
automated runs cover ARM64, native and emulated x86-64, private terminals,
SSH, GNU Screen and empty-root tests. These checks cover what remains.

- [x] **Native x86-64.** Verify the build digest and exercise CLI commands
      and interactive editing on Debian 13, Ubuntu 24.04 and Ubuntu 26.04.
- [ ] **Physical display and keyboard.** Try a real Linux virtual
      console and your everyday terminal on ARM64 and x86-64. Check readable
      contrast, function keys, Unicode, narrow windows and resizing mid-edit.
- [ ] **Prompts and scripts.** Create a disposable database with the CLI.
      Try fast paste, repeated prompts, a mismatch and Ctrl+C. No password
      may echo. Verify that echo and cursor return on exit. Check your
      normal stdin workflow with dummy data. A redirected TUI must refuse.
- [ ] **Privacy.** Try password-only, key-only and combined credentials.
      Search by tag and by a dummy password. The latter must not match by
      password alone. Compare a code across rollover. Reveal with **p/t**,
      check hiding, then lock with **Ctrl+L**. Check scrollback, your SSH
      client and multiplexer history. Never use a real secret for this test.
- [ ] **Job control.** Edit notes with a multiline paste and check its lines. Suspend with
      **Ctrl+Z**, resume with `fg` and confirm the first frame is locked.
      Check the draft in **Ctrl+R**. Repeat over your usual SSH connection.
      Lock before detaching, sleeping or switching sessions. Check the effect
      of a dropped connection separately. Forced termination can lose a draft.
- [ ] **Round trip.** Change a protected field, preserve a different one,
      rename a group and try discard and deletion. Check fields, history,
      attachments and codes in another KeePass app. Decline a 3.1 upgrade,
      verify the file is unchanged, then accept and save a second change.
- [ ] **Mixed clients.** Use GTK and the terminal on the same synced test
      copy with the same private state directory. Save different entries,
      then conflicting edits. Check the previous revision, pending copy and
      history. Inspect the terminal draft in GTK and a GTK backup in the TUI.
      Try **x** to an existing path, then a new one. Verify the original and
      exported files independently. Check automatic refresh while browsing.
- [ ] **Failure handling.** Repeat the small disposable volume and offline
      provider trials above. Confirm the editor never reports a failed save
      as successful. Verify the file and inspect recovery before retrying.

Report only the build checksum, architecture, distribution, terminal type,
dimensions and sanitized result. Keep terminal captures private.
