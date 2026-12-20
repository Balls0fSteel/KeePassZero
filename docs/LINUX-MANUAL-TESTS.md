# Linux preview manual checklist

Use only disposable **synthetic** files. Pick the password, key-only,
combined and time-based code examples from the [fixture manifest](../tests/fixtures/MANIFEST.md).
Keep a second copy for comparison. Disable clipboard history and remote
clipboard sharing before testing. Avoid real passwords and personal paths in reports.

## First pass

- [ ] Follow the [launch steps](LINUX.md) on a clean desktop with GTK 4.10+
      and no development packages. Check both launch modes. Repeat on native
      Intel or AMD Linux, since the x86-64 build was tested under emulation.
- [ ] Open from the file manager and **Ctrl+O**. Try a path with spaces and
      non-ASCII characters. Cancel the picker and check that no secrets return.
- [ ] Try a wrong password, a wrong key, a corrupt copy and a missing file.
      Check that errors are useful and reveal no file path or secret.
      Unlock all three credential combinations. Change or remove the key file
      after typing a password. The typed password should stay masked and intact.
- [ ] Cancel a slow unlock, lock again and open another file. The cancelled
      database must never appear. Close the window during unlock and reopen.
- [ ] Check group membership, order, empty groups, long names, non-Latin
      text, expired entries and recycle-bin exclusion. Search for a username,
      URL and tag, then a password. A password alone must not match.
- [ ] Compare one-time codes against a trusted reader at a rollover. Copy a
      fresh code and a password into a temporary local field. Verify the
      clipboard clears after 30 seconds and immediately on lock or close.
      Copy unrelated text before expiry and make sure it survives.
- [ ] Try **Ctrl+L**, five minutes idle, desktop lock, session switch, suspend
      and resume. Check the first visible frame and the desktop overview.
      No unlocked details or usable stale clipboard item should return.
      Record the desktop and event if a lock signal is missed.
- [ ] Compare the database and key file byte for byte with their originals.
      Check that no save, backup or lock file appeared beside them.

## Desktop and provider coverage

- [ ] Test GNOME and KDE Plasma on Wayland, plus X11 where available.
      Verify keyboard-only operation, focus order, screen reader labels,
      dark and high-contrast themes and resizing at 100%, 150% and 200%.
      Check long codes at the narrowest size and scrolling on a small display.
- [ ] With dummy data only, enable a clipboard manager and check its history
      after expiry and lock. Record any retention and restore your settings.
- [ ] Open a fully downloaded synthetic copy from a synced folder. Change it
      from another device and let it sync. Lock and unlock to load the new
      snapshot. Confirm the reader never replaces a remote edit or touches a
      conflict copy. Try an unavailable offline file.
- [ ] On a machine without GTK 4.10 or without FUSE access, record the
      launch result. Extraction mode should cover missing FUSE only.

Report the build checksum, architecture, distribution, GTK version, desktop,
display server, steps and result. Keep any credentials, database filenames,
URLs, clipboard contents and personal identifiers out of reports.
