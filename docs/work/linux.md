# Linux desktop

The [feasibility study](done/linux-feasibility.md) sets out the milestones.
The GTK 4 preview now edits existing databases on ARM64 and x86-64.
The [guide](../LINUX.md) covers builds and limitations. See D28 and D29 for the scope and dependency decisions.

## Reader milestone

- [x] Reuse the Rust vault and bounded reads. Open password, key-only and combined
      examples. Cancel stale unlocks, lock on demand and after inactivity, and
      listen for desktop lock and sleep notifications.
- [x] Browse groups, filter entries, mask passwords, copy fields and display
      time-based codes. Protect newer clipboard contents.
- [x] Produce local Type 2 AppImages, embed licences and notices, validate
      desktop files and check runtime hashes before packaging.
- [ ] Pass the [manual desktop checks](../LINUX-MANUAL-TESTS.md) on clean
      installations and real Wayland sessions. Confirm notification coverage
      across desktops and test file associations and icons after integration.

## Editor milestone

- [x] Share the desktop snapshot, merge, staging, comparison and recovery helpers.
- [x] Edit multiple entries in independent windows, add and delete entries, and
      create and rename groups. Confirm upgrades before replacing 3.1 databases.
- [x] Verify private encrypted drafts and on-disk replacements. Retain ten rolling
      backups per path and keep pending edits separate. Recover to a new file.
- [x] Rebuild both local AppImages and exercise the editor and recovery workflow.
- [ ] Complete the [manual editor checklist](../LINUX-MANUAL-TESTS.md). Use only
      disposable databases until desktop lock, storage and sync trials pass.

## Editor verification

Debian 13 with GTK 4.18.6 and Ubuntu 26.04 with GTK 4.22.4 ran on ARM64.
Both had development libraries. Tests used synthetic files and Xvfb.

- Both passed 612 regular release workspace tests, nine expensive fixtures and
  the doc-test command (six targets, no examples). External KeePassXC CLI
  checks skipped because the executable was absent. Linux workspace Clippy
  and formatting passed. The optional Win32 UI cannot pass strict dead-code
  linting on Linux. Debian passed 182 portable Windows tests three consecutive
  times after fixing a timing assumption in the sibling-change test.
- All 12 Linux tests passed three consecutive runs per system and once under
  x86-64 emulation. The GTK lifecycle test includes two simultaneous editors,
  recovery, a late save after lock, inaccessible storage and unavailable keys.
  Other tests cover backup rotation, history, key files, upgrade and subsequent
  save, merge, newer edits, missing and corrupt files, links and writer locks.
- Debian built both architectures with release optimization, LTO disabled
  and 16 codegen units. Packaging used squashfs-tools 4.6.1. Verified the
  output checksums and compared both embedded binaries and notices.
- On both systems, the ARM64 AppImage ran normally and in extract-and-run mode.
  On Debian QEMU extracted the x86-64 image using its runtime and ran the
  unpacked app. All five runs edited a disposable database, compared the
  backup to the original, locked with a draft open, unlocked the pending copy
  and exported it through the GTK dialog. The export matched byte for byte.
  Debian checked real clipboard expiry after 30 seconds and preservation of
  a newer copy on both architectures. Both static CLI proofs independently
  verified the edited database, backup, pending draft and recovered file.
- [OneDrive through UTM](done/linux-onedrive.md) and [independent Nextcloud
  clients](done/linux-nextcloud.md) passed with KeePassXC reads. The x86-64
  AppImage ran under Xvfb in extraction mode. [Graphical Nextcloud clients](done/linux-nextcloud-desktop.md)
  synced continuously across accounts. Native FUSE mounting, a clean desktop
  installation, actual suspend and Wayland remain open.

## Next milestones

1. Run the [OneDrive checks](../LINUX-MANUAL-TESTS.md#onedrive-and-late-changes)
   with independent clients. [Late, locked and closed-session merges](done/linux-sync.md)
   passed VM tests in the AppImage and [static terminal](static-terminal.md).
   Exercise crash recovery and multiple writers on real storage.
2. Before public packaging, settle minimum library versions, test on clean
   desktops, review all runtime and library redistribution materials (D28),
   and establish an authenticated release and update process.
3. Revisit Flatpak document access, hardware keys, browser integration and
   quick unlock separately. No direct storage service is part of this preview.
