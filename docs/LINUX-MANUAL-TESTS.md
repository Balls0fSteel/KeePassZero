# Linux editor manual checklist

Use only disposable **synthetic** databases. Copy the fixtures out of the
repository before editing. The [manifest](../tests/fixtures/MANIFEST.md) lists
their test credentials. Keep a separate baseline and use a temporary local
folder for recovered files. Disable clipboard history and remote clipboard
sharing for the first pass.

For the static binary, start with the [terminal checklist](#static-cli-and-tui).
The other sections cover the GTK AppImage and shared storage behavior.

## Priority 1 · Save and recover

- [ ] Follow the [launch steps](LINUX.md). Open a disposable password database.
      Double-click one entry and use **Ctrl+E** on a different entry. Resize
      both editors. Save in reverse order with **Ctrl+S** and the Save button.
      Check that each edit survives and that each password stays masked.
- [ ] Change username, URL and multiline notes without touching the password.
      Then replace the password. Reopen after every save in KeePassZero and
      an independent KeePass reader. Compare the changed fields, history,
      protected custom fields, attachments, tags, references and one-time codes.
- [ ] Try an explicit **Clear existing value** and check it persists. Try
      **Discard** after a different change and verify nothing was written.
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
- [ ] Make an unsaved change and close the editor with its title-bar close
      button. Repeat with **Ctrl+L**, idle lock and quitting the main window.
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
      For changes arriving **after** save, lock and unlock to reload.
- [ ] On a disposable small volume, try insufficient space and interruption
      during save. Open the surviving file and check recovery. A process killed
      before staging may have no draft. Never test this on the system volume.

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
- [ ] Check desktop lock, session switch, suspend, resume and five minutes of
      inactivity. Inspect the first visible frame and the desktop overview.
      No unlocked details or stale clipboard item should return.

Record build checksum, architecture, distribution, GTK version, desktop,
display server, steps and outcome. Keep secrets, database names, paths,
URLs, clipboard contents and personal identifiers out of reports.

## Static CLI and TUI

Use the [terminal guide](LINUX-TERMINAL.md) and synthetic copies only. The
automated runs cover ARM64 in two VMs, emulated x86-64, private terminals,
SSH, GNU Screen and empty-root tests. These checks cover what remains.

- [ ] **Native hardware.** On Intel or AMD Linux verify the checksums, then run
      `--help`, `verify` and `tui` without GTK installed. Try a real Linux virtual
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
- [ ] **Job control.** Edit notes with a multiline paste. Suspend with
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
      exported files independently. Reopen to see late provider changes.
- [ ] **Failure handling.** Repeat the small disposable volume and offline
      provider trials above. Confirm the editor never reports a failed save
      as successful. Verify the file and inspect recovery before retrying.

Report only the build checksum, architecture, distribution, terminal type,
dimensions and sanitized result. Keep terminal captures private.
