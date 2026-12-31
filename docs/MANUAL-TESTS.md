# VaultBadger for Mac 1.0 manual checklist

Record the build, macOS version, provider version, date and result for each row.
Mark blocked checks separately. Keep account names, passwords, paths, URLs,
screenshots of personal data and actual databases out of reports.

Tried in a virtual machine on 2026-12-29 with an unsigned build; see the [record](work/done/test-round-2026-12.md). The boxes stay open for a signed build on a real
Mac: Touch ID, AutoFill, the browser helper, cloud folders, VoiceOver by ear.

## First session • local copies only

- [ ] **Signing.** If macOS asks for the signing keychain, unlock it locally for
  the expected Xcode build. Never send the password in chat. Use the latest
  team-signed build for AutoFill and Touch ID. An ad-hoc build can test local
  files but uses its own container. Keep the two sets of backups separate.
- [ ] **Prepare.** In Finder duplicate the [fast database](../tests/fixtures/k40_aeskdf10_aes_pw.kdbx)
  and [codes database](../tests/fixtures/gen_k41_chacha20_argon2id_pw_otp_refs.kdbx)
  into a fresh test folder outside the repo. Use the synthetic credentials in
  the [fixture manifest](../tests/fixtures/MANIFEST.md). Keep backups enabled.
