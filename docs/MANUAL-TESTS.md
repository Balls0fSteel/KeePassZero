# KeePassZero for Mac 1.0 manual checklist

Record the build, macOS version, provider version, date and result for each row.
Mark blocked checks separately. Keep account names, passwords, paths, URLs,
screenshots of personal data and actual databases out of reports.

## First session • local copies only

- [ ] **Signing.** If macOS asks for the signing keychain, unlock it locally for
  the expected Xcode build. Never send the password in chat. Use the latest
  team-signed build for AutoFill and Touch ID. An ad-hoc build can test local
  files but uses its own container. Keep the two sets of backups separate.
- [ ] **Prepare.** In Finder duplicate the [fast database](../tests/fixtures/k40_aeskdf10_aes_pw.kdbx)
  and [codes database](../tests/fixtures/gen_k41_chacha20_argon2id_pw_otp_refs.kdbx)
  into a fresh test folder outside the repo. Use the synthetic credentials in
  the [fixture manifest](../tests/fixtures/MANIFEST.md). Keep backups enabled.
- [ ] **Open and lock.** Open both copies, try an incorrect key, then unlock.
  Opening the same file selects its existing tab. Quit and reopen. Tabs return
  locked. Disable recents and verify they no longer return.
- [ ] **Edit.** Create an entry and group, move the entry, undo and redo. Change
  a generated password twice, inspect history and restore a version. Edit tags,
  custom fields and icons. Reopen in KeePassXC and check protected values.
- [ ] **Attachments.** Add and export a small file. Select it again alongside
  another file. Expect a duplicate warning, no partial addition and the original
  intact. Cancel the picker and check that nothing changed.
- [ ] **Backups.** Save twice, then use Settings → General → Saving → Recover a
  Backup. Export the earlier version to an empty folder. Open it separately in
  KeePassXC. Check its history and attachment. Export again to the same folder.
  The existing copy must survive. See [recovery instructions](MAC-GUIDE.md).
- [ ] **Failed save.** Turn off auto-save on a disposable copy. Edit, move the
  file away, then lock immediately. Put it back and unlock. Merge the kept
  changes, reopen in KeePassXC and confirm the edit survived. Restore auto-save.
- [ ] **Compatibility.** Create a database with a key file. Change the master
  key and verify the previous key fails on the new file and still opens the old
  backup. A 3.1 copy must ask before upgrading. Check custom icons, additional
  URLs, favourites and passkeys after a round trip through desktop KeePassXC.

## OneDrive first • two independent clients

Use fresh synthetic copies on each trial. A VM sharing the host folder does
not exercise a provider. Wait for the provider to finish uploading separately
from the app's local save. Follow the [full trial](work/mac-daily-use.md#provider-trial).

- [ ] Download an online-only file, pin it, restart and unlock offline. Evict it
  and confirm neither the app nor AutoFill replaces an unavailable database.
- [ ] Pause one client. Make distinct edits on both, lock, reconnect, wait and
  reopen on both devices and in KeePassXC. Both edits survive. Reverse the order.
- [ ] Edit the same entry on both clients, then repeat with edit versus delete.
  Locate both versions in history, recycle bin, backups or provider conflict
  copies. No unexplained loss, repeated saves or silent overwrite.
- [ ] Rename the file, restart the provider during a save, then recover a separate
  copy. Confirm bookmarks work or prompt to reselect. Check offline edits again.
- [ ] Repeat on Google Drive.
- [ ] Repeat on Dropbox.
- [ ] Repeat on iCloud Drive with two devices.
- [ ] Repeat on Nextcloud once the isolated server and client are ready.

## Real macOS interactions

- [ ] Check Command-F, Command-G and Shift-Command-G, including scrolling and
  wraparound. Test keyboard-only navigation, VoiceOver labels, light and dark
  appearance, large text, reduced transparency and screen capture protection.
- [ ] Copy a synthetic password. Wait for expiry. Repeat after copying unrelated
  text and confirm the unrelated text stays. Check quit, clipboard manager and
  Universal Clipboard behavior with synthetic data only.
- [ ] Confirm lock on sleep, screen lock, screen saver, user switch and configured
  idle timeout. Check Command-L, lock all and quit immediately after an edit.
- [ ] Enable KeePassZero in System Settings → General → AutoFill & Passwords.
  Open each test copy once in the signed app. Fill a test password and one-time
  code in Safari and another app. After restarting, repeat before launching
  KeePassZero. Check Cancel and turning suggestions on and back off.
- [ ] Register and sign in with a disposable passkey. Sign in from KeePassXC and
  repeat in reverse. Check cancellation, duplicate registration, read-only
  database refusal and the AutoFill backup in Settings.
- [ ] **Touch ID tester.** Enable in the signed app. Test cancellation, fallback,
  expiry, unlock in both processes, a passkey save and a master-key change.
  Confirm the old quick-unlock state cannot unlock changed credentials.
- [ ] **Personal trial.** Only after local recovery, locking, OneDrive and daily
  sign-in pass, use a separate private copy with an independent backup. Edit,
  lock, reopen and inspect history. Stop on any loss, recovery failure or
  failure to lock. Preserve every copy and pause further edits.

Detailed cases for [navigation](work/m4-mac-read.md#hand-checks-for-the-owner),
[editing](work/m5-mac-edit.md#hand-checks-for-the-owner) and
[AutoFill](work/m6-autofill.md#hand-checks-for-the-owner) supplement this list.
The early read-only and build instructions in M4 describe an older build.

## Later • only when the corresponding build is available

- [ ] **M7.** With a real YubiKey, open a KeePassXC-protected test file, edit,
  save and reopen there. Check unplug, touch cancellation and wrong key.
- [ ] **M8.** In Chrome and Firefox use the unmodified KeePassXC-Browser extension.
  Pair, deny and allow a site, fill, save, revoke, restart and check that existing
  KeePassXC pairing still works. Refusing folder access must be recoverable.
- [ ] **TestFlight.** Clean install and upgrade on separate test accounts. Recheck
  icon, version, settings, recent-file permissions, backup recovery, AutoFill
  registration, offline use and opening a file in KeePassXC after the upgrade.
