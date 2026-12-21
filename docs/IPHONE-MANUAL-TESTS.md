# KeePassZero on iPhone

This first iOS 26+ build reads one database at a time. It can fill passwords
and time-based codes. Editing, saving, passkeys and hardware keys are outside
this preview. Files handles downloads and synchronization. KeePassZero has
no cloud sign-in and does not monitor a database for live changes.

## Install a development build

- [ ] On the Mac, run `nice -n 19 tools/build-xcframework.sh` from the repository
  root with the iOS device and Apple Silicon simulator Rust targets installed.
  A Mac-only framework lacks the iOS slices.
- [ ] Open `apple/KeePassZero-iOS.xcodeproj`. Use the **KeePassZero-iOS** scheme.
  Use the team and unique bundle prefix in the ignored `apple/Config/Local.xcconfig`
  (see the example alongside it). Check signing on the app and extension.
  Their identifiers end in `.phone` and `.phone.autofill`. Both profiles must
  support AutoFill Credential Provider, the same app group
  (`group.<prefix>.phone`) and shared keychain group for the app identifier.
- [ ] Choose your paired iPhone in Xcode and run the app. A simulator build or
  unsigned device build cannot be installed on your phone.

## First pass with disposable files

Use copies of the [synthetic fixtures](../tests/fixtures/MANIFEST.md) or a
throwaway vault with a dummy login for a site you control. Keep the original
on your Mac. Never enter real credentials in the test vault.

- [ ] Start with `k40_aeskdf10_aes_pw.kdbx` from On My iPhone. Choose **Open
  Database**, cancel once, then select the file. Try a wrong password, then
  `demopass`. Also open it from Files using **Open With**.
- [ ] Try `k40_argon2d_aes_pw_keyfile_xmlv2.kdbx` with `demopass`. Without
  the key file it must stay locked. Select `keyfile_xmlv2_a.keyx` and try again.
  Test remembering and removing the key file.
- [ ] Search, clear search, expand a group, select an entry, reveal and hide
  its password. Check a narrow screen, rotation, larger text and VoiceOver.
  Lock, unlock and confirm the group and entry return with secrets hidden.
- [ ] Switch apps from an entry and from the group sheet. Check the app
  switcher hides the vault. On return require authentication. Repeat after
  locking the phone and after five idle minutes with a detail open.
- [ ] Check that locking clears a copied test value, while someone else's
  newer clipboard item survives. Switching apps locks immediately, so use
  AutoFill to enter credentials in another app.

## OneDrive first, then other providers

- [ ] Sign in to OneDrive in its own app. In Files, use **Browse → … → Edit**
  to enable its location. Pick a disposable online-only database there from
  KeePassZero. Unlock, close, force-quit and reopen from Recent Databases.
- [ ] Change a dummy entry on the Mac. Wait for OneDrive to sync. Close and
  reopen the database on the phone and confirm the change appears. Check the
  phone left the file unchanged and no conflict copy was created.
- [ ] Repeat online and offline with a downloaded file. Try an unavailable
  file, a rename, removal of access and reselecting it from Files. Expect
  either the provider's available copy or a clear error without revealing
  an old session. Repeat with iCloud Drive, Google Drive and Dropbox as used.

## Face ID

- [ ] With Remember databases on, unlock by password. In the entry list,
  choose **… → Use Face ID**. Accept the system prompt. Background and return,
  then close and reopen the same recent database. Expect one automatic prompt.
- [ ] Cancel or fail Face ID. The vault must stay locked, with password and
  manual Face ID retry available. A different vault must need its own opt-in.
- [ ] Set **Require password after** to one day. After the interval, require
  full credentials. Disable Face ID for the database and verify the shortcut
  disappears. If biometric enrollment changes, check fallback to the password.

## AutoFill on the device

- [ ] Enable KeePassZero under **Settings → General → AutoFill & Passwords**.
  With the main app closed, invoke KeePassZero from a sign-in field in Safari
  and in another app. Test password unlock, then Face ID. Confirm the right
  login fills. Cancel an unlock and a selection and confirm nothing fills.
- [ ] Test the remembered OneDrive file and key file separately. Repeat after
  restarting the phone, after revoking Files access, and with an offline file.
  A denied or missing file must fail safely. Reselect it in the main app.
- [ ] Use `gen_k41_chacha20_argon2id_pw_otp_refs.kdbx` with `fixturepass` or
  a disposable TOTP login. Check a code field and repeat after rollover.
  Compare with the Mac while both clocks agree. Each request must authenticate.
- [ ] Switch away while the provider is unlocked. It must not return an old
  credential on resume. Test a larger synthetic vault. Record any extension
  termination or memory refusal and try again with Quick Unlock enabled.
- [ ] Opt into **Suggest matching logins**, unlock again, and check matching
  sites and an unrelated site. Turn suggestions off and check removal.
  Swipe a recent database to **Forget** it. Check AutoFill and Quick Unlock
  no longer offer it. Turning off **Remember databases** should clear all.

When reporting a problem, include the iOS version, provider, step and outcome.
Omit account details, paths, database contents, screenshots and signing data.