- [ ] **Finder.** Quit the app. Use **Open With → VaultBadger** on one copy.
  Confirm its unlock screen appears. Open both copies together from Finder
  while running and check there is one tab per file. Reopen the first with
  an edit in progress and verify the draft survives. Close a tab that is still locked and open its file again:
  the unlock page comes back. If you choose VaultBadger
  as the [default app](MAC-GUIDE.md#open-edit-and-lock), test double-click too.
- [ ] **Open and lock.** Open both copies, try an incorrect key, then unlock.
  Opening the same file selects its existing tab. Quit and reopen. Tabs return
  locked. Disable recents and verify they no longer return.
- [ ] **Edit.** Create an entry and group, move the entry, undo and redo. Change
  a generated password twice, inspect history and restore a version. Edit tags,
  custom fields and icons. Reopen in KeePassXC and check protected values.
- [ ] **Resume.** Expand two branches, select a nested group and an entry,
  lock the screen, then unlock the database. Repeat after quitting. Check
  that the same branches, group and entry return with passwords masked.
  Open a second copy and verify it remembers its own selection.
- [ ] **Search.** Press Command-F, type, drag both dividers and resize the
  window. The field stays on top of the entry list. Down goes into the list, Escape clears the text.
- [ ] **Window height.** On the next build, drag the bottom edge up and down
  on the welcome screen, while locked, after unlocking and with multiple tabs.
  Try a short window with hardware key options expanded. Scroll to Unlock.
- [ ] **Two editors.** Double-click one entry and press Command-E on another.
  Position them side by side. Change both, browse the main table and reopen the
  first entry. Its original draft should return. Save one with Command-S and
  cancel the other. Reopen the database and verify only the saved change.
- [ ] **Closing and locking.** Try Command-W, closing the database tab,
  Command-L and quitting with a changed draft. Test Cancel, Save and Discard.
  With disposable edits, trigger an automatic lock. All editor windows must
  close, including minimized ones, and stay closed after unlocking.
- [ ] **One-time codes.** Narrow the detail pane. Check that the entire code
  stays on one line, the countdown moves below it and Copy still works through
  a rollover. Expand the pane again.
- [ ] **Entry → Read QR Code…** Choose a synthetic authenticator QR image, then paste a
  screenshot in the editor. Check the preview and cancel a replacement. For a live browser
  request you started, show the QR and scan with a nearby phone. Check that locking hides
  the QR and no passkey or code was added by reading the image.
- [ ] **Changing codes and passkeys.** In the editor add a code by key and by link. The
  current code matches another authenticator before and after saving. Change it, remove it,
  and undo. Remove a disposable passkey: AutoFill no longer offers it, and the history has it.
- [ ] **Attachments.** Add and export a small file. Select it again alongside
  another file. Expect a duplicate warning, no partial addition and the original
  intact. Cancel the picker and check that nothing changed. On the entry page, save a file
  with the button beside it: a question about the missing encryption comes first, and the copy equals the original.
- [ ] **Entry page.** Set an expiry date in the future, then in the past. The page says **Expires on** or
  **Expired on**, and at its end when the entry was changed and created. Choose a standard and a custom icon: both show in the list.
- [ ] **Restore.** Delete an entry, open the recycle bin and choose **Restore…**. It is back in the group you chose.
- [ ] **New key file.** In **New Database…** and in **Change Master Key…** choose **Create…** beside the key file. Pick
  the name of an existing file: it must be refused and stay as it was, also if you confirmed Replace. Then make a new one. The
  database opens with that file and not without it, here and in KeePassXC.
- [ ] **Merge.** Edit two copies of one database apart, then **Database → Merge Another File…** in one. Both edits are
  there and saved, the other copy is unchanged. An unrelated database or one with another master key is refused.
- [ ] **Backups.** Save twice, then use Settings → General → Saving → Recover a
  Backup. Export the earlier version to an empty folder. Open it separately in
  KeePassXC. Check its history and attachment. Export again to the same folder.
  The existing copy must survive. See [recovery instructions](MAC-GUIDE.md).
- [ ] **Failed save.** Turn off auto-save on a disposable copy. Edit, move the
  file away, then lock immediately. Put it back and unlock. Merge the kept
  changes, reopen in KeePassXC and confirm the edit survived. Restore auto-save.
  Repeat with a file that is Locked in Finder's Get Info window: the message leaves the rest of the window in
  place, and the kept changes are offered after the next unlock.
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
- [ ] Enable VaultBadger in System Settings → General → AutoFill & Passwords.
  Open each test copy once in the signed app. Fill a test password and one-time
  code in Safari and another app. After restarting, repeat before launching
  VaultBadger. Check Cancel and turning suggestions on and back off.
- [ ] Choose VaultBadger under **Set Up Codes In** on the same settings page. Turn on
  two-factor sign-in for a disposable account and open its setup link, then its QR code
  from Safari's context menu. Try it with the app closed, locked, unlocked and with two
  databases open. Check that the site accepts the code, and that an entry with a code
  warns before it is replaced. Set the choice back afterwards.
- [ ] Switch between **View → List with Details on the Right**, **Table with Details on
  the Right** and **Table with Details Below**.
  Drag the divider, resize the window, search, lock and relaunch. The search field
  stays inside its pane and the divider position comes back.
- [ ] Register a disposable passkey in Safari and in a Chromium browser. The site must
  confirm it. Then sign in with it. Remove it on the site and try again: the sheet says
  that the site does not accept the saved passkey.
- [ ] Register and sign in with a disposable passkey. Sign in from KeePassXC and
  repeat in reverse. Check cancellation, duplicate registration, read-only
  database refusal and the AutoFill backup in Settings.
- [ ] **Touch ID tester.** Enable in the signed app. Test cancellation, fallback,
  expiry, unlock in both processes, a passkey save and a master-key change.
  Confirm the old quick-unlock state cannot unlock changed credentials.
- [ ] **Licence and notices.** In a built app, choose Help > Licence and Third-Party
  Notices: both texts show and scroll. Run `tools/check-mac-bundle.sh` on the release build.
- [ ] **Browser prompts.** With the browser extension paired, the prompt's "Asked by" line
  names the browser from its signature and a team line. Start the bundled proxy from a
  shell: the prompt says "Unverified program" with the shell's file name. Leave a proxy
  connection idle for over a minute without a request: it is closed.
- [ ] **AutoFill and a hardware-key database.** Pick it in the AutoFill sheet: it says it
  needs its hardware key and asks for no password. Lock a hardware-key database while the
  key waits for a touch: the wait ends at once.
- [ ] **Personal trial.** Only after local recovery, locking, OneDrive and daily
  sign-in pass, use a separate private copy with an independent backup. Edit,
  lock, reopen and inspect history. Stop on any loss, recovery failure or
  failure to lock. Preserve every copy and pause further edits.

Detailed cases for [navigation](work/m4-mac-read.md#hand-checks-for-the-owner),
[editing](work/m5-mac-edit.md#hand-checks-for-the-owner) and
[AutoFill](work/m6-autofill.md#hand-checks-for-the-owner) supplement this list.
The early read-only and build instructions in M4 describe an older build.

## Later • only when the corresponding build is available

- [ ] **M7, hardware key (Mac, signed build with the USB entitlement, real YubiKey
  with an HMAC-SHA1 secret in slot 2, test files only).**
  - First use: turn on "Use a hardware key" in an unlock form. Note whether macOS shows
    the Input Monitoring prompt (at the first unlock, not at launch or when the toggle is
    turned on), allow it, and check the unlock then works. Quit and relaunch: no prompt
    until the toggle is used again.
  - Deny path: remove VaultBadger from Input Monitoring (or choose Don't Allow). The unlock
    must say "macOS did not allow VaultBadger to use the hardware key..." with the System
    Settings path, and succeed after allowing it.
  - Unplug mid-wait: start an unlock, unplug the key while "Touch your key if it blinks"
    shows; expect "No hardware key was found" or "did not work", no hang, and a later
    unlock works after plugging it in. Repeat during a save (edit, Command-S).
  - Cancel: Cancel during the touch wait, in the unlock form, the save banner, New
    Database and Change Master Key. Nothing changes; an edit stays unsaved and a later
    save works.
  - Open a KeePassXC database protected by a YubiKey (slot 2, "Require touch" on and off):
    it unlocks with the right password and key, refuses a wrong password, and reopens as
    pre-set (slot remembered) after a lock. Edit and save, then open the saved file in
    KeePassXC with the same key and check nothing was lost.
  - Make a new database here with a key (key alone, then with a password) and open it in
    KeePassXC. Change Master Key: add, keep, replace (other slot) and remove a key, opening
    the file in KeePassXC after each.
  - Touch ID: for a key database the Touch ID toggle is disabled with the reason; the
    unlock form shows no Touch ID button.
  - Several keys plugged in: the picker lists them and the chosen one is used.
  - Record if the first unlock takes one touch and each save one more, and whether the
    CRC, padding and hash conventions in `docs/work/m7-hwkey.md` held against the real key.
- [ ] **M8.** In Chrome and Firefox use the unmodified KeePassXC-Browser extension.
  Pair, deny and allow a site, fill, save, revoke, restart and check that existing
  KeePassXC pairing still works. Refusing folder access must be recoverable.
- [ ] **Desktop passkey sign-in (D50).** Open **How to Sign In…** on a saved test
  passkey. Pair a browser and enable passkeys in the extension. Start sign-in on
  the website without a phone. Check the origin, connection, account chooser and
  Mac verification. Cancel verification, let a prompt expire and lock the database
  during another. None should approve. Check Safari AutoFill separately.
- [ ] **Create a passkey (D51).** With passkeys enabled in the paired extension,
  add one in the test site's security settings. Check the account and proposed
  login, deny once, then approve. Try with auto-save off and cancel verification once.
  Reopen the file. The original password still works and the new passkey
  signs in without a phone. Try a new entry too. A failed save, a revoked
  pairing or an excluded credential must never report success to the site.
- [ ] **TestFlight.** Clean install and upgrade on separate test accounts. Recheck
  icon, version, settings, recent-file permissions, backup recovery, AutoFill
  registration, offline use and opening a file in KeePassXC after the upgrade.
