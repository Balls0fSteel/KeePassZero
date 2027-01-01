# Changelog

Newest first. Entries are not rewritten; corrections go in a new entry.

## 2027-01-01_211502_1798834502 VaultBadger 1.0 Beta 8 for Android

- Both Android editions use version 1.0.0-beta.8, code 8. Autofill now omits
  the optional field list when a form only asks for a password. Android
  previously rejected the empty list and stopped the service.
- Added tests for filling a password and saving a new one without a username
  field. Windows downloads and the signed update feed stay on Beta 7.

## 2026-12-31_154516_1798728316 VaultBadger 1.0 Beta 7

- Published [Beta 7](https://github.com/Balls0fSteel/VaultBadger/releases/tag/v1.0.0-beta.7)
  with the new name and icon. Mac and iPhone 1.0 (15) are available in internal TestFlight.
- Verified upgrades from Beta 6 on Android and Windows. Windows users need
  [one manual install](https://balls0fsteel.github.io/VaultBadger/download.html)
  because the old updater checks the previous site. The new signed list is live.
  See the [release checks](docs/work/done/beta-7.md).

## 2026-12-31_151236_1798726356 Public VaultBadger rename

- Renamed the repository and [website](https://balls0fsteel.github.io/VaultBadger/),
  updated the current prerelease and moved future Windows update checks to
  the new address. See [D53](docs/DECISIONS.md#d53--vaultbadger-public-urls).
- Updated the shared Apple record, internal TestFlight group, testing notes
  and marketing, privacy and support links. Existing downloads, testers,
  tags and builds are unchanged.

## 2026-12-31_145723_1798725443 VaultBadger

- Renamed KeePassZero across all five platforms, packages, guides and site.
  The [store listings](packaging/STORES.md) use **VaultBadger – KeePass & KDBX**.
  The badger icon and transparent mascot share one vector drawing.
- Kept the identities, saved data, browser integrations and update URLs used
  by installed copies. Windows packaging builds both setup filenames. The site
  prefers the new filenames and still links to older releases.
- [Builds, test results and upgrade checks](docs/work/done/vaultbadger.md)
  cover the native apps, extensions and website. The rename is local.
  Beta 6, TestFlight and the signed update list remain unchanged.

## 2026-12-31_093453_1798706093 1.0 Beta 6 published

- The [prerelease](https://github.com/Balls0fSteel/KeePassZero/releases/tag/v1.0.0-beta.6)
  ships desktop passkey creation, sign-in and QR images from `687d742`.
  Both source archives and all eleven public downloads match the reviewed files.
- The [website](https://balls0fsteel.github.io/KeePassZero/download.html)
  serves Beta 6 and the signed Windows update list from `632d1df`.
  Installed Beta 5 copies upgraded from the live site on ARM64 and x64.
- Mac and iPhone 1.0 (14) are in internal TestFlight testing. Both Android
  editions upgraded in place on all three emulator profiles. Linux ships as
  source with local builds for testing. See the [release record](docs/work/done/beta-6.md).

## 2026-12-31_083520_1798702520 Prepare 1.0 Beta 6

- The desktop apps can create and use passkeys through a paired browser and
  read QR images locally. Windows has clearer title bar and taskbar icons.
- Set the Rust workspace and both Android apps to 1.0.0-beta.6, Android version
  code 6 and the iPhone build to 14. The Mac archive also uses build 14.
- [Test guide](docs/BETA.md) and [release checklist](docs/work/beta-6.md).

## 2026-12-31_001657_1798672617 Create and save passkeys on desktop

- Mac, installed and portable Windows and Linux GTK can register passkeys
  through the paired KeePassXC-Browser extension (D51). Start on the
  website and approve the site, account and destination in KeePassZero.
- Add the passkey to a matching login or create an entry in **Browser
  Passwords**. KeePassZero verifies the save before replying. Registering
  in the same second as the original login now preserves its history.
- The Mac's **Browser & Passkeys** settings also open AutoFill settings.
- [Implementation and checks](docs/work/done/desktop-passkey-registration.md)
  include registration and sign-in after a reopen in Firefox on Linux.

## 2026-12-30_231406_1798668846 Sign in with a saved passkey on desktop

- Mac, Windows (installed and portable) and Linux GTK can use a saved passkey
  through the paired KeePassXC-Browser extension. Enable passkeys in the
  extension and start sign-in on the website. Mac users can also use AutoFill.
- KeePassZero shows the website and matching accounts and asks for approval
  each time. It checks the user's identity locally when required (D50).
  The private key stays in KeePassZero.
- A passkey screenshot now shows how to sign in directly. Showing the code
  for a nearby phone is optional. The native Windows clipboard check passed.
- [Implementation and checks](docs/work/done/desktop-passkey-sign-in.md)
  include a verified sign-in with Firefox and the Linux app.

## 2026-12-30_220451_1798664691 Read QR codes from screenshots on desktop

- Mac, Windows and Linux GTK now read a chosen image or a pasted screenshot locally.
  An authenticator QR goes through the usual setup review before saving.
- A browser passkey QR connects a nearby phone while the browser waits. KeePassZero
  can redraw just that request for up to 90 seconds, after confirmation. The Mac also
  offers AutoFill settings. Reading the request saves nothing.
- [Implementation and checks](docs/work/done/desktop-qr.md). The Windows ARM build
  passed cross-checks. The native clipboard test and live phone check remain open.

## 2026-12-30_120732_1798628852 Clearer Windows icons

- The title bar and taskbar use the same vault icon as Explorer and the tray. Small sizes have a larger
  keyhole and no dial marks. Windows get fresh icons when they move between displays of different scales.
- Native Windows builds now fail if the SDK cannot embed the icon and version. On Windows 11 ARM64,
  the icon extracted from the executable matched the 32-pixel artwork exactly. Three native tests passed.

## 2026-12-30_013641_1798591001 1.0 Beta 5 published

- The [prerelease](https://github.com/Balls0fSteel/KeePassZero/releases/tag/v1.0.0-beta.5) has the source, the Windows setup programs and portable files and
  both Android apps, from `ecb9821`. All nine hosted checks passed. The Windows files come from the hosted packaging run, which also ran the setup test.
- **Updates are live** (D46): the website has the first signed `update.txt`. An installed copy that was built as Beta 4 updated itself to the published
  Beta 5 from the real addresses. Every later release must renew the list.
- Mac and iPhone 1.0 (13) are in internal TestFlight testing. The website offers Beta 5 (`1c59290`).
- The [record](docs/work/done/beta-5.md) has the details. The hand checks on real devices are still open.

## 2026-12-29_110259_1798538579 Beta 5 packages built and checked

- The Windows, Android, Mac and iPhone packages of Beta 5 are built and passed their checks. Nothing is pushed, sent to Apple or published. See the
  [record](docs/work/done/beta-5.md) for results and the steps that are left.
- With both finished setup programs on Windows 11: install, open a database, copy a password, uninstall. The password was gone after a lock and after the
  time was up (ARM64) or the app was closed (x64, under emulation).
- **Texts corrected** after a review against the code; `rustix` is now listed with the direct dependencies in the notices.

## 2026-12-29_095021_1798534221 1.0 Beta 5 prepared

- Version 1.0.0-beta.5 for all crates and both Android apps, and build 13 for Mac and iPhone. The [test guide](docs/BETA.md) says what is new
  and why every device should get the update. Nothing is published; [state and steps](docs/work/done/beta-5.md).
- **All four earlier betas** for Windows leave copied passwords on the clipboard, not only Beta 4: their code reads the number of the clipboard at the same place.
- The website source names Beta 5. This is the first release with the setup program, so also the first that can be offered as an update later.

## 2026-12-29_074106_1798526466 Everything that had never been tried, on every platform

Not in a release yet. Nine testers worked through the open checklists and beyond on virtual machines, simulators, emulators and rented servers (deleted afterwards), with synthetic databases.
A second tester repeated each finding; all but one of about 150 held. The [record](docs/work/done/test-round-2026-12.md) lists what worked, what was found and what was not tried.
What was left on purpose is in the [backlog](docs/BACKLOG.md#from-the-test-round-of-december-2026).

**Serious, and in Beta 4 where that has the feature**

- **Windows never cleared a copied password from the clipboard:** not after the time, not on a lock, not on quitting. Windows changes the number of the clipboard when it is closed, and the app had read it before.
  It then took its own copy for another program's. Seen on three versions of Windows. The tests had not looked at the clipboard itself; now they do.
- **Windows: Ctrl+L did nothing while a save was running,** so the database stayed unlocked.
- **All apps: editing an entry dropped the password inside a web address** (`https://name:password@host`), because the form was filled with the text that hides it.
- **Windows: a custom field called "password"** or the like lost its value when it was edited.
- **Two saves at the same moment** (`kpz` twice) could lose a change that was reported as saved. A save now holds a lock from the last look at the file to its replacement.
- **Windows: a save that had to wait** for another program that held the file did not look again whether that program had saved. This also held for the app's own replacement.
- **Mac:** a banner above the list could empty the window; a database whose locked window was closed could not be opened again before a restart; edits of a file that was read-only when opened were kept
  but never offered; Command-Delete reached the entry behind a sheet; several files opened at once lost some.
- **iPhone:** a crash on coming back to the save window of an attachment; the generator of the entry form was an empty page. **iPad:** the window buttons covered Save and Cancel.
- **Android:** an unsaved edit was lost when the system ended the app (now an encrypted draft that is offered again); a crash on Android 9 when filling from a locked database; logins on a site with its own port were not
  offered; the keyboard could learn from the filling pages; files that were never unlocked were offered for filling.

**Also repaired**

- **Saving** (Linux, `kpz`): the file's group, access list, attributes and creation date stay; a backup gets its name only when it is complete; leftovers of an interrupted save go after a day; a new database works on a FAT stick; a full disk is named.
- **Windows:** the keyboard focus after dialogs and after an outside change; Tab in Notes; false "another version won"; small screens; removing the browser support of one Chromium browser broke the others;
  unreachable shares; menus after a scale change; dark title bars and missing symbols on Windows 10 1809; names for screen readers; contrast themes.
- **Linux:** the browser extension goes on by itself after an unlock (D47 now holds there, too); no steady CPU use; Ctrl+Q and Ctrl+L in dialogs; right-to-left languages; a file type for `.kdbx`; a clear message from the AppImage on old systems.
- **Browsers, all desktop apps:** one that was quiet for ten minutes is not dropped any more, since the extension does not come back by itself; its list for updating a login names the group instead of `[undefined]`.
- **Mac and iPhone:** group names in the sidebar, new groups, labels for VoiceOver, contrast, large text, touch targets, keyboard shortcuts, databases with the same name.
- **`kpz`:** a closed pipe is no crash any more, `strength` hides what is typed, `search` is quick in large files. Neither it nor the terminal app leaves a crash dump on Linux any more.
- **Import and merge:** Enpass exports are refused instead of being imported wrongly; a copy that KeePassXC saved makes no equal versions in the history; a file with an unusual Argon2 memory size opens.

**Reviewed again.** Each area of the repairs was read by someone who had not written it. That found faults in the repairs themselves, all corrected before this entry: among them a lost edit without a message on Windows, a login
for https offered on an http page and a delete question over the wrong group on Android, and Touch ID that would have carried over to another file at the same path.

- **Second round on the repaired builds:** setup, update and uninstall on Windows Server 2019; files both ways with KeePass 2.62 and KeePassXC 2.8.0, with deletions and merges; the real extension in Firefox ESR and Chromium on Linux.
- **New dependency:** `rustix` (already in the tree through others) directly in `kpz-store` for renaming without replacing, attributes and access lists, all without `unsafe`. `field-offset` 0.3.8 replaces a withdrawn version.
- **Tests at the end:** Mac 797 Rust tests and 183 of the Windows app's; Linux x64 806 and the 61 of the GTK app; Windows 11 on ARM64 all 1,182; `kpz-store` and `kpz` on Windows Server 2019; Swift 15, 97, 23 and 323; Android's
  unit tests and lint, and all five suites on Android 16. On Android 9 and 15 each test that failed at first passed after its repair, but the app suites were not run in full again. `test-setup.ps1` for one user and for all. After that run
  only the retry of the Windows save and the ten-minute rule changed; the setup program was not built again since.
- **Not tested:** real devices (Touch ID, Face ID, fingerprint, YubiKey, cameras), real cloud accounts, a real Windows 10 PC, signed Mac builds with the browser helper and AutoFill, screen readers by ear, sleep, and
  Firefox with the extension on Windows (its first start asks to accept terms).

## 2026-12-28_201001_1798485001 The Windows setup with two real accounts, on x64

Not in a release yet. On a rented x64 server (Windows Server 2025, deleted afterwards), with a user without administrator rights and an
administrator signed in at the same time.

- **Works:** installing for all users with the other person's permission; the app then runs as the user, not as the administrator. An update asks when the other
  person has KeePassZero open, fails without harm if it is tried all the same, and goes through once it is closed there. No to the administrator prompt of the setup or the
  uninstaller leaves everything as it was. Uninstalling with the box ticked removes the user's entries and settings and keeps the backups; nothing of the administrator's changes.
- **Fixed:** the uninstaller of a copy for all users named a wrong folder for the backups (`C:\ProgramData`). Windows asked about a program called "Un.exe"; now it is "Uninstall KeePassZero.exe".
  The answer to a No came up behind other windows. The box for the settings was cut off, and so was the message after a failed update of a copy for all users.
- **Browser:** the whole way with the real extension in Edge, on such an installation: pair, fill, code, save, lock, unlock, generate. The extension offers no saving when the next page comes at once,
  as from a server on the same PC (0 of 7 times, 7 of 7 with half a second between); KeePassZero is not asked then.
- **Tools:** `package.ps1` can be run by the account "Administrator": its name is a word in the programs, and the privacy scan stopped there. `test-setup.ps1` works for a user who has no `Run` key yet.
- **Tested:** `test-setup.ps1` for one user and for all with the final files (51 checks each); the whole test suite in the session of a normal user on x64. Its two failures there are explained: two window tests with a time limit
  were too slow while the server compiled and pass alone, and one `kpz` test wrote a Windows path into a script without doubling the backslashes (corrected).
- **Not tested:** No to the administrator prompt of an update; real hardware, Windows 10, Chrome and Firefox.

## 2026-12-28_190243_1798480963 The Windows setup built and tested again; what a review of the last changes found

Not in a release yet.

- **Installing for all users did not work** for anyone who was not running as administrator already: instead of the administrator prompt, Windows said it could not find "C". The setup called
  the variant of a Windows function that takes no Unicode text. The earlier tests were started as administrator and so never came there. `test-setup.ps1 -AllUsers` now goes the way a normal user
  goes, only without the prompt itself.
- **Uninstalling for all users with another person's administrator account** cleaned up that person: their start entry and, with the box ticked, their settings and Hello data. The first copy
  of the uninstaller, which runs as the user, now does that part, after the program is gone.
- **Updates:** a start of the app while the setup runs ends at once and no longer makes the update fail. A database opened while **Install now?** is on screen does not call it off. The daily check keeps
  an update that is already downloaded. If another user of the PC has KeePassZero open, a copy for all users asks before anything closes. A hidden window that calls the update off comes into sight.
- **After Retry** the setup gives KeePassZero two seconds to end before it asks again.
- **Windows, several entries:** a click on one of several chosen entries takes the keyboard to the list. With the groups still in focus, Del moved the whole group to the recycle bin.
- **Browser:** Mac: **Revoke** removes the pairing from the database that is shown, not from the one that came to the front meanwhile. After a long save, errors name their request and a new browser
  still gets its keys. A browser that stops reading is cut off after 10 seconds and holds up no other. Windows announces an unlock only when the database answers. Linux keeps a connection that comes during a save.
  The password in a refused save request is wiped, too.
- **The test script** puts the settings back as they were, also when there were none.
- **Tested:** both setups were built from the final code. `test-setup.ps1` passes for one user and for all; the x64 setup was installed and removed under emulation, with the messages
  about a running KeePassZero answered by hand (Cancel, Quit and Retry), and an all-users copy was uninstalled with the box ticked. 780 tests on the Mac and the slow ones, 1,093 on Windows, 56 on Linux and the
  Swift packages pass.
- **Not tested:** two real Windows accounts and the administrator prompt itself; the browser changes with the real extension (over the real pipe and sockets only).

## 2026-12-28_173111_1798475471 The browser extension checked for real, two recycle bins, and Windows: one program, an icon, several entries at once

Not in a release yet. Decisions D47, D48 and D49.

- **Browser, all desktop apps:** the unmodified KeePassXC-Browser extension was run for the first time, in Edge on Windows. One-time codes were never filled and generated passwords were
  refused: our reading of the protocol page was too strict. Both work now, and the question about a code names the page the login went to.
- **Also found that way and fixed:** after every save the extension went without an answer for several clicks, so connections now stay open; a page loaded while the database was locked
  stayed dead after the unlock; pairing failed without a word when the database held a pairing of that name, from another PC for example; a click while everything is locked
  now brings the unlock window up (Windows and Mac); Chrome and Edge start the relay through `cmd.exe`, so the question named that and not the browser.
- **Recycle bins, all apps:** two devices that each deleted something before they first synced could never merge again. Now the first bin has the same ID everywhere, and two bins become one.
  The review also found groups that stayed different on two devices for good, after one had deleted a group the other had moved something into.
- **Android:** Settings says when Chrome ignores other autofill services and opens the page of Chrome where that is changed.
- **Windows, one program:** a second start, or a database opened in Explorer, uses the program that runs. **Keep running beside the clock** and **Start with Windows** are new and off by default.
- **Windows, several entries:** Ctrl, Shift, Ctrl+A; then move, tags, favorites, delete and restore for all of them as one save and one undo step. Dragging takes all chosen entries.
- **Dragging onto the recycle bin** deletes entries on Windows and Linux. On Windows, letting go on a heading of the list did what the line below it does, and the right button that ended a drag
  could open a menu for something else. Both were in no release.
- **Tested:** 775 tests on the Mac and the slow ones, 557 on Windows (365 of them with real windows), 55 on Linux, the Swift packages, the Android apps' unit tests and lint, and 306 tests
  on an emulator. A script went through pairing, filling, a code, a generated password, saving a login, locking and unlocking with the extension. Two bins made by KeePassXC and by us were merged and read again by KeePassXC.
- **Not tested:** the extension in Firefox and Chrome and with the Mac and Linux apps; "On" from a real Chrome on a phone; signing out and in on Windows with the icon. The setup program was not
  built again, although its message about a running KeePassZero changed.

## 2026-12-28_123255_1798457575 A setup program for Windows, and updates

Not in a release yet. Decision D46; [how it works](docs/WINDOWS.md#setup-program).

- **Setup program** (NSIS, x64 and ARM64, 2.7 MB): for one user without an administrator, or for all. It ends no running program and replaces files in one step;
  uninstalling leaves databases, backups and drafts.
- **Updates** for installed copies: **Menu > Check for updates…**, or once a day after a yes. Downloading and installing are asked about each time; then the windows close
  and the app starts again as the new version. The portable and Store editions never look.
- **Safety:** the network code is in a program of its own, `keepasszero-updater.exe`; the app still opens no connection. It accepts only a list signed with the owner's
  key, which is on no server, and the setup files that list names. The key's public half is in `crates/update/src/keys.rs`.
- **Tested** on Windows 11 on ARM: `tools/windows/test-setup.ps1` installs, updates also from the menu of the app, tampers, keeps files in use and uninstalls, for one user and for all.
  The x64 setup was installed, started and removed under emulation there. The packaging workflow now runs the script, too, but that has not run yet.
- **Fixed on the way:** Windows takes a program with "update" in its name for an installer and wants an administrator, so the updater has a manifest.
  The programs contain the C runtime now: on a new Windows without it they would not have started. The program file has an icon.
- **NSIS's LZMA module is not used,** as it is under the Common Public License.

## 2026-12-27_210450_1798401890 Groups that close, and dragging onto a group, on Windows and Linux

Not in a release yet. A last look at the new apps as a user found that the Mac could do both and these two could not.

- **Closing groups:** an arrow before each group with groups in it, or Left and Right. More than 20 groups start with only the first level, as on the Mac. The state lasts as long
  as the window, also over a lock, and is not written to disk. A chosen group is always shown.
- **Dragging:** an entry or a group onto a group, by the rules of **Move to…** (`desktop::groups::takes`), checked again when it is dropped. What is dragged is only a number
  in the database and cannot leave the program.
- **Windows:** the table and the list show only the site of an address; the words beside the strength bar are no longer cut off.
- **Linux tests:** the test of the lock file waits for programs that other tests start, as they hold the open file for a moment.
- **Left for later:** quick unlock and published builds for Linux, borders to drag on Windows ([backlog](docs/BACKLOG.md)).

## 2026-12-27_203559_1798400159 A modern look for the Windows, Linux and terminal apps

Not in a release yet. Plan and decisions: [record](docs/work/done/desktop-look.md).

- **Windows, main window:** counts beside every place, details in cards with tag chips, a table beside the list, thin scroll bars, menus in the colours of the app.
  Text is sharp on every display: each window follows the scale of the one it is on.
- **Windows, dialogs and form:** cards and switches in the settings, the generator (length slider, strength bar), the entry form, the new database, the master key,
  the database settings and the browser page; password health in groups. Rows that do not apply are hidden.
- **Windows and Linux:** choosing an entry's icon, how many backups to keep (1 to 100), search in protected fields (off by default), digits and symbols of a shown
  password in their own colours. A lost icon change keeps a draft in Recover, as other lost changes do.
- **Linux app:** a table, locking when minimized (**on by default**, where the desktop tells the app), reopening databases at the start, time of day for expiry, a new entry from a
  code link, any number of minutes and seconds, **Quit** (Ctrl+Q). Only one process keeps the list of databases to reopen.
- **Terminal app:** a calm palette, sorting, tags, health, recent files, preferences and the mouse.
- **Fixed on the way:** comparing versions said "No field differs" when only the icon or the expiry had changed; the search text is wiped, as it can be a part of a
  password; two clipboard tests got in each other's way.
- **Found by the last review and fixed before any release:** typing in a Windows form did not count as input for the idle lock, and a shown master password could be
  copied to the ordinary clipboard. Both have tests that fail without the fix. The browser page offers **Repair** after a portable copy was moved.
- **Tests:** a Windows virtual machine whose clock had jumped made Cargo keep an old program. Clean our crates (`cargo clean -p`) before trusting a picture from it.

## 2026-12-27_173548_1798389348 Apple apps: licences on the iPhone, privacy manifests

For the next Apple build; TestFlight 1.0 (12) does not have these. Nothing is pushed or uploaded.

- **iPhone:** Settings > Licences shows KeePassZero's licence and the third-party notices, which the app now carries as the Mac app does. The files are laid
  out for a narrow screen; a test compares every word with the original.
- **Privacy manifest:** one `PrivacyInfo.xcprivacy` in the Mac and iPhone apps and in both AutoFill extensions: no tracking, no collected data, and the
  reasons for settings and for file dates and sizes. `tools/check-mac-bundle.sh` checks it and refuses the other system functions Apple lists; an iPhone test
  checks it in the built app. iPhone-only code is not searched for such functions, so repeat that search on the archive before an App Store upload.
- **Notices completed:** the Rust standard library was missing, because `cargo tree` does not show it. It is in every app, with parts that have
  copyright lines of their own. Earlier packages, Beta 4 included, have the file without them.

## 2026-12-27_172323_1798388603 Mac and iPhone 1.0 (12) in TestFlight

- Both builds passed Apple's validation and are in internal beta testing. With that, Beta 4 is out everywhere ([record](docs/work/done/beta-4.md)).
  Nothing was submitted to the App Store.
- A separate review of the packages before the upload found no reason to hold them. Two phrases in the testing notes were corrected: on the Mac an
  unfinished edit survives an **automatic** lock (a lock by hand asks), and on the iPhone moving, renaming and deleting groups is new, not groups.
- Two gaps for a later build, now in the [backlog](docs/BACKLOG.md#smaller-items): no privacy manifest in the Apple apps, and no licence
  notices in the iPhone app.

## 2026-12-27_171527_1798388127 The website offers Beta 4

- Pages commit `c59c250` is live: downloads, start page, support and privacy. Checked the live pages against the reviewed text, and their links.
- A commit in a worktree of the website branch needs an untracked copy of `tools/privacy-check.sh`, or the commit hook cannot run
  ([website notes](docs/WEBSITE.md#website-only-publication)).

## 2026-12-27_170129_1798387289 1.0 Beta 4 published on GitHub

- The [prerelease](https://github.com/Balls0fSteel/KeePassZero/releases/tag/v1.0.0-beta.4) has the source, the portable Windows files and both
  Android apps, from `fc0cbdc`. All nine hosted checks passed on that commit, both Mac jobs included. The Windows files come from the
  hosted packaging run. The anonymous downloads are byte for byte the prepared files.
- The owner chose to publish before the hand checks; they are still open. TestFlight and the website are not updated yet.
- Tests only: Mac interface tests run one at a time on the hosted machine, and test calls that block have a thread of their own.

## 2026-12-26_230929_1798322969: the Apple packages build with the macOS 26 tools again

The hosted Mac job had not passed in its last ten runs: usually no machine was free, and when one was, the job failed. Its compiler (macOS 26 SDK)
is older than the one used here and refused three places: a variable named `open` that hid the system call, eleven command
groups in one block, and the Mac's subscription sheet, which came with the 27.3 SDK. All three are changed; the app behaves
as before. The four Swift packages pass with Swift 6.3 on macOS 26 and with the current Xcode. The interactive terminal test, which failed in
the first hosted run of Beta 4, expected old texts; it passes now, on the hosted runner too.

## 2026-12-26_223621_1798320981 Beta 4 packages built and checked

- The Windows, Android, Mac and iPhone packages of Beta 4 are built and passed their checks. Nothing is pushed, sent to Apple or published. See
  the [record](docs/work/done/beta-4.md) for results and the steps that are left.
- **Tests fixed, no app change:** the Android app's unit tests compile again, the AutoFill web page tests work with new web views, and the
  cancel test of the hardware keys no longer depends on timing.
- The unit tests of the Android app had not compiled since the redesign, so they did not check it. All 125 Android unit tests pass now.

## 2026-12-26_213641_1798317401 1.0 Beta 4 prepared

- Version 1.0.0-beta.4 for all crates and both Android apps, and build 12 for Mac and iPhone. The [test guide](docs/BETA.md) says what is new
  and why every device should get the update. Nothing is published; [state and steps](docs/work/done/beta-4.md).
- The website source names Beta 4 and no longer says that the iPhone app after 1.0 (11) signs in to cloud storage: build 12 holds no
  registration for it.
- **Correction:** the plan asked for new pictures for the website and the stores. There are none yet, old or new.

## 2026-12-26_164818_1798300098 A new look for every app, and fewer steps in daily use

All six apps were judged on real screens by two outside reviewers and by us, changed, and judged again.
What every app has in common is in [the design pass](docs/work/done/design-pass.md) and D42.

- **Every app:** entries without an icon show a letter in a coloured tile (D42). Lists have two lines per entry, details have copy and show beside each value, and
  a favorite is a star, not a tag in the text. A made password shows one strength, not two that disagree.
- **Windows:** a dark look that follows the system, a start page and an unlock page, details with their actions beside them, and one **…** menu in place of the
  menu bar. **Escape never locks.** Cancel or Escape in a changed entry asks first. A second database opens in a window of its own. The dialog for browsers
  lists what is paired and removes it.
- **Mac:** search is on top of the entry list, the smart lists are above the groups, the two-line list is the default for everyone, and deleting an entry
  selects the next one. **Fixed: Cancel left an empty entry behind** when a new one was given up; it is added when it is saved now, and the list goes to it.
- **Mac, iPhone and Android: one Undo takes back a new entry.** It took two, and after the first an empty entry stayed.
- **iPhone:** the password can be typed at once when the unlock page opens and after a wrong one. An entry shows that it is a favorite. Rare settings of a
  one-time code are folded away.
- **Android:** one teal look, a page for everything about the database, favorites and recent changes first, a handle for long lists. An address of an app
  shows the app.
- **Linux:** one header bar and three columns; the editor asks before it drops anything. **Terminal:** columns and colours, readable on white too, and it ends with its window.
- **A lock no longer costs the text of an open form** on the Mac and Android (D43): it waits, encrypted, and is offered after the unlock.
- **iPhone (D43): a copied password outlives leaving the app** until its time is up. The lock used to clear it before it could be pasted. From iOS 26.2 AutoFill
  also saves new logins.
- **Browsers (D44):** no question when no login matches, and **Allow until locked** beside Allow once. `www.` counts as the same site.
- **Passkeys (D45):** a new passkey goes into the login of that account, not into a second entry.
- **Android:** an entry picked by hand for an app or site can be remembered for it.
- **Unlock errors** say what is wrong, and name a key file only when it can matter. On Windows and Linux every failure had one text.
- **Fixed (Windows):** a password shown with the eye was copied by Ctrl+C past the program's own copy, so it stayed on the clipboard and in its history. A
  background change could move the choice from the second attachment to the first; the question before removing one now names it. When another
  program held the clipboard at a lock, a made or cut password stayed there for its full time.
- **Fixed before any build had it:** a pairing revoked in Windows during a save came back; a second kept edit on Android could replace the first; an edit whose save was still waiting for another one was lost at a lock without a word; an unlock right after the lock could
  miss the kept edit; the draft could go before a copy on the device had it.

## 2026-12-25_031406_1798164846 Six reviews of all apps, and what they found

Six independent reviews (saving, keys, Windows, Linux, Mac and iPhone, Android). Each finding was checked again by someone who tried to
refute it, and fixed with a test. One was refuted. Several are in the published betas.

- **Fixed (every app): another device could take back an Undo.** The undone state had its old times, so a merge with a device that already
  had the change brought the change back, and deleted an entry again whose deletion for good was undone. Undo and Redo now count as changes.
- **Fixed (every app): a change was dated before the last one** when another device's clock was ahead, and could lose against it.
- **Fixed (Windows): the buttons "Unlock with Windows Hello" and "Forget Windows Hello" did nothing.** Present since the first beta. A test now
  presses every button and menu item.
- **Fixed (Windows, Linux): emptying the recycle bin or deleting for good** also deleted what another device had restored or changed
  meanwhile. That stays now, and the app says so. A login updated from the browser no longer takes back other fields. Without a history,
  two changes of the same value leave the file alone and keep a copy in Recover.
- **Fixed (`kpz`):** `edit`, `import`, `merge`, `settings` and `passwd` make their change again on a file that changed meanwhile, instead of merging
  the old copy over it. `edit` refuses when that is not safe. `merge` refuses when objects cannot be told apart.
- **Fixed (Windows on ARM): cancelling an unlock or save of an AES-KDF database could take over a second.** AES runs in software there. The app now
  looks for a cancel sixteen times as often, and deriving such a key takes about half the time.
- **Fixed (iPhone): a cancelled export left the file behind,** unencrypted, in the app's temporary folder: attachments and new key files. Each
  now has a protected folder of its own that goes with the picker, and older leftovers go at the next start.
- **Changing the master key, in every app:** the key file in use is chosen from the start, and the app asks before the key file or the
  password goes. Going on with a key file alone is asked about for new databases too.
- **Windows:** the idle lock and the 30 seconds of shown and copied passwords run on behind an open dialog; minimizing hides a shown password;
  a lock also closes message boxes; comparing versions shows local time; a new hardware key is remembered when the app locks during the save.
- **Linux:** Ctrl+Delete, Ctrl+Z and Ctrl+Shift+Z in a text field edit the text, not the database. A save that fails after a lock is told wherever the
  user is by then. Two windows cannot unlock the same database at the same time. A copied password stays its full time after a save.
- **Terminal app:** a failed key change no longer puts the new key file into the unlock form. A check for outside changes does not interrupt
  typing. Pasting several lines into notes works.
- **Mac and iPhone:** a lock during a merge says afterwards that nothing was merged, and a lock waits for a running import. A change from outside does not
  close the question about saving an attachment. Of several attachments with one name only the first can be saved, and the app says so.
- **Android:** the app no longer loses access to a key file that is not remembered while the database is open, and gives back access it does not
  need. The result of the system's file window arrives also after turning a tablet. A message that comes twice in a row,
  such as "Master password changed.", is shown twice. A merge result does not show over another database. A new
  database does not take over the key file or fingerprint of a deleted one at the same place. The generator is hidden in the recent apps before
  Android 13.

## 2026-12-24_133429_1798115669 Key files on Android, and what Linux still lacks

After one more review of the entry below.

- **Fixed (Android): Change master password could start without the key file,** or with a wrong one: after a failed try with another file, or with
  "Remember this key file" off. A new password alone then dropped the key file. The page now starts from the file the database was opened with,
  and asks when the app cannot know it, after a fingerprint. The remembered file changes only after an unlock that worked.
- Android: the result of a merge shows also after leaving the page, and a full disk while a file is written is an error.
- **Linux:** earlier versions can be read in a recovery copy and in the recycle bin. A database that is open in another window is not
  opened a second time; that window comes forward.
- **Correction:** the entry below names too few differences. Linux also has no lock when a window is minimized and does not reopen the last
  databases at start; smaller ones are in the [backlog](docs/BACKLOG.md).

## 2026-12-24_121449_1798110889 The Linux app catches up, and all apps get closer to each other

The Linux app could open, edit and save. It now does what the Windows app does, with a few exceptions named below. None of it uses the network.

- **Linux (GTK)** (D41): new databases, groups, moving, the recycle bin, duplicates, favorites, tags, expiry, custom fields,
  attachments, earlier versions, one-time code setup, generator and strength, health report, import, export, merging a file, database settings,
  the master key, undo, sorting, recent files, preferences, several windows, light and dark. It works with the KeePassXC-Browser
  extension and with YubiKeys over USB.
- **Terminal app and `kpz`:** groups, history, attachments, one-time codes, key files, settings, merge and more. See
  [the guide](docs/LINUX-TERMINAL.md).
- **Windows:** passwords can be shown in place, also those of earlier versions; expiry, undo and redo, sorting, lists for codes, passkeys and
  expiring entries, the generator by itself, and addresses without `https://`.
- **Mac and iPhone:** remaining gaps between the two. The iPhone has the generator by itself and merges a chosen file.
- **Android:** makes key files, has the generator by itself and merges a chosen file.
  Fixed: after a key file was changed, the app offered the old one at the next unlock, and changing the password again could drop it.
- **The same everywhere:** a search on Windows and Linux covers the whole database outside the recycle bin, and a group shows its own entries. "Expiring"
  means 30 days in each app. A shown password that refers to another entry shows the real value.
- **Fixed: a save could take back a password changed elsewhere** (Windows, Linux, terminal). If another program changed the entry while it was
  being edited here, saving put all its old values back; the new password was only in the history. Edits are now made again on what the file holds.
  Tags added on both sides stay, a renamed group keeps notes changed elsewhere, and Windows says so when a one-time code lost to a newer change.
  A version deleted from the history and changed history limits could be lost the same way. Published betas have this problem.
- **Fixed: a different YubiKey could take over a database.** If the key was swapped between two saves, the second save could write the file for
  the new key, and the old one no longer opened it. Each save now checks the key again after any interruption. Published betas for Windows have this problem.
- **Fixed: the open database was accepted as its own key file,** which locked its owner out. Every app refuses a KeePass database as a new key file.
- **Fixed: Windows, Linux and the terminal refused databases** whose key derivation needs more than 512 MiB, which the phones and the Mac offer
  to set. Up to 1 GiB opens as usual. Above that Windows and Linux ask first, like the other apps; the terminal still refuses.
- Smaller fixes on Linux after a review: Delete can no longer hit the next entry after one is gone, and a login saved by the browser is kept
  when another change is refused.
- Checked: Rust, Swift, iPhone simulator, Android emulator, Debian and Windows VM tests, screenshots of the Linux windows, and reviews for data safety
  and for differences between the apps.
- Not checked: real YubiKeys, real browsers with the Linux app, its file choosers and the AppImage by hand, real phones.
- Still different, in the [backlog](docs/BACKLOG.md): quick unlock and passkey sign-in on Linux, hardware keys on phones, dark mode
  on Windows, lists and sorting in the terminal, merging one entry field by field on the Mac and phones.

## 2026-12-24_035523_1798080923 Password health, import, export and favorites on Mac, iPhone, Android and Windows, and a complete iPhone editor

Features that people coming from other KeePass apps expect. None of them uses the network.

- **Mac, iPhone, Android, Windows, `kpz`** (D40): a password health report (reused, weak, expired, expiring within 30 days),
  import from CSV (browsers and the common password managers), Bitwarden JSON and 1Password 1PUX, and CSV export behind a
  warning. In the apps, an import shows a summary first and is one undo step. It
  skips what is already there.
- **Favorites** in the four apps, kept as the tag `Favorite`. New entries start with the database's default user name.
- **iPhone:** new databases, moving and duplicating entries, groups, earlier versions, emptying the recycle bin, database
  settings, the master key and sorting. **Mac:** Move to… **Windows:** Duplicate. **Android:** sorting.
- **Fixed: saving could stop working for good.** A character that XML cannot hold, for example from pasted text, made every
  later save fail. It is now left out. Published betas have this problem.
- **Fixed: a master key change whose save failed did not say so** (Mac, iPhone, Android). The file still opened with the old key. The Mac
  and iPhone sheet now stays open, says which key opens the file and offers Try Again; Android says it, too. An older 3.1 file asks for the
  newer format before the key changes. After a key change, the unlock form also offered the old key file.
- **Fixed: a waiting key change could not merge** a file that another device had written with the old key. While the database stays open,
  the core keeps the old key until the file is replaced. Not for databases with a hardware key.
- **Fixed: changes recovered after a lock** (Mac, iPhone) that need another master key say so and no longer block the others. The iPhone
  can discard recovered changes.
- Checked: Rust, Swift, Android device and Windows VM tests, a new fuzz target for the importer, screenshots, and
  several independent reviews.
- Not checked: exports from the real programs (the tests use made-up files in their formats), real phones, Windows on x64, favorites in
  another KeePass app. The Linux GTK app has none of this yet.
- Left for later in the [backlog](docs/BACKLOG.md): entry templates and a large-type view of a password. Checking for leaked passwords
  would need the network (D1).

## 2026-12-23_131632_1798028192 The iPhone app opens OneDrive, Dropbox and Google Drive itself

- **Open from Cloud Storage** on the home screen (D39): sign in, browse, or choose on Google's page, then open, edit and save there, with
  the promises of the Android app. A save replaces only the version it knows, a newer one is merged, and the last version seen opens without a
  connection, with a notice. AutoFill reads and saves those databases, too. A lock gives the network 12 seconds, then keeps the change
  in the encrypted recovery copy.
- All network code is in the new package `KPZCloud`. The Mac app does not contain it. No new dependency.
- **Fixed: AutoFill's list on a real iPhone would have been empty.** References to databases were made only with an app group, which
  the phone build does not have; the tests had one. They now run without it.
- Not checked: real accounts. The iPhone app must first be [registered](docs/IPHONE-MANUAL-TESTS.md#registering-the-iphone-app) with each
  service. Until a build has the IDs, it shows none of this. New databases still cannot be made on the iPhone.
- The website's source says what changes for the iPhone; the live site is a separate step.
- With three builds at once, one hardware-key test ran out of time. It passed in a full run without the load.

## 2026-12-23_120428_1798023868 Website shows Beta 3

- The live pages name 1.0 Beta 3 and link its Windows and Android files (Pages commit `9d021f9`).

## 2026-12-23_120251_1798023771 Published 1.0 Beta 3 and TestFlight 1.0 (11)

- Published the [prerelease](https://github.com/Balls0fSteel/KeePassZero/releases/tag/v1.0.0-beta.3) with the Windows files
  and both Android apps. Mac and iPhone 1.0 (11) from the same commit are in internal beta testing. See the
  [checks](docs/work/done/beta-3.md). The live website still names Beta 2.
- GitHub again had no free Mac machines for its two Mac jobs; the same checks passed locally.
- With three emulators and other builds at once, one AutoFill test on Android 16 typed a password wrongly. It passed when run again
  without the load.

## 2026-12-23_112345_1798021425 1.0 Beta 3 prepared

- Version 1.0.0-beta.3 for all crates and both Android apps, and build 11 for Mac and iPhone. It brings changing and
  removing one-time codes and passkeys. The website source names Beta 3; the live site is a separate step.

## 2026-12-23_004542_1797983142 One-time codes and passkeys can be changed and removed

- **Mac, iPhone, Android:** the entry editor adds, changes and removes the one-time code: by key, link or, on the
  phones, QR code, with kind, algorithm and period, and the current code to compare before saving on the Mac and
  iPhone. It also shows the passkey's site and account and can remove the passkey. Android could set up a code before,
  not change its settings.
- **Mac, iPhone:** a **Passkeys** list, and the entry's details and history show codes and passkeys by name.
- **Windows:** **Set up code…** is now **Code, passkey…**. For an entry that has one, it opens a list to replace or
  remove the code or remove the passkey, and asks before it removes.
- **Core:** three new entry edits. Setting a code clears the other apps' fields for it, so that one code is left.
  Removing takes out all fields of a code or passkey. Either is one undo step, and the entry's history keeps
  the earlier version. A code that cannot be read stays as it is until it is replaced or removed.
- Not here on purpose: typing or exporting a passkey's private key.
- **Windows tests:** each test has its own settings now. On a 16-core server, tests that ran side by side pushed each
  other's files off the short recent list, and up to three failed, also without this change.

## 2026-12-22_231947_1797977987 Privacy page published

- The website's privacy page now says who is responsible for the data the app handles (Pages commit `ed6b362`).

## 2026-12-22_231647_1797977807 Dropbox application prepared

- [Icons, texts and steps](docs/work/dropbox-approval.md) for Dropbox's production approval, checked against the
  code. Not sent: Dropbox reviews from 50 linked users on.
- The privacy page source says who is responsible for the data the app handles, as Dropbox's terms ask. Not published yet.

## 2026-12-22_231247_1797977567 Published 1.0 Beta 2

- Published the [prerelease](https://github.com/Balls0fSteel/KeePassZero/releases/tag/v1.0.0-beta.2) with the
  Windows files and, for the first time, both Android apps, and refreshed the website. See the
  [checks](docs/work/done/beta-2.md).
- GitHub had no free Mac machines for its two Mac jobs; the same checks passed locally.
- Sign-in limits, read in the services' documentation: Google has none for `drive.file`, as far as it says. Dropbox freezes new
  users unless it has approved the app within two weeks of the 50th, and allows 500 until then. Microsoft's publisher
  verification, for work and school accounts, needs a partner account, an own domain and a registration made
  with a work or school account.

## 2026-12-22_224152_1797975712 1.0 Beta 2 prepared

- Version 1.0.0-beta.2 for all crates and both Android apps. The README, the beta guide and the website describe
  the Android downloads. The website no longer says that the app never goes online, which is not true on Android.

## 2026-12-22_221018_1797973818 Android: AutoFill no longer crashes on an empty hint

- An app may describe a login field with a hint that is null. Android passes it on, and the AutofillService crashed
  on it, twice on a real phone. Such hints are now ignored. The login app of the tests gives one too.
- Both apps are installed side by side on the real phone and start.

## 2026-12-22_220431_1797973471 Internal TestFlight 1.0 (10)

- Mac and iPhone 1.0 (10) from `bb59baf` are in internal beta testing. It fixes the Mac crash while searching; nothing
  changed for iPhone. Package checks and Apple validation passed. No public submission.

## 2026-12-22_220431_1797973471 Android: an offline app beside the online one

- **KeePassZero Offline** (D38) is built from the same code without the `:cloud` module and without the `INTERNET`
  permission. It has its own app ID, so both apps can be installed at once.
- `tools/check-apk.sh --offline` refuses that permission and any trace of our network code in the finished package. A
  device test tries to connect and Android refuses it. 41 tests pass on Android 14, 16 and 16 with 16 KB pages.
- Fixed: Settings in the online app still said that it has no permission to use the internet.
- With two apps, Gradle tasks such as `lintRelease` and `assembleDebugAndroidTest` skip the app without a word. CI and the
  docs now name both. A test that tapped a list before its rows were drawn now waits for them.

## 2026-12-22_213156_1797971516 Mac: searching no longer crashes the app

- 1.0 (9) could crash during a search ("Index out of range" while the entry table was updated). Its fix for the
  search freeze caused this: switching the automatic row heights made AppKit forget all heights, so it measured
  the old rows in the middle of SwiftUI's update. After a search that shortened the list, those rows were gone.
- The switch and a new measurement now happen just before the list changes. The freeze stays fixed.
- The table test now counts AppKit's questions about rows during an update. It fails with the old code. The crash
  itself did not occur in the tests; the crash report and these questions show the cause.

## 2026-12-22_211557_1797970557 Google Drive checked with a real account and opened to everyone

- On the real phone with test databases: signing in, making a database, saving, opening it again, and choosing,
  opening and saving a file that another app had put into Drive. The app did not see that file before.
- The real Drive refuses an upload over a newer version (412), also for an upload in parts when the change
  comes in the middle of it. A temporary build tried this; none of it is in the app.
- The website's privacy page is published, and the registration is in production: any Google account can sign in,
  and Google asks for no review. Google does not show the app's name and logo until the branding is verified.
- Not checked on the real service: a file above 8 MB, opening without a connection, shared drives.

## 2026-12-22_210021_1797969621 Android: Google Drive built in

- The Android app can sign in to Google Drive as well (D37). The user chooses a database on Google's own
  page, and the app sees only the chosen files and those it made. No Google library.
- Saves name the version they replace through the older version 2 of Drive's interface; version 3 cannot.
- Unit tests, lint and a release build pass; the cloud and app tests pass on Android 14 and 16 and with 16 KB pages.
  All of that is against a simulated Drive (`FakeDrive`).
- Registered at Google in testing status, with one test user. Google's page accepts the app and its return address.
  A real sign-in, opening and saving, and whether the real Drive refuses an upload over a newer version, are not
  checked yet.
- The website's privacy page now describes the Android app's cloud storage. Not published yet; Google wants
  that page before everyone can sign in.

## 2026-12-22_181025_1797959425 Internal TestFlight 1.0 (9)

- Mac and iPhone 1.0 (9) are in internal beta testing: the Mac search freeze fix, files with
  AES-KDF that other KeePass apps open again, and passkeys and the QR scanner on iPhone.
- Package checks and Apple validation passed. Searching a large real database on the Mac, and
  a passkey on a real iPhone, remain hand checks. No public submission.

## 2026-12-22_173502_1797957302 Dropbox checked with a real account

- On the first real phone, with a test database: browsing folders, making a database, saving an
  entry, finding the file by its ending and opening it again from Dropbox all work.
- Not checked on the real service: a change from a second device at the same moment, opening
  without a connection, a team's space and a file someone else shares.

## 2026-12-22_170241_1797955361 Android: Dropbox built in

- The Android app can sign in to Dropbox as well (D36): list, open, save, create, merge a change
  from another device, and open the last version seen without a connection.
- OneDrive and Dropbox share their code for safe downloads, saves and waiting. The same tests of
  the app's saving run against both simulated services.
- Characters a file name cannot hold are replaced when a new database goes to a service.
- The app is registered ([steps](docs/ANDROID.md#registering-with-dropbox)); Dropbox took the
  redirect address with the app's own scheme, and the owner's first real sign-in worked. Saving
  and simultaneous changes in a real Dropbox are not yet checked with a test file.
- The owner also saved a passkey on the phone.

## 2026-12-22_155320_1797951200 Android: OneDrive built in

- The Android app can sign in to OneDrive itself, list the databases there, open, save and
  create them (D35). A save names the version it replaces, so a change from another device is
  merged and never becomes a second file.
- The last version seen opens without a connection, and when OneDrive wants a new sign-in.
- All network code is in the new `:cloud` module. An offline version is the app without it.
- Tried with a real personal account and a synthetic database: a computer and the phone changed
  the file at once, and both changes ended up in the one file. Two faults only the real service
  showed are fixed: its search names some files twice, which crashed the list, and files others
  share live in another drive, so opening one failed. See the
  [findings](docs/work/android.md#cloud-services).

## 2026-12-22_154036_1797950436 The Android app on a real phone

- On a Xiaomi phone with Android 17: opening, editing and saving work in Downloads and through
  OneDrive. When a computer and the phone saved at once, OneDrive split off a copy; the next
  unlock on the phone merged its change into the main file and nothing was lost.
- Typed master passwords were readable by accessibility services. They get dots now, until the
  password is shown. Found on the phone; two tests now cover it.
- The app starts with the database used last instead of the list.
- A file opened from the OneDrive app is lent read-only, which only showed after an edit. The
  app now uses the access from an earlier pick of the same file (name, provider and bytes must
  match), and otherwise says on the unlock page that it cannot save and offers to pick it.
- Open: turning on the passkey provider on that phone, the passkey exchange with a computer and
  a real fingerprint. See the [state](docs/work/android.md#known-gaps).

## 2026-12-22_143900_1797946740 Windows checked on x64, and steadier dialog tests

- The Windows changes since Beta 1 (browser pairing that failed now and then, refused edits
  that stay in the form, one-time-code setup and countdown) passed 903 tests and the nine slow
  ones on a native x64 server, and 433 in ARM64 and emulated x64 runs before that. The x64
  portable files and the Store package build.
- With 48 tests at once, three dialog tests failed: they typed into a dialog before it was
  ready. They now wait until the dialog is visible and belongs to their own process. Nine
  further rounds of 426 tests passed, eight of them with that load. No app code changed for it.
- The packaging privacy scan stops on a build account named "Administrator", because the
  common-password list contains that word. Build releases under another account name.
- Not checked here: Windows Hello, a real hardware key, the real browser extension and the
  OneDrive client. They are in the [checklist](docs/WINDOWS-MANUAL-TESTS.md).

## 2026-12-22_141809_1797945489 The Android app

- A native Android app on the shared core (D34): opens, edits and saves databases through the
  system picker, so also from OneDrive and other cloud apps on the phone; quick unlock,
  automatic locking, backups and recovery; fills passwords and one-time codes; keeps passkeys.
  Its scanner reads the passkey QR code of another device and hands it to Google Play
  services, which phone cameras often do not. It has no internet permission.
- Tests on emulators with Android 14, 16 and 16 with 16 KB pages: 72 for files and saving, 30
  for filling and passkeys, 32 for the screens, all passing. Android 14 needed two fixes: it
  blocked the page that saves a new login, and its check for passkey providers fails with a
  system error, which crashed Settings.
- `tools/android-relay.py` passed one file between Android, `kpz` and KeePassXC, with a save the
  cloud lost and a conflict copy in between. No entry, attachment or value went missing. When
  both sides changed one entry, the newer version wins and the other is in its history.
- Not checked yet: a real phone, real cloud apps, a real fingerprint, Android 9 to 13.
  See the [phone checks](docs/ANDROID-MANUAL-TESTS.md).

## 2026-12-22_113811_1797935891 Files other apps can open again, and passkeys on iPhone

- KeePassium refused databases saved by KeePassZero ("Unsupported KDF"). AES-KDF has two
  ids; KeePass and KeePassXC write one, and we wrote the other, also over a file's own id.
  All platforms and Beta 1 are affected, for databases with AES-KDF. Argon2 databases
  are not. No data is lost: KeePassZero and KeePassXC open these files, and the next save
  in either writes the usual id. Our tests had only asked KeePassXC, which reads both.
- The iPhone AutoFill extension saves and uses passkeys. **Scan QR Code** in the app reads
  the code another device shows for a passkey and hands it to iOS; it also takes
  one-time-code setup codes (D33).
- Passed 620 Rust tests and the nine slow ones, 247 KPZUI, 15 KPZCore and 93 KPZPlatform
  tests, and the phone tests on a simulator, where iOS showed its "save a passkey" sheet for
  a code our app opened. The exchange with a real second device, and KeePassium opening a
  repaired file, are hand checks. Not in a TestFlight build yet.

## 2026-12-22_111730_1797934650 The Mac search freeze is fixed

- A search that made the entry list much longer could freeze the Mac app for 45 s. It
  happened in 1.0 (6) and 1.0 (8) too, not only in old development builds. A stack sample
  taken during a freeze showed the entry table discarding row views: AppKit's automatic
  row heights built the views of every inserted row to measure it. In the test, 540 new
  rows took 2 s and 1,800 took 17 s.
- Automatic row heights are now off while the table takes a new list (`quickRowInsertion`).
  With 3,000 entries the longest stall is under 0.1 s. Leaving them off for good was tried
  and dropped: rows trailed behind a window resize and the table became too wide.
- A window test with 900 entries fails without the fix. It opens the window before
  the unlock; a table alone in a window does not show the stall, which is why earlier
  tests missed it. The AutoFill and "Set Up Code" lists showed no stall in the same check.
- Not in a TestFlight build yet, and not yet confirmed with the owner's own database.

## 2026-12-22_101532_1797930932 Internal TestFlight 1.0 (8)

- Mac and iPhone 1.0 (8) are in internal beta testing with the one-time-code countdown
  fix, the only app change since build 7. Package checks and Apple validation passed.
  Installing it and watching a countdown remain hand checks. The Mac search freeze
  is still open. No public submission.

## 2026-12-22_100301_1797930181 One-time-code countdown runs for every entry

- The countdown and the shown code stood still for every entry but the first one opened,
  and after a save reloaded the entry. The timer started outside the view's identity, so
  a new entry never started it. This affects Mac and iPhone 1.0 (7). Copying was right:
  it reads the code for the current time.
- The gauge uses the code's own period instead of a fixed 30 seconds.
- A window test switches between entries and reloads. It failed before the fix. Passed 244
  KPZUI tests, and both apps build. Not in a TestFlight build yet.

## 2026-12-21_223745_1797889065 Internal TestFlight 1.0 (7)

- Mac and iPhone 1.0 (7) are in internal beta testing with the passkey fix and the
  layout with details below. Package checks and Apple validation passed. The iPhone
  build has no visible changes. Whether macOS and a site accept a new passkey is
  still a hand check. No public submission.

## 2026-12-21_222244_1797888164 Passkeys macOS accepts, and a layout with details below

- macOS refused every passkey made in the Mac AutoFill extension ("AuthData is missing
  a required flag") after the entry was saved, so the site never got it and later sign-ins
  did not list it. The authenticator data now sets the backup-state flag (BS) too. Earlier
  orphans must be deleted and created again. The unit tests had checked our own choice of
  flags, not what the system takes; a real registration stays a hand check.
- The AutoFill sheet says when a site accepts none of the saved passkeys for it.
- Added View > Details Below the List beside the three-column layout. The divider is
  remembered. A window test covers both layouts and keeps the search field in its pane.
- The search field crossing a divider was seen in an old development build that was
  still in use. 0.1 (3) and earlier have it; 1.0 (6) does not.

## 2026-12-21_220042_1797886842 Internal TestFlight 1.0 (6)

- Mac and iPhone 1.0 (6) carry the one-time-code setup links. The Mac build also
  brings session restore and the new search layout. Checked signatures, profiles,
  versions, the internal-only mark, the link scheme and private paths in the exported
  packages. Apple validated both and lists them in internal beta testing.
- Installing them and the hand checks remain open. No public submission.

## 2026-12-21_213533_1797885333 One-time-code setup links on Mac and iPhone

- Declare the `otpauth` link scheme, so the system offers KeePassZero under "Set Up
  Codes In". A setup link or QR code opens a sheet that suggests fitting entries,
  makes a new one or replaces a code after saying so (D32).
- The core checks links, stores the code as one undoable edit in the form the entry
  already uses and removes leftovers of other forms. Counter-based links are refused.
- macOS leaves apps in temporary folders out of its handler list. To check the
  registration, copy the build to an ordinary folder first and unregister it afterwards.
- Passed 628 Rust tests, 347 Swift tests, and the hosted and UI tests in the iPhone
  simulator, including a link stored in a new entry. Choosing the app in the system
  settings and a real site's code remain on the [Mac](docs/MANUAL-TESTS.md) and
  [iPhone](docs/IPHONE-MANUAL-TESTS.md) checklists.

## 2026-12-21_171514_1797869714 Published 1.0 Beta 1

- Published the [prerelease](https://github.com/Balls0fSteel/KeePassZero/releases/tag/v1.0.0-beta.1)
  and checked all seven downloads and the independent Pages deployment.
- Changed Mac CI to check the stripped archive. Plain builds retain local
  debug paths. No Apple binary was uploaded. See the [publication checks](docs/work/done/beta-1.md).

## 2026-12-21_170019_1797868819 1.0 Beta 1

- Prepare the first public source beta and unsigned Windows portable downloads.
  See the [beta guide](docs/BETA.md) for checksum verification and device tests.
- Apple binaries stay in private TestFlight. Linux packages remain local builds.
  The website workflow validates the site. Publication uses the independent
  Pages branch. Enabled private security reports before publication.

## 2026-12-21_101407_1797844447 iPhone editing and internal TestFlight

- Added entry editing, new groups, undo and redo for existing phone databases.
  Coordinated saves verify the replacement, keep encrypted backups and merge
  compatible changes to the original. Recovery can export a separate copy.
- Backgrounding keeps valid unfinished edits in encrypted recovery. A refused
  lock covers the editor until the user can authenticate or retry storage.
  The phone AutoFill provider reads its file index from the shared Keychain.
- Passed 16 hosted and two UI tests in the simulator and 336 shared Swift tests.
  Apple confirmed 0.1 (5) in internal testing. See the [implementation notes](docs/work/done/iphone-editing.md)
  and [device checklist](docs/IPHONE-MANUAL-TESTS.md). Use disposable files.

## 2026-12-21_092551_1797841551 iPhone preview

- Added an iOS 26+ read-only app with Files, optional Face ID or Touch ID
  Quick Unlock, and password and one-time code AutoFill. Database access goes
  through Files and the user's provider. Backgrounding locks the vault.
- Verified simulator builds, local fixture unlock, restored selection and lock,
  AutoFill model results, the unsigned device build and shared Mac Swift tests.
  See [implementation notes](docs/work/done/iphone-preview.md) and the
  [physical iPhone checklist](docs/IPHONE-MANUAL-TESTS.md) for what remains.

## 2026-12-20_231904_1797805144 Desktop sessions and Mac search

- Restore group and entry after authentication on Mac, Windows and GTK. The Mac
  also remembers expanded branches and smart lists. Search now stays within
  the detail column. A focused welcome window offers configured Touch ID when
  it takes a locked database.
- Support Windows file association and multiple Linux launch paths. Fix the
  Windows settings fallback when a file blocks the new directory. Check
  signed test runners against their actual signature and version metadata.
- See [desktop session checks](docs/work/done/desktop-sessions.md).

## 2026-12-20_225124_1797803484 Finder support for Mac databases

- Register KeePassZero as an alternate editor for KDBX files. Finder opens
  use the same bookmarks and tabs as File → Open, including when a file
  arrives before the first window connects. Keep the user's default intact.
- Check the document declaration in the exported installer. All 334 Swift
  tests passed, including cold launch routing, multiple files and repeat opens.
  Apple validated the internal 0.1 (3) installer and confirmed the build
  is in beta testing for the existing group.

## 2026-12-20_211706_1797797826 Continuous graphical Nextcloud sync across accounts

- Verified live edits, offline conflicts, three concurrent writers, notification
  delivery, session restart and folder permissions on [three Linux desktops](docs/work/done/linux-nextcloud-desktop.md).
- Documented delayed permission changes, recovery of refused edits and local
  checkpoints after revocation. Updated the [manual checklist](docs/LINUX-MANUAL-TESTS.md#nextcloud).

## 2026-12-20_205004_1797796204 Independent Linux Nextcloud clients

- Exercised real conflict copies, concurrent uploads, interrupted downloads,
  unsafe replacements and recovery in the [Nextcloud trials](docs/work/done/linux-nextcloud.md).
  Three writers and a fresh fourth client agreed on all 20 file hashes.
- A retry recovered an incomplete batch after SQLite locking. Used PostgreSQL
  for the larger scenarios. Documented how newer edits can reappear after a
  server rollback and updated the [manual checks](docs/LINUX-MANUAL-TESTS.md#nextcloud).

## 2026-12-20_202740_1797794860 Three independent Linux terminal clients

- Ran all nine terminal test groups on three native x86-64 guests. Rotated
  their open, locked and closed roles through three rounds of delayed edits,
  duplicate deliveries, stale and damaged siblings and replay of a complete file.
- Added the [three-client scenario](docs/work/done/linux-replicas.md) to
  the Linux CI job using isolated local processes. The same test supports
  SSH hosts. Actual OneDrive delivery between independent clients remains open.

## 2026-12-20_201932_1797794372 Linux OneDrive shared-folder trials

- Verified saves, automatic merges and checkpoint recovery with the Linux
  previews on Debian and Ubuntu through one Mac OneDrive client. Confirmed
  uploads, downloaded the online-only results and checked them with KeePassXC.
- Both guests refused edits on online-only files until the host downloaded
  them. Added [remount instructions](docs/work/done/linux-onedrive.md) and
  separated completed checks from [two-client tests](docs/LINUX-MANUAL-TESTS.md#onedrive-and-late-changes).

## 2026-12-20_194445_1797792285 Linux automatic merging and OneDrive conflict copies

- GTK and the TUI reconcile stable file replacements and recognized siblings
  while browsing, then use an encrypted per-path checkpoint on the next unlock.
  Static CLI writers share this recovery state. Read commands remain read-only.
- Shared the Windows probe and authenticated copy checks. Both desktops now
  leave sets larger than eight for review. Kept conflicting files untouched.
- Rebuilt both architectures and tested on Debian and Ubuntu, with x86-64 under
  emulation. See [VM results](docs/work/done/linux-sync.md) and the remaining
  [two-device OneDrive tests](docs/LINUX-MANUAL-TESTS.md#onedrive-and-late-changes).

## 2026-12-20_145457_1797774897 Static Linux CLI and terminal editor

- Built [one executable per Linux architecture](docs/LINUX-TERMINAL.md) for
  commands and full-screen editing. Shared GTK session and recovery code,
  added automatic CLI backups, and ordered recovery copies within each second.
- Fixed a prompt race found under emulation by disabling echo before displaying
  the static CLI prompt. Blocked hidden confirmations in undersized terminals.
- Verified native ARM64 in two VMs, emulated x86-64, isolated roots, SSH,
  GNU Screen, concurrent GTK edits, idle locking and independent KeePassXC
  reads. See [test details and release gates](docs/work/static-terminal.md).
  The binaries and archives remain local pending native and licensing checks.

## 2026-12-20_141625_1797772585 Linux editing, backups and recovery

- Added independent entry editors, group creation and renaming, verified saves,
  encrypted drafts, rolling backups and exclusive recovery in the [GTK client](docs/LINUX.md).
  The desktop clients share snapshot, merge, staging and recovery helpers.
- Confirmed a second edit after KDBX 3.1 conversion by reopening the verified
  4.1 file with the existing credentials. Fixed focus loss in closing editors.
- Made the portable Windows watcher test exercise a definite timestamp change.
  Equal-metadata replacements retain their separate content-probe test.
- Exercised both [Linux builds](docs/work/linux.md) through recovery and proved
  static CLI builds for both architectures. Recorded the [combined terminal plan](docs/work/static-terminal.md).

## 2026-12-20_135441_1797771281 Linux GTK 4 reader and AppImage builds

- Added an opt-in [Linux preview](docs/LINUX.md) with password and key-file
  unlock, browsing, search, timed codes, clipboard expiry and locking. The
  reader leaves databases unchanged. D28 scopes the Linux dependencies.
- Built local ARM64 and x86-64 AppImages with pinned runtimes and checksums.
  Recorded [VM results and limits](docs/work/linux.md) and a
  [manual checklist](docs/LINUX-MANUAL-TESTS.md).
- Removed a race from the CLI overwrite refusal test. It now verifies the
  specific early refusal without writing into a potentially closed pipe.

## 2026-12-20_133108_1797769868 Linux feasibility

- Verified the Rust workspace on Linux and exercised a temporary two-window
  GTK 4 client with a synthetic edit, verified save, backup and reopen on ARM64
  and emulated x86-64. Recorded [estimates and packaging checks](docs/work/done/linux-feasibility.md).
  No application dependency or release target changed.

## 2026-12-20_095124_1797756684 Mac entry windows and resizing

- Double-click, Return and Command-E open independent resizable editors.
  Reopening a draft brings it forward. Editors check for conflicting changes
  before saving or deleting. Explicit closes and locks ask about drafts.
- Set a smaller minimum height for database windows and let tall forms scroll.
  One-time codes keep their digits together and move the countdown below when
  space is tight. Added compact layout snapshots and editor lifecycle tests.
- Included [manual window checks](docs/MANUAL-TESTS.md) for the next beta.
  The existing internal build is unchanged.

## 2026-12-20_093015_1797755415 Release privacy review

- Removed unrelated project references and temporary branch identifiers from
  unpublished history. Updated revision links and normalized Git dates to UTC.
  The public licence and website histories are unchanged.
- Remapped Rust build paths for Apple releases. The bundle check rejected the
  old internal export and passed a fresh universal archive.
- Tightened local file checks and restricted website and Windows artifact
  contents. See the [review and release checks](docs/work/done/release-privacy.md).

## 2026-12-20_091405_1797754445: Website live and linked from the Mac draft

- Published just the website on a separate GitHub Pages branch. Verified the
  homepage, support, privacy, download and donation pages and their assets.
- Confirmed three draft listing URLs and both TestFlight website URLs in
  App Store Connect. The app remains in private testing.
- Documented anonymous Apple distribution on the site and added a test to
  prevent email addresses in rendered pages. All nine website tests passed.

## 2026-12-19_224611_1797716771: Internal testers and project website

- Verified both requested TestFlight invitations for Mac 0.1 (2).
- Selected the project’s GitHub Pages site for listing links. Added a support
  page with beta instructions and safe reporting guidance, separated donations
  from help and clarified the current beta has no purchases.

## 2026-12-19_224308_1797716588: Mac beta ready for internal testing

- After the owner answered export compliance, Apple marked 0.1 (2) ready
  for beta testing. Assigned it to the private group and verified membership.
  No testers invited. The initial release plan excludes France.

## 2026-12-19_222743_1797715663: First processed Mac TestFlight build

- Created the macOS record and a private internal group. Apple processed
  0.1 (2) as valid for internal testing only. Added synthetic-data test
  notes. Export compliance blocks group assignment. No invitations sent.
- Fixed package permissions and archived with distribution signing from
  the start. Re-signing at export had left both UI bundles development
  signed in build 1, which passed validation but failed processing.
- Added an offline `--internal` check for the packaged app, extension,
  resource bundles and browser helper against the embedded profiles.
  It rejected build 1 and passed build 2. Existing local and team checks
  also passed on the development archive.

## 2026-12-19_130034_1797681634: Keyed snapshots; second review pass on Windows hardware keys (R13-R21)

- **FFI.** `edit_snapshot` and `merged_for_save` now work for hardware-key vaults. The
  snapshot carries the device, base parts, cached keys and the open proof. A merge asks the
  device only when the disk copy's KDF differs. The Windows client dropped its keyed
  in-place path, so a failed key change rolls back.
- **Second review** (`docs/reviews/2026-12-19-whole-app.md`, R13 to R21): every finding
  fails closed, and all are now fixed.
  - R13: a key change rebases on a changed disk copy.
  - R14: a replugged key reopens on the same port.
  - R15: a lock hides the window at once and never blocks on a keyed save.
  - R16: "At start" never probes UNC or WebDAV paths (D1), and local checks are bounded.
  - R17: recovery copies are not reopened.
  - R18: HID listing runs off the UI thread; vendor and usage are rechecked on open; short
    reads are refused; `GEN_FAILURE` is a failure; product names are cleaned.
  - R19: the slot memory follows the recent list.
  - R20: the settings move retries the old-file delete, says once when it could not move,
    and is safe for two starts.
  - R21: a non-modal note at unlock for a database below the KDF floor.
- **Recovery.** A failed privacy check (a synthetic `C:\Users` path in a test, changed to
  `C:\data`) stopped the commit, and the chained cleanup then removed the worker's
  worktree. Nothing was lost: the staged tree was recovered from the object store.
- **Checks** (Mac only; the VM is being given more RAM):
  - 612 workspace tests, 293 FFI tests with `windows-ui`, 182 client tests.
  - Clippy, including `--target x86_64-pc-windows-msvc --tests`, and fmt.
  - Not run: the Windows native tests and a real key.

## 2026-12-19_122916_1797679756: Wave 8: Windows hardware keys

- **Windows** (`hwkey.rs`, new):
  - The client lists Yubico OTP interfaces through SetupDi and exchanges 9-byte feature
    reports (report ID 0 first).
  - A "Use a hardware key" choice appears in Unlock, New database and Change master key,
    with a slot choice, a touch prompt and Cancel.
  - The slot is remembered per database path, only while recent files are kept.
  - Windows Hello is hidden for these databases, with the reason.
  - Keyed saves run off the UI thread. Locks and drafts write without asking the key (R1),
    and lock or close cancels a key wait (R9).
  - Database settings warn below the D27 floor, and the same numbers save on a second Save
    (R6).
- **Limit:** the FFI refuses edit snapshots for keyed vaults, so the client edits them in
  place, with the consequences listed in PLAN. Next: snapshots with a key in the FFI, and a
  review pass on this code.
- **Checks.**
  - Mac: 612 workspace tests, 167 client tests, Clippy, fmt.
  - VM: Clippy, the release build, and 243 client tests in 4 of 4 runs.
  - Not run: a real key.

## 2026-12-19_120620_1797678380: Wave 8: hardware keys (M7), whole-app security review, Windows settings, release notices

- **D27.** Hardware keys use the YubiKey OTP HID interface (8-byte feature reports). The
  exchange is in Rust (`kpz_hwkey::otp_hid`, FFI `YubiKeyOtp` over a foreign `HidReports`),
  and the platforms only move raw reports. Windows settings now live in `%LOCALAPPDATA%`. A
  weak-KDF floor warns: Argon2 below 32 MiB or below 2 passes, AES-KDF below 100,000 rounds.
- **Protocol.** It was first written from memory. A review against Yubico's BSD-licensed
  `ykcore/ykdef.h` and `ykcore.c` confirmed the constants and the frame, and found that the
  payload CRC must go out as computed, not inverted. The simulator had shared that mistake,
  and a real key would have rejected every challenge. Still unverified: the CRC residual
  value, the pad byte, and the OTP interface's HID usage. All of it needs the owner's
  real-key check.
- **Vault.** `changeCredentialsWithHardwareKey` adds, keeps, replaces or removes a key in one
  edit. The new device is asked before anything changes. A no-renew save (recovery copy) of
  a key vault needs no device (review R1).
- **Mac.**
  - Transport: `YubiKeyHID` over IOKit, created only when a key is chosen. Callbacks are
    retained until the cancel handler runs, and IOReturn codes are taken from the SDK. The
    app gains the `com.apple.security.device.usb` entitlement. The spike expects an Input
    Monitoring prompt at the first open.
  - Screens: unlock, New Database and Change Master Key work with a key. Touch prompts have
    Cancel. The slot is remembered per database. Database Settings warn on a weak KDF.
  - Locking: a lock works with the key unplugged, because the recovery copy keeps the seed.
  - The licence and notices are in the bundle, with a Help window. The check is in
    `check-mac-bundle.sh`.
- **Windows.**
  - Settings move to `%LOCALAPPDATA%` once, copied and read back before the old file is
    removed. An "At start" choice reopens the databases that were open, each locked.
  - Copied secrets skip Win+V history and cloud sync.
  - Browser prompts name a parent only when its Authenticode signature verifies.
  - Idle pipe clients time out, and the oldest idle one is evicted when all slots are full.
- **Review** (`docs/reviews/2026-12-19-whole-app.md`): R1 to R12 are fixed, documented, or
  left with a status line (R2's save-time re-ask: documented why not).
- **Release paperwork.**
  - `THIRD-PARTY-NOTICES.md` is reconciled with every shipped artifact and now carries the
    full licence texts.
  - The Windows release and MSIX carry `LICENSE.md` and the notices.
  - New `docs/WINDOWS-GUIDE.md`, and the Mac guide matches the UI.
  - RUSTSEC-2026-0620 (`curve25519-dalek` nightly-only AVX-512 backend) is ignored with its
    reason in `deny.toml` and `.cargo/audit.toml`.
- **Checks.**
  - Mac: 612 workspace tests, 141 client tests, Clippy, fmt; Swift 15/92/220; the app builds
    with the notices.
  - VM: workspace Clippy, and client tests 210 passed in 4 of 4 runs.
  - Not run: a real YubiKey, or a signed build.
- **VM.** Another session's desktop wrapper hung waiting for its done-file. Our runs used a
  runner with its own task and file names, and left that wrapper alone.

## 2026-12-19_102434_1797672274: Store-version guide, project website, funding by donations (D26), Mac Support pane

- **Windows Store-version guide.** "About the Microsoft Store version" shows once at the
  first start and again from File > About the Store version, never in the portable
  edition. It explains the missing browser extension and that app data lives inside the
  app (removed on uninstall, databases untouched), advises backups and checking Recover
  before uninstall, and says both editions can be installed. Setting
  `store_guide_shown`. VM (worker): 193 client tests 4 of 4, clippy, release build. Mac:
  572 tests, 129 client tests, fmt, Clippy. The modal itself has not been seen on screen.
- **Website** (`site/`, GitHub Pages): Home, Download, Privacy,
  Support and 404, with no scripts, cookies or outside requests. `site/build.py`
  (standard library) fills the repository, site address and the newest release's Windows
  links at build time, and says "No release yet" until then. Its tests pass, and the link
  test now also refuses any outside `src`. `docs/WEBSITE.md` has the owner's one-time
  GitHub setup. It is not live until the owner pushes and enables Pages.
- **D26:** KeePassZero is free, with nothing locked, and funded by donations through
  GitHub Sponsors and PayPal: `.github/FUNDING.yml`, the README and the Support page.
  These links are an owner-approved exception to the no-account-names rule (`AGENTS.md`).
  The Apple apps offer optional App Store support purchases instead of donation links.
  The Windows apps carry no donation link.
- **Mac Support pane** (`SupportStore`, `SupportModel`, `SupportView`): StoreKit 2 tips or
  a support subscription that unlock nothing, one tab in Settings, hidden while
  `KPZ_SUPPORT_PRODUCTS` (in `Local.xcconfig`) is empty. StoreKit is untouched until the
  user first opens the pane. A local `Support.storekit` file uses fake IDs. Swift
  15/77/193 tests pass; unsigned `xcodebuild` succeeds. Sandbox and the owner's App Store
  Connect steps remain (`docs/work/support-purchase.md`).
- The Windows VM remained in use by another test.

## 2026-12-19_091950_1797668390: Store edition of the Windows client (D25)

The owner chose separate storage for the Microsoft Store edition.
- **D25:** the Store edition keeps its app data in the package's private store (no
  `unvirtualizedResources`), and an uninstall removes it. It has no browser support.
  Both editions are the same binary, and the edition is detected at run time.
- **Code** (`edition.rs`):
  - `GetCurrentPackageFullName`, cached; any error counts as portable.
  - In the Store edition the browser server refuses to start, so no pipe is ever
    created, and a stored `browser_support = true` is reset. Settings shows the option
    disabled, with "Browser support: not available in the Microsoft Store version; the
    portable download from GitHub has it." File > Browser integration gives the same
    explanation.
  - The Hello key and probe names are `KeePassZeroStore//...` in the Store edition. The
    portable names are unchanged; a test pins them.
  - The Recover status line adds "Backups and drafts are kept inside the app and are
    removed if you uninstall it."
- **Real MSIX install in the VM** (owner's permission; throwaway self-signed
  certificate, removed afterwards with the package):
  - the packaged app reset a seeded `browser_support: true` and made no pipe;
  - its `settings.json` landed in `Packages\<package>\LocalCache\Roaming\KeePassZero`
    and the real `%APPDATA%` folder was never created;
  - an in-process HKCU write was invisible outside the package, which confirms the
    reason for D25. A child process breaks away by default: its writes were visible;
  - a replace done the app's way (temp file, then rename) on a file outside the package
    worked normally (by a stand-in exe, because the UI can't be driven without clicks);
  - uninstall removed the package folder and left the outside file's SHA-256 unchanged.
- **User-facing words** (drafts, nothing published):
  - `packaging/windows/listing/description.md`: the Store listing, with a plain "Store
    version" paragraph;
  - `packaging/windows/listing/download-page.md`: a "Which Windows download?" table, the
    hash check and the SmartScreen note;
  - the release checklist gained edition checks and the download-page step. It now also
    lists the proxy exes for the GitHub release (they were missing).
- **Checks:**
  - Mac: 572 tests, fmt, Clippy.
  - Windows VM: 571 workspace tests (worker), client tests 190 in 5 of 5 worker runs and
    2 of 2 runs on merged main, Clippy for the workspace and the client, release build,
    `package.ps1` with matching hashes.
- **Hand checks left:** the Store-edition UI texts on screen, a real save from the
  packaged app, Hello in both editions, and both editions editing one database.

## 2026-12-19_014159_1797640919: Wave 7 phase 4: security review of the new Windows code, and fixes

A read-only review found 8 real issues; the orchestrator confirmed the top four in the
code before the fix worker started.
- **Browser edits could be lost (high).** Three paths:
  - after a save, the old gate reopened before the vault was replaced;
  - a lock checked dirty without waiting for requests still inside;
  - a 1.5 s timeout locked the window, or dropped the edit.
  Now the old gate stays shut until the new vault attaches, and a lock waits up to 5 s
  and then checks again just before locking. A busy snapshot retries on later ticks
  (20 s patience) and never locks; at lock time it stages a draft in Recover. Native
  tests cover each path.
- Session lock, suspend, logoff and idle now close open dialogs: forms, the
  generator, message boxes and file dialogs (by owner timer). Typed form content is not
  kept.
- The pipe accept loop survives clients that connect and drop at once; `WAIT_FAILED` is
  an error, not a stop.
- Hello: no more `NCRYPT_OVERWRITE_KEY_FLAG`. Availability is probed by opening the key
  or with a separate never-finalized probe name. Expired and stale files are swept at
  start.
- Packaging ships `keepasszero-proxy` (portable exe and MSIX; listed in `SHA256SUMS`
  and the privacy scan). The proxy refuses a pipe server owned by another user.
- Same-file detection uses 128-bit file ids (`FileIdInfo`), and the text fallback is
  canonical. Masked boxes clear their undo buffer, the generated key-file hex is
  zeroized, and an unreadable settings file is never overwritten.
- **Intermittent test failures, cause found.** On the VM, transient sharing violations
  (80 times) and access-denied errors (27) hit `ReplaceFileW` and the checkpoint rename
  on files just written. That is probably a scanner, but nobody identified it. Each
  failure marked the checkpoint failed and kept a pending copy, and real users would
  have seen "Local checkpoint unavailable" too. `retry.rs` now retries those operations
  8 times with 20 ms to 1 s backoff. Main before the fix failed 5 of 8 client runs; after
  it, 14 of 14 passed (10 by the worker, 4 on merged main).
- Mac: 572 + 9 slow tests, fmt, Clippy (all the changes are Windows-only, so the
  XCFramework and Swift were not rebuilt). Windows VM: 571 workspace tests, 185 client
  tests 4 of 4, clippy for the workspace and the client, release build; `package.ps1`
  ran end to end with all 4 hashes matching (worker).
- Left for the owner (PLAN question 0a): MSIX virtualisation, settings in roaming
  `%APPDATA%`, a KDF-floor warning. Hand checks: the real Hello prompt and two databases
  with one key, Chrome, Edge and Firefox pairing, a file dialog closing on lock, pipe
  squatting by a second user, and MSIX install.

## 2026-12-19_005310_1797637990: Wave 7 phase 3b: browser support in the Windows UI

- One pipe server per process, started and stopped by the Browser support setting (off by
  default). A new connection binds to the unlocked window used last. Locked windows and
  windows that are saving, locking or closing never answer.
- File > Browser integration: Install and Remove per browser. It warns when another app's
  registration would be replaced and says that the extension IDs are unverified.
- Questions name the asking process; Deny is the default; errors, closing and timeouts are
  refusals.
- Each vault has a gate. It closes before every save snapshot, lock and close: new requests
  and waiting questions are refused, and requests already inside get up to 1.5 s. Dirty
  is a live revision check. Browser edits save through the verified path (`saving::Flush`)
  and merge with outside changes. A lock saves first. A save replaces the vault, so its
  browser connections close and the extension has to reconnect (not yet seen with a real
  extension).
- Open for phase 4: a request still running after the 1.5 s wait could land after a lock's
  final snapshot. `package.ps1` does not ship `keepasszero-proxy.exe`. Inside an MSIX,
  HKCU and `%LOCALAPPDATA%` writes are probably virtualised, so a browser would never see
  the registration (owner hand check, or a manifest change).
- Mac: 572 tests, fmt, Clippy. VM (the worker's runs on this exact tree): 568 workspace
  tests, 171 client tests, clippy clean. 2 of 11 client runs failed: one known
  intermittent test each time, plus once a test of the worker's own that it has since
  fixed.

## 2026-12-19_002641_1797636401: Wave 7 phase 3a: Windows Hello quick unlock (D23)

- `hello.rs`: an RSA-2048 key in the Microsoft Passport key storage provider (NCrypt
  through `windows-sys`, no new dependency) signs SHA-256 of a random 32-byte
  per-database challenge with PKCS#1 v1.5 (deterministic). SHA-256 of that signature is
  the DPAPI entropy for the D20 material (`CryptProtectData`, current user, no UI).
  Blobs live in `%LOCALAPPDATA%\KeePassZero\quick\<hash>.bin` with a versioned clear
  header (challenge, dates, KDF fingerprint) repeated inside the encrypted part.
- Written after a password unlock (one gesture), refreshed after saves without a
  gesture (the entropy stays in memory until lock), removed on master-key change,
  "Forget Windows Hello", Hello switched off, or any failure that can never recover;
  kept on cancel. Hardware-key vaults never get one. Expiry is a fixed 7 days.
- Hello is not set up in the VM: key creation answers `NTE_BAD_KEYSET`, so the real
  prompt, key and signature determinism are owner hand checks
  (`docs/WINDOWS-MANUAL-TESTS.md`). DPAPI and the quick-unlock path ran for real with a
  fake signer.
- Mac 572 tests, fmt, Clippy. VM (by the worker on this exact tree): 568 workspace
  tests; 150 client tests; clippy clean. Intermittent failures are growing: 3 of 14
  client runs failed one `saving.rs` test each on the `pending-` copies assertion, and
  2 of 11 runs on the previous main failed native window tests. Open for the phase-4
  fix worker.

## 2026-12-18_235638_1797634598: Wave 7 phase 2: Windows settings, recent files, separate windows

- `%APPDATA%\KeePassZero\settings.json` (version 1): lock after 1-720 minutes idle
  (default 5) or, with an explicit checkbox, never; clipboard clear 5-600 s (default 30);
  lock on minimize (on); browser support (stored, off); recent files (on, at most 10
  database paths, never key files). Atomic writes. A damaged file is set aside, a newer
  version is never overwritten, and unknown keys are kept. Values apply to every
  window at once.
- A File menu (Open, New database, New window Ctrl+Shift+N, Clear recent list,
  Settings Ctrl+,, Close window) and a recent list on the unlock screen.
- Separate windows in one process, each with its own session, lock, watcher and
  saves. Events are tagged by window; the process ends when the last window
  closes. Opening a database already open elsewhere raises that window; files
  are compared by file identity, so a hard link counts as the same file. Session
  lock reaches every window. Known limit: a modal dialog in one window delays
  the others' queued locks until it closes.
- `kpz-ffi`'s `windows-ui` feature now pulls `serde_json` (already a workspace
  dependency).
- Mac: 572 tests, fmt, Clippy. Windows VM: 568 workspace tests; clippy for the
  workspace and the client; release build. Client tests: 130 passed in 5 of 6 full
  runs. In the sixth, three native window tests failed together
  (`native_attachments_and_password_strength`,
  `native_resume_after_lock_restart_and_live_conflict` and one more); they pass
  alone and in serial runs. This is treated as a race between parallel native tests
  and is open for the phase-4 fix worker.

## 2026-12-18_233930_1797633570: Wave 7 phase 1: Windows database lifecycle, browser transport, packaging

Decisions D22 (Windows in 1.0: Store MSIX and a portable exe with `SHA256SUMS` on
GitHub), D23 (Windows Hello quick unlock) and D24 (Windows browser transport over a named
pipe; `kpz-browser` gets one `unsafe` module on Windows).

- **Database lifecycle:** new database (optional new XML 2.0 key file, never overwrites),
  change master key, database settings with bounded KDF and cipher, empty recycle bin,
  move group. A key change that meets a changed disk merges against the old key, then
  re-applies the new key; if the disk key differs too, the file is left alone and a
  draft is kept.
- **Browser transport:** a per-user named pipe (SID-derived name, owner-only DACL,
  first-instance flag, remote clients rejected), and only `keepasszero-proxy.exe` from
  the app's folder is accepted. The same limits as the Mac. Registry manifests under
  HKCU for the Chrome family and Firefox; an existing KeePassXC registration is
  detected. Not wired into the UI yet.
- **Packaging:** `tools/windows/package.ps1` builds x64 and ARM64 exes with
  `SHA256SUMS` and unsigned Store MSIX packages (placeholder identity; the real one
  stays local). It scans for personal paths. The exe has an embedded manifest and
  version info. A CI job runs only when started by hand or on a tag, and publishes
  nothing.
- Mac: 572 Rust tests, fmt, Clippy. Windows ARM64 VM: 568 workspace tests, 111 client
  tests twice, clippy for the workspace and the client, release builds of the client
  and the proxy. The packaging run made both exes and MSIX packages, and their hashes
  matched. Nobody has looked at the new forms yet, and the MSIX has not been
  installed.

## 2026-12-18_225211_1797630731: Windows tags, custom fields, history and review fixes

- **Windows editor:** tags (split on `,` or `;`, de-duplicated), custom fields
  (protected values replace-only, standard, one-time-code and passkey names refused
  and hidden) and entry history (list, compare by field name without values,
  restore, delete). A merge that loses a custom-field or tag edit keeps a draft.
  The window is now at least 780 x 720.
- **Windows review fixes:** attachment Save as refuses the open database, its key
  file and the backups folder (by file identity, so hard links count), writes off
  the UI thread and removes stale temporary copies. A failed new-entry edit is
  undone completely in memory.
- A test that picked the first pending file now picks the newest (it flaked when a
  save interrupted by a lock left an older one).
- Mac: 572 Rust tests plus 9 slow, fmt. Windows ARM64 VM: 563 workspace tests, 69
  client tests (twice), clippy for the workspace and the client, release build. Two
  existing KDF cancel-timing tests (1 s bound) failed once on a freshly booted VM and
  passed on rerun. None of the new dialogs has been looked at by a person yet.

## 2026-12-18_223157_1797629517: Security review of the new code, and its fixes

A read-only Sonnet review of today's browser, hardware-key, budget, merge and Windows
code found one high and several medium issues. Two workers fixed them with
regression tests (eight of which failed on the old code).

- **High (rule 1):** browser edits reached the vault before the editor knew, so a lock
  or a merge in flight could drop them. Dirtiness is now read live from the vault
  revision at lock, close, quit, save and merge. A gate refuses browser requests
  while an editor closes, and requests already running are waited for and saved.
- **Browser:** fills, updates and one-time codes match only the host the consent
  names (Domain level leaked sibling subdomains). Saving `{REF:` values is refused,
  and existing references fill as literal text. One-time codes need the page URL
  and a matching entry. The consent site uses the matcher's own URL parser. The
  session re-checks the paired key on every use and keeps its nonce memory across
  key exchanges. Decrypted messages are wiped after use.
- **Mac socket:** the peer must be the bundled proxy (path, and the team signature
  in signed builds). There are limits on clients and open prompts. The socket is
  bound in a private folder, another live server's socket is never unlinked, and
  prompts name the asking app. Unverified extension IDs show a warning.
- **Hardware keys:** before the first save of a session, the device must answer the
  open-time challenge as it did at open, so a swapped key cannot silently re-key the
  file (`HardwareKeyMismatch`). Argon2 salts other than 32 bytes are refused.
- **Engine:** gunzip charges the budget before it allocates, and the inner-header
  copy is charged.
- Open, for the Windows lane: attachment Save as can overwrite the database, and a
  failed edit can leave an empty entry in memory.
- 572 Rust tests plus 9 slow, fmt, Clippy, 15 + 76 + 184 Swift tests (the socket and
  UI suites three more times), unsigned Debug app build.

## 2026-12-18_220922_1797628162: Road to 1.0, wave 4

- **M8 on the Mac:** the proxy computes its socket path from the app group set at build
  time (`Local.xcconfig` only), so nothing is written into the bundle. An owner-only
  Unix socket listener in KPZPlatform, off by default. A Browser settings tab with
  pairing, Revoke and per-request consent sheets (Deny is the default; a timeout
  refuses). Manifests are installed through an open panel with a kept bookmark. A
  Run Script phase embeds a universal proxy (user-script sandboxing is off for the
  app target; to revisit). A browser lock request now saves before locking; the FFI
  used to drop unsaved edits there.
- **Windows:** a password generator dialog (characters or passphrase), a live
  strength line, and attachments (add up to 16 MiB, save as with a warning, remove)
  through the verified save path. A merge that loses an attachment keeps a draft.
- Fixed a Unix-only socket-path test that failed on Windows (backslash joins).
- Mac: 558 Rust tests plus 9 slow, fmt, Clippy, 15 + 71 + 175 Swift tests, unsigned
  Debug app build. Windows ARM64 VM: 549 workspace tests, 51 client tests on the
  desktop, clippy for the workspace and the client, release build. Nobody has tried
  the new Windows dialogs or the browser flow by hand yet.

## 2026-12-18_214946_1797626986: Road to 1.0, waves 1 to 3 (Sonnet workers)

Sonnet workers built each piece in its own worktree; the orchestrator reviewed every
diff, reran the tests on merged `main` and merged. Gap list: [road-to-1.0](docs/work/road-to-1.0.md).

- **M7 hardware keys (Rust half):** new `kpz-hwkey` crate: `ChallengeResponse` trait,
  `SoftwareKey` fake, unlock and save flows that ask the device again for every renewed
  KDF seed (D18) and fail before writing when it is missing. CLI `--hwkey-fake` (secret
  from the environment, test only). FFI `HardwareKey` callback interface,
  `openWithHardwareKey`, `createWithHardwareKey`; quick unlock and credential changes
  are refused for such databases. The KeePassXC convention is still unverified.
- **M8 browser (engine half):** new `kpz-browser` crate with the KeePassXC-Browser
  protocol as a state machine, written from the published protocol document only
  (D5): framing, NaCl box with nonce checks, pairing and per-site consent never
  auto-allowed. FFI `BrowserConnection` over the vault (associations in custom data,
  `submitUrl` ignored, new logins in "Browser Passwords") and the Unix-only
  `keepasszero-proxy` relay. New dependencies: `crypto_box` 0.9 and `serde_json`.
  Review found the proxy's socket-path file cannot live in a signed bundle; being fixed.
- **M9 engine:** one memory budget for opening (2 GiB), key-file budgets, groups
  nested deeper than 128 refused, iterative walks. Indexed merge: two divergent
  40,000-entry vaults merge in 0.57 s (was 7.3 s); results pinned to the old code by a
  300-case golden test, checked against the old `merge.rs` too.
- **Windows:** new, rename and delete groups, delete and move entries, through the
  verified save path with merge and recovery. Permanent deletes ask first.
- Mac: 551 Rust tests plus 9 slow, fmt, Clippy, cargo-deny (licences, bans, sources),
  15 + 62 + 168 Swift tests, unsigned Debug app build. Windows ARM64 VM: 544
  workspace tests, 38 client tests on the desktop, clippy and release build. The
  KeePassXC interop tests passed five runs in a row (one earlier failure did not recur).

## 2026-12-18_153944_1797604784: Mac AutoFill live; read-only access from M4 fixed

- First live AutoFill run (team-signed build in /Applications): the extension is
  listed and fills a password in Safari. System Settings lists a provider only when
  the containing app also has the AutoFill credential-provider entitlement.
- Passkey saving was refused for a database first opened by the read-only M4 build:
  its kept bookmark (and so the one shared with AutoFill) grants reading only. The
  app now tells that apart from a file locked on disk (`FileWriteAccess`), says so at
  unlock with **Allow Saving…**, and choosing the file again (the banner, or File >
  Open on an open database) stores a read-write bookmark, refreshes AutoFill's and
  saves what waits. The extension's message points to File > Open.
- Signing moved to a development certificate in the login keychain (no unlock step).
- KPZPlatform 63 and KPZUI 170 tests pass; signed Debug build verified.

## 2026-12-18_151336_1797603216: Windows merges across locks and restarts

- Keep a verified encrypted checkpoint per path. After successful KDBX 4
  authentication, reconcile missed revisions and compatible conflict copies
  through the existing backup and verified save path. Preserve the siblings.
  Add **Merge copy…** for ambiguous names. Document intentional rollbacks.
- Windows passed 516 workspace tests plus 8 slow tests. ARM64 and emulated
  x64 each passed 28 release tests, repeated merge checks and startup checks.
  The Mac passed 511 plus 8 slow tests. Formatting, Clippy and dependency
  policy checks passed.
- Tested both architectures through a shared OneDrive folder with synthetic
  conflict files. KeePassXC confirmed both edits exactly once. Reopening kept
  the merged bytes unchanged. The manual checklist covers independent clients
  and provider-generated copies.

## 2026-12-18_134825_1797598105: Windows trials through a Mac OneDrive folder

- Shared an isolated synthetic folder through UTM WebDAV. The ARM64 client
  merged a divergent Mac replacement. KeePassXC verified both entries exactly
  once. The emulated x64 client picked up a complete replacement without
  changing its hash. macOS reported both final files uploaded.
- The guest briefly read cached contents. Both trials took about 63 seconds
  end to end. These were local replacements on one synced Mac. A download
  from an independent OneDrive client remains a [manual check](docs/WINDOWS-MANUAL-TESTS.md#late-arrivals-through-onedrive).

## 2026-12-18_130851_1797595731: Windows merges changes delivered after saving

- Watch the same file after a successful save while unlocked. Wait for
  stable contents, defer during edits and stop on lock. A periodic hash
  catches replacements with identical size and modification time.
- Stage the exact verified local ciphertext before reconciling. Refresh
  without rewriting a complete incoming file. Save a verified merge if
  the incoming version lacks local changes. Preserve selection and idle time.
- Windows ARM64 VM passed 511 workspace and eight slow tests. Native ARM64
  and emulated x64 releases each passed 23 client tests. Mac passed 507
  plus eight slow tests. KeePassXC found both edits exactly once in the
  Windows merge. The VM simulated provider replacements. Live OneDrive
  still needs the [two-device trial](docs/WINDOWS-MANUAL-TESTS.md#late-arrivals-through-onedrive).

## 2026-12-18_123947_1797593987: Windows save-time merging and locking on failure

- Merge an authenticated revision of the same database on save. Preserve disk
  settings, keep the disk entry current on ties, retain losing local edits in
  encrypted drafts and retry once against the exact merged revision.
- Lock clears the interactive session while a save finishes. Failure before
  a verified draft exists now locks with a warning that the edit may be lost.
- Windows ARM64 VM passed 505 workspace and eight slow tests. Native ARM64
  and emulated x64 releases each launched, closed and passed 17 client tests.
  Three concurrency and lock tests passed ten more times per architecture.
  Mac passed 502 plus eight slow tests. KeePassXC verified both versions
  of a password merged on Windows. Device and provider checks remain in the
  [manual checklist](docs/WINDOWS-MANUAL-TESTS.md).

## 2026-12-18_122421_1797593061: Windows entry editing and recovery

- Added entry creation and editing, explicit 3.1 upgrade consent, background
  verified saves, encrypted backup rotation, pending drafts and new-file recovery.
  Detected conflicts stop replacement and keep the edit for comparison.
- Added bounded store reads and checked backup contents before replacement.
  Fixed the Windows crash policy and covered it in Windows CI.
- Windows ARM64 VM passed 499 workspace tests and eight slow fixtures.
  Final ARM64 and emulated x64 releases each passed 11 client tests and
  launched and closed. Mac passed 498 plus eight slow tests. KeePassXC
  confirmed a Windows-edited synthetic entry. Real provider and device
  trials remain in the [manual checklist](docs/WINDOWS-MANUAL-TESTS.md).

## 2026-12-18_120155_1797591715: Native Windows read-only preview

- Added an opt-in Win32 desktop executable to the FFI package. File selection,
  background unlock, cancellable sessions, groups, search and copy commands
  use the shared vault. The executable never writes database files.
- Added timeout, session and suspend locking, clipboard expiry and an exclusion
  marker for Windows history and sync. Live clipboard checks remain manual.
- ARM64 and x64 Release builds compiled on Windows 11 on Arm. Three tests
  passed on each architecture, x64 under emulation. The host workspace passed
  491 tests with the feature enabled. Added a Windows CI job and
  [build and manual checks](docs/WINDOWS.md).

## 2026-12-18_113823_1797590303: Mac recovery and release checks

- Export separate encrypted copies from Settings even when the source file is
  missing. Include shared AutoFill backups. Verify backups before rotation,
  keep unsaved edits out of rotation and limit discard to the copies shown.
- Bound key-file, backup and attachment reads. Reject duplicate attachment
  names and partial batches. Surface attachment errors. Validate XML names
  and the database root and avoid quadratic attribute lookups on write.
- Add a universal Mac icon, bundle verification in CI, a 10,000-entry release
  workload, updated fuzz lockfile, user guide and manual release checks.
- 489 standard and 8 release Rust tests, 241 Swift tests, format, Clippy,
  eight short fuzz runs, dependency policy and local Release archive passed.
  Two unmaintained development dependencies remain. Signed rebuilds stopped
  at codesign. See [release evidence](docs/work/mac-release.md).

## 2026-12-18_112245_1797589365: Signed Mac build and editor improvements

- Provisioned both targets for development. Verified both profiles, signatures,
  shared entitlements, app launch and AutoFill registration. Live fills and the
  OneDrive trial are still pending.
- Added field comparisons against the current entry. Rust compares protected fields
  without sending their values to the view. Added tests for redaction and changes
  in protection. The picker now offers embedded custom icons.
- Copy and Use remember generator settings per mode. The generator always draws
  a fresh candidate. Drag references expire on lock and cannot move entries or
  groups in a different tab containing the same IDs.
- 488 Rust tests plus 7 release tests, 14 + 60 + 164 Swift tests, formatting,
  Clippy, ad-hoc build and team-signed build passed. Reviewed headless snapshots.

## 2026-12-18_110857_1797588537: Mac daily use and offline edits

- OneDrive comes first. TestFlight and Mac App Store only (D21). Direct remote storage
  stays after 1.0. See the [trial checklist](docs/work/mac-daily-use.md).
- Reconcile saved sibling copies after an external replacement. Refuse unrelated roots,
  conflicting recycle bins, unsupported attachment remapping and extension conflicts.
  Recheck original bytes before replacement even if size and time match. Recovery
  removes only successfully processed copies after a save.
- Added Find Next and Previous, clarified local save status and added Mac builds,
  Swift tests and an embedded extension check to CI.
- Local tests passed (488 Rust plus 7 release, 14 + 60 + 160 Swift) and the ad-hoc
  app built. Xcode has no account available for provisioning. The live provider
  trials, signed checks and first hosted CI run remain open.

## 2026-12-18_095314_1797583994: M6 AutoFill extension (Mac); built, hand checks pending

Workers (Claude Opus and Sonnet) built the passkey engine, the extension target, passkey
sign-in and registration, and the opt-in identity store; the orchestrator reviewed every
diff, wrote the shared record id and the engine review fixes, and committed. Gemini
researched the memory limits and bookmark sharing and reviewed usability; Codex reviewed
the passkey engine; a blind Opus reviewer took the extension after Codex declined.

- **Passkeys (core, FFI):** KeePassXC's five `KPEX_PASSKEY_*` fields (checked black-box
  with keepassxc-cli), P-256 from OS randomness, ES256, "none" attestation in a fixed
  hand-written CBOR shape, flags UP, UV, BE (BS clear), one canonical rp id form; new
  dependency `p256` (RustCrypto, Apache-2.0 OR MIT).
- **Extension (`apple/AutoFill-macOS`):** app group and keychain group in signed builds,
  document-scoped bookmarks to an anchor in the group container plus plain fallback
  bookmarks; password and one-time-code fill; passkey sign-in (allowedCredentials) and
  registration (ES256, excludedCredentials, group picker, D11 save before answering,
  merge once on change, no 3.1 upgrade, seed kept so the app's Touch ID stays valid).
- **Memory:** measured (Argon2 64 MiB unlock +64.5 MiB, 256 MiB +256.4 MiB, Touch ID
  +0.3 MiB). Password unlock and any KDF the extension would run are refused above 128
  MiB, with a pointer to the app.
- **Identity store:** opt-in setting; site names, user names and passkey ids only, for
  databases on the recent list; removed when turned off or dropped from the list.
- **Reviews:** passkey engine 4 findings, extension 8 (Touch ID path skipping the
  budget, identities outliving their database, read-only fallback never firing, a
  protected passkey user name reaching macOS, cancel blocked during a save, ...), sheet
  usability 16; all fixed with tests. The writer now refuses a file it may not write
  before writing anything.
- **Not possible:** saving new passwords from AutoFill (no macOS API; iOS/visionOS only).

## 2026-12-18_013422_1797554062: M5 Mac app, edit; built, hand checks pending

Workers (Claude Opus) built the engine additions, the platform save path, the entry
editor and the menus and sheets in parallel; the orchestrator wrote the session's
editing and saving layer, reviewed every diff and committed; Codex reviewed saving,
merging and undo.

- **Engine:** undo/redo (50 model copies, values stay sealed; key and header changes and
  any merge clear it), history list/reveal/restore/delete, entry icons and colours,
  group edits, database settings, custom icons (removal recorded so merges keep it
  removed), duplicate entry, `MergeConflict` (a merge that would skip ambiguous objects
  is refused whole), 3.1 flags in `VaultInfo`.
- **Saving (D11, KPZPlatform):** `DatabaseFileWriter` (one coordinated write; change check
  with digest; temp file in the item-replacement directory, `F_FULLFSYNC`, read-back,
  core verification, backup of the checked original, re-check, `replaceItemAt`; a
  fault-injection test per step), `create` that never replaces a file, `BackupStore`
  (newest N per database in the container), `FileChangeWatcher` (`NSFilePresenter`).
  The file entitlement is now user-selected read-write; database bookmarks read-write.
- **Session:** `DatabaseEditor` queues saves and merges one at a time, auto-saves after
  two seconds, merges outside changes, refreshes Touch ID material after saves; lock,
  tab close and quit save first, keep a verified encrypted copy when the file cannot
  take the changes, and stay open when neither works. Kept copies are offered at the
  next unlock.
- **Screens:** entry editor, history, groups with drag and drop, menus (Save, Undo/Redo
  routed to text fields while typing, New Entry/Group/Database, Database Settings,
  Change Master Key, Password Generator window), save state, banners, saving settings.
- **Review:** Codex found 15 problems (races between save, merge, edit and lock; silent
  loss when both save and the kept copy failed; tab close without saving; ambiguous
  merges; unapproved costly KDF in merges; backups silently off; output too large to
  reopen; pruning the newest copy after a clock change). All fixed, with tests.
- **Left:** see PLAN.md, M5 gaps.

## 2026-12-18_000241_1797548561: M4 Mac app, read; built, hand checks pending

A SWAT push: Claude workers (Opus, one Sonnet) built the parts in parallel worktrees,
Codex and Gemini reviewed; the orchestrator merged, reviewed and committed each part.

- **Project:** hand-written `apple/KeePassZero.xcodeproj` (synchronized folders, local
  packages), `Config/Base.xcconfig` with ad-hoc signing and no team, optional untracked
  `Local.xcconfig` (D10); App Sandbox with read-only user-selected files and app-scoped
  bookmarks. New packages `KPZPlatform` (OS services) and `KPZUI` (models and views).
- **App:** native window tabs per database (D8), restore locked, welcome view, unlock form
  (password, key file, cancel, Touch ID), three columns with groups, smart lists, tags,
  sortable table and detail (reveal, copy, one-time code countdown), search as you type,
  menus and shortcuts from UX.md, settings, accessibility labels; strings in a catalog.
- **Security:** clipboard concealed, transient, this Mac only, cleared only while ours
  (change count plus a random marker); locking on sleep, screen lock, screen saver, user
  switch, idle and quit; optional screen-capture block; revealed values not selectable.
- **Quick unlock (D20):** Secure Enclave key bound to the current biometric set, blob in
  a this-device-only keychain item; material of composite key, transformed key and KDF
  fingerprint; no KDF when the fingerprint matches; expiry counts from the last full
  unlock only; the first save after a fast unlock proves the stored composite key.
- **Core and FFI:** the KDF of save, verify and merge runs outside the vault mutex and
  `lock()` cancels it; key material in an `mlock`ed page; library filters (group,
  subgroups, tag, one-time codes, passkeys, expiry), tag counts; `kdf_cost`, and the app
  asks before an unusually expensive KDF (M2 review item).
- **Reviews:** Gemini on the view renders (ellipses, dates, settings footer, detail
  width); Codex security review of the platform, models and wiring: 15 findings, all
  real, all fixed with tests (attempt generations end every stale unlock; one
  quick-unlock registry; no expiry renewal; no selectable secrets; detail dropped when
  hidden; bounded file reads). A settings-sync race found by repeated test runs fixed.
- **Checks:** 445 Rust tests (7 more in release), fmt, clippy; Swift tests 14 (KPZCore),
  33 (KPZPlatform), 61 (KPZUI, eight runs clean); headless app build and a start with
  `open -g`. Touch ID, sleep and screen-lock locking and VoiceOver need the owner's hand
  checks (work file), including a one-time signing setup for Touch ID.
- **Found on the way:** `CGEventSource` idle time with `.null` measures null events, not
  input; `codex exec` waits on stdin unless it is closed; `ImageRenderer` cannot draw
  List, Table or split views (snapshots use an off-screen `NSHostingView`).

## 2026-12-17_223812_1797543492: M3 core services and FFI; M3 done

A SWAT push: Claude subagents, Codex and Gemini built parts in parallel; the orchestrator
integrated, reviewed every diff and committed per part.

- **Services in `kpz-core`:** search with field prefixes, exclusions and folding; KeePass
  field references and placeholders with depth, token and output limits; a generator for
  passwords (rejection sampling) and passphrases (EFF large word list); our own strength
  estimate (cheapest cover of words, walks, sequences, dates, repeats); HOTP/TOTP and
  Steam in every convention (`otp` URI, `TimeOtp-*`/`HmacOtp-*`, legacy `TOTP Seed`); URL
  matching by host and registrable domain (public-suffix list, own punycode, WHATWG IPv4).
- **Interop:** keepassxc-cli 2.8.0 gives our codes for every convention and resolves our
  references; for a Steam URI without `digits` it shows 6 characters, we keep Steam's 5.
- **Sealing (D12):** protected values, and values of fields named like secrets, are held
  under a per-vault session key (ChaCha20, counter nonces); other values are wiped on drop.
- **Cancellable KDF:** a `CancelToken` stops open, save, verify and merge; AES-KDF between
  rounds, Argon2 by abandoning one worker thread at a time.
- **FFI:** `kpz-ffi` (UniFFI 0.33), `tools/build-xcframework.sh` (macOS universal, iOS,
  simulator) and the `KPZCore` Swift package; the roadmap acceptance test passes. Secrets
  cross as `Data` where Swift can keep them so, and incoming secrets are lifted into
  wiping types.
- **Decision D19:** MPL-2.0 allowed for unmodified dependencies and data (UniFFI, the
  public-suffix list).
- **Reviews:** three blind reviews found 18 issues, all fixed; the worst let an `https`
  credential be offered to `http:user@host` or a non-web URL, and let hex IPv4 hosts share
  a "registrable domain". Fixing them turned up a writer bug: text beside child elements
  was not written, so verification refused to save such a file. Write-up:
  `docs/reviews/m3-services.md`.
- **Open:** `lock()` waits for a running save (M4); `mlock` (M4); a larger
  common-password list needs the owner's word.

415 Rust tests (7 more in release) and 12 Swift tests pass; `otpauth` and `refs` fuzzed 15
minutes each. The work file moves to `docs/work/done/`.

## 2026-12-17_002103_1797463263: M2 security review; M2 done

Three reviewers on separate slices, each blind to the others: a Claude Opus subagent
(crypto wiring, keys, secret hygiene), Codex (hostile input), Gemini (safe saving, CLI,
secret leaks). Write-up with every finding and its status: `docs/reviews/m2-engine.md`.

- **Fixed, high:** end of input on `--password-stdin` gave an empty password; `kpz
  create` could replace a file that appeared while it ran (now `kpz_store::save_new`,
  which ends with a hard link and never replaces).
- **Fixed, medium:** the engine refuses to save with no credentials; save verification
  compares the whole document and every attachment; KDBX 3.1 plaintext no longer left in
  grown buffers; `set` keeps passwords protected; `passwd` merges with the old
  credentials; read-back and chmod of the temporary file go through its handle; new
  backup folders are 0700.
- **Fixed, low:** group nesting limited to 128 levels by edits; CDATA and references in
  XML key files; further unwiped copies; a panic in `gunzip` with small limits; output
  and exit-code details of `kpz`.
- **Accepted:** data after the final HMAC block ignored; two non-constant-time
  comparisons that reveal nothing; header `Debug` shows data stored in clear; gzip state
  not wiped; no lock across the final check and rename.
- **Planned:** session-key encryption of protected values and the remaining plain
  strings (M3); KDF cost confirmation (M4, M6); warning before upgrading an
  unauthenticated 3.1 header (M4); memory budgets (M9).

M2 is done: its work file moves to `docs/work/done/`. The interop CI job first runs at
the first push.

## 2026-12-17_000435_1797462275: Interop with KeePassXC, fuzz runs, two merge/history fixes

The owner allowed installing `keepassxc-cli` (Homebrew cask `keepassxc`, 2.8.0), nightly
Rust and `cargo-fuzz` on the development Mac.

- **Interop tests** (`crates/cli/tests/interop.rs`): KeePassXC reads what we write in
  three cipher/KDF pairs, with markup characters, tabs, newlines, attachments and tags;
  we read, upgrade and write back its KDBX 3.1 files; merges work in both directions.
  They skip themselves without `keepassxc-cli`; a CI job installs it and requires it.
- **Found and fixed:** a `kpz create` script left several history versions with one
  modification time (KeePassXC called them conflicting): an edit in the same second as
  the last change now joins it. Our merge added versions KeePassXC had only rewritten
  (field order, protection of an empty password, empty `DefaultSequence`, `a;b` tags as
  `a,b`) to history again: versions now compare by content, not form.
- **Black box** (in `docs/KDBX.md`): KeePassXC renews the KDF seed on every save and
  records deletions for everything inside a deleted group. D18: we renew the KDF seed
  too; the backlog item is closed.
- **Fuzzing:** a new `xml_roundtrip` target for the writer; all eight targets ran 15
  minutes each with no finding, which closes M1's fuzz criterion.

## 2026-12-16_234652_1797461212: M2 engine write and merge, built in a second SWAT push

Built by the orchestrator with workers in parallel: KDBX 4.1 writer (Sonnet), edits and
save (Opus), merge (Opus), `kpz-store` (Codex), property tests (Sonnet); the
orchestrator wrote the skeleton, shared helpers, CLI commands and their tests, then
integrated and fixed review findings. Reviews: Codex (edit, save, merge), Gemini
(writer, store). Details in `docs/work/m2-engine-write.md`.

- **Writer:** always KDBX 4.1; fresh master seed, IV and inner-stream key every save;
  KDF seed renewed by default (switchable); unknown header and inner records, public
  custom data and unknown KDF items kept (D4); KDF parameter widths normalized.
- **Model:** create, add/rename/move/delete groups and entries, coarse `edit_entry`
  (one history copy per edit, limits by time), recycle bin and deletion records, KDF and
  cipher changes; save converts 3.1 (times, binary pool) only when the user allows the
  upgrade and only when nothing would be lost.
- **Merge:** KeePass synchronize semantics from public behaviour (D5); a group deletion
  never takes objects the deleting side did not know.
- **Store:** verified atomic save with change detection, per-database rolling backups,
  symlinks saved at their target; errors name the step only.
- **`kpz`:** create, edit (change script on stdin), merge, passwd, verify.
- **Dependencies:** `getrandom` (OS randomness), `proptest` (dev-only).
- Review fixes include: binary references rewritten from pool indices at save, a
  recycle bin naming the root group ignored, inner-header ids 0-3 never written from
  unknown records, duplicate KDF keys collapsed, the Argon2 secret out of `Debug`.

## 2026-12-16_231725_1797459445: Author name, push timing, cloud storage item

- Package metadata names the author: `authors = ["Duke Corp 1996"]` in the workspace and
  the fuzz crate.
- The owner decided to keep the repository local until something is runnable; the first CI
  run moves to that push.
- New open design item in `docs/BACKLOG.md`: cloud storage through file providers
  (OneDrive, Dropbox, Google Drive, iCloud Drive), to settle in M5 and again for iPhone.
  Direct provider APIs would need a new decision against D1.

## 2026-12-16_230958_1797458998: M1 engine read, built in one SWAT push

The Rust workspace now reads KeePass databases. Built by an orchestrating agent with five
workers in parallel worktrees (crypto, container, XML, model, fixtures/tests/CI), each diff
reviewed and merged by the orchestrator; then an independent review by Gemini (engine)
and Codex (model, CLI) whose findings were fixed. Details in
`docs/work/m1-engine-read.md`.

- **Workspace:** edition 2024, toolchain 1.100.1, crates `kpz-kdbx`, `kpz-core`, `kpz-cli`;
  RustCrypto primitives of the `cipher` 0.5 generation, flate2 (Rust backend), quick-xml,
  base64, zeroize, rpassword; `keepass` dev-only. Licences and reasons in
  `THIRD-PARTY-NOTICES.md`.
- **`kpz-kdbx`:** KDBX 3.1 / 4.0 / 4.1; AES-256, ChaCha20, Twofish; AES-KDF, Argon2d,
  Argon2id; every key-file form; HMAC and hashed block streams; inner header; lossless XML
  element tree with protected values decrypted in document order. Typed errors tell wrong
  key, damaged and unsupported apart and carry no secret content. Limits on every length,
  on KDF work, XML element count and inner-header records.
- **`kpz-core`:** read-only `Vault` as an owned typed model; each object keeps what it does
  not model, so the rebuilt document equals the one read on every fixture (D4).
  Secret-free snapshots, explicit `reveal`, redacted `Debug`.
- **`kpz`:** `info`, `ls`, `show` (secrets only with `--reveal`); password from a prompt or
  stdin only; escaped output; exit codes per error kind.
- **Fixtures:** 33 files, most from the MIT-licensed keepass-rs test suite (written by
  KeePass 2.x, KeePassXC, KeePassX), each decrypted and checked for personal details.
- **Tests:** about 150 (5 more in release), including differential tests against the `keepass` crate,
  truncation and bit flips at every offset, and no-secret checks of all Debug and error
  output. fmt, clippy `-D warnings` clean. CI workflow, `deny.toml` and fuzz targets are
  written but have not run (not pushed; no nightly here).
- **Found on real files:** KeePass writes an empty attachment as an empty `Binary` marked
  compressed (was reported damaged); protected KDBX 3.1 binaries need not be UTF-8 (now
  `Value::ProtectedBytes`); KDBX 3.1 can ask for an unbounded KDF before any check (now
  capped; cancelling is a backlog item).
- **Review fixes:** see the commit "Fix engine and CLI findings of the independent
  review" and the model follow-up.
- **Left open:** fuzz runs and the first CI run; per-session encryption of protected values
  in RAM (D12, M3); own KeePassXC fixtures (owner's question on `keepassxc-cli`).

## 2026-12-16_222047_1797456047: Foundation (M0)

Wrote the design the app will be built from. No program code yet.

- **Owner's choices:** Swift and SwiftUI frontends over a Rust core through UniFFI; Mac
  first, iPhone and iPad next; our own KDBX engine instead of the `keepass` crate; 1.0
  includes system AutoFill with passkeys, one-time codes, hardware keys and
  browser-extension support.
- **Decisions D1-D17** recorded in `docs/DECISIONS.md`: the "Zero" principles, lossless
  round-trip, the clean-room rule towards GPL KeePass apps, a core without I/O, native
  window tabs, Liquid Glass the system way on macOS 26 and iOS 26, always sandboxed,
  verified saves with merge, memory and clipboard handling, Secure Enclave quick unlock,
  interop by KeePassXC's conventions, dependency policy.
- **Documents:** architecture, KDBX notes, security design, UX, testing, roadmap M0-M9,
  backlog, and the work file for M1.
- **Why our own engine:** the `keepass` crate (checked this day, 0.10.x) still calls KDBX4
  writing experimental and drops fields it does not parse on save. It stays a test oracle.
- **Repository rules:** `AGENTS.md` with the privacy section; `.gitignore` blocks database
  and key files outside `tests/fixtures/` and all signing material.
- **Privacy guard:** `tools/privacy-check.sh` with pre-commit, commit-msg and pre-push
  hooks, enabled in this clone through `core.hooksPath`. Tested on planted leaks.
- **Left open:** distribution, bundle ID prefix and author name, commit time zone, local
  interop tooling (PLAN.md, questions).
