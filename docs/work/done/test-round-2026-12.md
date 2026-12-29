# Test round: what had never been tried

Goal: test everything on every platform that no earlier test had covered, repair what turns up, and say plainly what is still open.
Done 2026-12-28 and 29 on virtual machines, simulators, emulators and rented servers, with synthetic databases only. A second tester repeated each finding
before it was repaired, and each area of the repairs was reviewed by someone who had not written it. The [changelog](../../../CHANGELOG.md) names what was found and fixed;
what is left is in the [backlog](../../BACKLOG.md#from-the-test-round-of-december-2026).

The lists are the notes of the testers on the state **before** the repairs. A tick here is no hand check on real hardware.

## Windows Server 2025, x64

**Worked:**

- Build: package.ps1 -Arch x64 -SkipSetup -SkipMsix, privacy scan, SHA256SUMS
- Local round trip: wrong password and retry, unlock cancelled after 0.4 s and retried, password plus key file and key-only fixtures (XML v1/v2, arbitrary, hex64, raw32)
- Local round trip: 3.1 upgrade question defaults to No; declined leaves the same file hash, accepted gives a 4.1 file that kpz verifies
- Local round trip: new entry in all fields with CJK, emoji, right-to-left, combining and multi-line text, bytes equal in kpz; title-only edit keeps password, code, attachment and history; cancel asks only when something changed
- Groups: new, rename, move (own subtree, parent and bin not offered), delete, drag, drop into own child refused, collapsed group opens on hold, list scrolls while dragging, root and bin protected
- Entries: move, drag, delete, permanent delete with No as default, restore from the bin into a chosen group, bin commands limited
- Several entries: Ctrl/Shift click and keys, Ctrl+A, tags, favorites, move, delete, undo/redo, copy commands refused
- Empty recycle bin (No and Yes); recycle bin switched off gives permanent-delete questions
- Generator: options, limits, look-alikes, passphrase, strength line, form Use
- Attachments: text, non-Latin name, empty, 15 MiB, 17 MiB refused, same name refused, Save as with warning and equal hashes, remove
- Tags, custom fields and entry history: add, edit, protect, rename, compare, show, restore, delete
- New database: Unicode, CON, 225- and 245-character names, new and existing key file, key file only with question, refusals for existing name, extension, mismatch, blank, missing folder, key file equal to the database
- Change master key: blank and mismatch refused, old password fails afterwards, key file preselected, 'Stop using the key file?' and 'Use no password?' default to No, backup opens with the old password
- Database settings: every out-of-range number refused, unchanged Save writes nothing, cipher, KDF, limits and names confirmed by kpz, weak KDF warned once
- Unusual unlock cost: 1100 MiB is named, No is the default, Yes opens, second unlock does not ask
- Recover: backup opens read-only, Save recovered copy refuses an existing name and writes a file kpz verifies
- Details: password hides after 30 s (also with Settings or a file dialog open), on another entry, and on minimize with the lock off; minimize with lock on locks; copy of a note gives all lines
- Website: Open website is grey for 12 unsafe or empty addresses and on for https addresses and example.com
- Expiry: F4, arrows, Esc closes only the calendar, same UTC time in kpz, untick removes the date
- Sorting: all orders, reverse, table headings; smallest window 780x639 is not cut off
- Undo x3 and redo x3 for add, change and delete, checked in the file each time; Ctrl+Z after an outside change undoes nothing and says so
- Search: group, whole database and bin scope, Ctrl+C and Ctrl+Z act on the text, hidden-fields switch on and off
- One-time code: bad input refused, otpauth link with 8 digits stored, same code as kpz, copied, removed
- Favorites: star, 'favourites' spelling, outside tag plus star at the same moment, duplicate in Favorites and in a search, default user name
- Password health: same list as kpz report, set numbers, Don't check and undo, kept after lock, Go to entry, larger window grows the list
- Session-lock message with 9 kinds of dialog open: each closes and the window locks
- Import: 25 files; UTF-8, BOM, UTF-16 LE/BE, semicolon, tab, CR, ragged, Chrome, Firefox, KeePassXC, LastPass, Bitwarden; bad files refused and the database unchanged; re-import recognised; import right after an outside change keeps both
- Imported values with commas, quotes, line breaks, formula-like text, 3,000-character password and 200,000-character note read back equal
- Export CSV: Enter on the warning cancels, output identical to kpz export, existing name refused
- One program: second start brings the window forward (minimized, behind Notepad), a database argument opens a window, same file by other spelling, relative path or hard link gives the same window, a copy in another folder runs on its own
- Icon beside the clock: hide, one message, menu, Esc, click, locked and unlocked tip, Quit, draft kept when closing with an edit open
- Start with Windows writes and removes the Run value; --background shows only the icon
- Settings refusals and saving; idle lock at 1 minute (also closes a dialog and keeps the draft); 'never' did not lock in 68 s
- settings.json damaged, empty, binary, with BOM, newer version, unknown key, bad values; old roaming file moved
- Reopen at start: two databases locked, missing file skipped, closed share not waited for and named
- Recent list: 10 newest, click, double click, Enter, missing file by one click, clear, switched off
- Several windows: locking one leaves the other with its search; group and entry selected again after quit; backups to keep 2
- Entry icon picker with keyboard, undo and redo
- Own save and an outside save within 0 to 600 ms (12 timings): both changes in the file every time
- 20,000 entries: unlock 1.7 s, search under 0.1 s per letter, sort 0.6 s, one save 5.5 s, a tag on all 20,000 in 20 s with a longest freeze of 33 ms, 446 MB private memory at most
- 126 nested groups, 400 tags on one entry, 7,640-character note with emoji copied into Notepad equal

**Found:**

- A copied password is never cleared from the clipboard
- Custom field named like 'password' loses its value when edited
- Editing a web address drops the password part inside it
- Keyboard is dead after a change arrives from disk
- Focus is lost after Alt+Tab and after every own dialog
- Tab cannot leave the Notes box in the entry form
- False 'Another version won. Your edit is in Recover' after an ordinary outside change
- Settings and Database settings are taller than an 800-pixel screen
- Ctrl with a letter in the entry list changes the selected entry
- New database: a name Windows cannot create closes the form and locks the open database
- New database on an unreachable share freezes the program for 21 seconds
- Empty recycle bin counts the bin itself
- Double click on a missing recent file opens the next database
- Removing a large attachment drops the entry's whole history
- Move to... shows deep groups as '...' only
- Generator slider leaves old thumbs behind
- Small drawing errors
- Messages that do not help enough
- Smaller inconsistencies
- Checklist does not match the app in two places

**Not tried:**

- Real Win+L, sign-out, shutdown, sleep and switching users: would end the console session used for driving; the session-lock message was posted to the app instead
- Open website was not clicked: it would start Edge and go online; only its enabled state was tested
- Explorer restart with the icon beside the clock
- Start as administrator next to a normal run: the only account here is Administrator
- Start with Windows after a real sign-in, and turning it off in Task Manager: only the Run value and a start with --background were tested
- Explorer 'Open with' and double click: the portable build registers nothing; a file argument was tested instead
- Narrator and screen-reader names: not tested; the managed UI Automation client did not give reliable roles
- 150 % and 200 % scaling, dark mode, two displays: this console is 1280x800 at 96 dpi in light mode
- Clipboard with two windows: expiry cannot be judged because clearing is broken here
- Closing during a slow save; hidden while a browser question is open
- 'Never lock' was watched for 68 seconds only
- 1Password .1pux import: no sample made
- KeePassXC, KeePass and KeePassDX reading the Windows-written files on this machine: only kpz here and two raw field reads with keepassxc-cli on the Mac
- Notes of exactly 10,000 characters: the test text was 7,640 characters; a 200,000-character note came in by import
- 128 nested groups: the test file had 126
- The cause of one pending file was not traced separately; it fits the false-conflict finding

## Windows Server 2019 (same system generation as Windows 10 1809), x64

**Worked:**

- Starts on 10.0.17763 without updates; imports only system DLLs, no Visual C++ runtime needed; 3 MB, GDI 34, USER 112 at start
- First start: welcome page right; no registry entries; the portable copy does not ask about updates and its update message was left at No
- Setup section > Open with (portable part only): the portable copy registers nothing for .kdbx
- File open and save dialogs, light and dark; wrong password message; KDBX 4 unlock
- Fixtures opened: 3.1, 4.0, 4.1 with AES-KDF, Argon2d/id, Twofish, attachments and codes; two damaged files refused; weak key derivation warned (Weak KDF at unlock)
- 3.1 upgrade: No cancels, Yes writes 4.1 (checked with kpz)
- Details, search, show password, menus; one-time code equal to kpz totp at the same time
- Entry form, icon picker, custom field, calendar, history, compare, password of a version, code setup, move entry
- Discard question when leaving a changed form with Esc (No is default); an edit with a generated password and expiry is saved
- Favorite, duplicate, Del, undo and redo
- Look: switching light and dark while open; dropdown, message box, menus and file dialog in dark
- High contrast black and white, switched on and off while open
- Scaling 100/125/150/200 % switched live: windows and dialogs sharp, nothing cut except menus (see findings)
- Smallest window 780x639 unlocked, editing and locked
- List and Table: headings sort, table needs a wider window, 1800 px window
- Several entries: Ctrl, Shift, Ctrl+A; copying is refused with a message; tag added to two
- Dragging: entry onto group, onto recycle bin, onto Favorites (nothing happens), group onto group, Esc cancels
- Groups: empty name refused, new, rename, delete to the bin, undo
- Attachments: add, Save as (warning, No default, Windows asks before replacing), remove
- New database and Key file: every bad input refused in words; key file created and needed; key file over an existing file refused
- Change master key: mismatch refused, 'Stop using the key file?' asked, old password fails, new one works
- Database settings: untouched save writes nothing; 1025 MiB, 0 iterations, 9999 rounds refused; low rounds warned; AES-KDF 60000 written
- Empty recycle bin: No leaves it, Yes empties and saves
- File changed outside during an edit: merged and verified, both changes kept; conflict copy m-LAPTOP-456 merged and original kept; kpz verify ok
- Merge a copy (one already merged in): no write needed
- Read-only file refused in words; file moved away during a save: locked, edit kept as pending
- Drafts: Ctrl+L, minimize, close and hide each leave one pending copy; Recover opens it; Save recovered copy refuses an existing name and writes a new one
- Import: text file and encrypted Bitwarden refused, CSV and Bitwarden imported, second import offers nothing
- Export CSV: Enter on the warning cancels, an existing file is never replaced, new file written
- Password health, also with 2027 entries; unlocking that database 0.8 s
- Generator with characters and passphrase
- Clipboard formats that exclude history and cloud are set
- Settings dialog: 0, 721, text and blank refused for the lock time; idle lock of 1 minute works
- Settings file: damaged file kept as settings.json.damaged, defaults used
- Backups to keep: 2; Search also looks in hidden fields on and off
- Lock on minimize; session-lock and suspend messages lock
- New window, Same database twice (first window comes forward), each window locks alone, command line file handed to the running program
- At start: two databases reopened, both locked
- Second start, Hide, Icon (click, right click), Quit; the icon is in the overflow area
- Start with Windows: Run key '--background' written and removed; --background shows only the icon
- Browser: Install writes six HKCU keys and correct manifests
- Browser: own fake client over keepasszero-proxy.exe: pair and Deny, fill with consent once or until locked, look-alike host gets nothing, one-time code, generate, save a login, revoke, locked signals
- Browser: Lock under a question gives Access denied; Edit while the browser saves keeps both
- Browser: huge frame ends only the proxy; proxy without the app says it is not listening and exits
- Path with spaces, Polish, German and Japanese characters opens and saves
- UI Automation: buttons, fields and lines have names; Tab order is sensible
- No leaks: 322 dialogs GDI 131 to 134, USER 231 to 228, handles 494 to 475; 40 rounds of forms and menus, 15 lock/unlock and 10 windows also flat
- No Hello: nothing asked or written on a machine without Windows Hello
- Clean exit, no crash reports, no files left in temp; after switching the options off the portable copy leaves only %LOCALAPPDATA%\KeePassZero

**Found:**

- Copied passwords are never cleared from the clipboard on Windows 10 1809 / Server 2019
- Removing browser support for one Chromium-type browser breaks the others
- Keyboard focus is lost after every dialog and after switching programs
- 'Empty the recycle bin' counts the bin itself, so an empty bin is never recognised
- Menus keep their old size after a scale change: words cut and overlapping
- Dark mode: title bars stay white on Windows 10 1809
- Empty boxes instead of the 'hide' eye and one entry icon on 1809
- 'Generate again' and 'Copy' overlap in the generator opened from the entry form
- The eye button cuts the lower border of the password box
- Title bar keeps the old name after 'Save recovered copy'
- Sorting by Website also uses the 'http://' that the table does not show
- High contrast: letter tiles keep the app's own colours, empty strength bars look full
- A KeePass 1 file (.kdb) gets the same message as a damaged file
- The three main lists have no name for screen readers
- Main menu loses the end of its longest line at 150 % when the session itself is at 100 %
- Checklist says 513 MiB of Argon2 memory is refused, but the limit is 1024

**Not tried:**

- Real Win+L, switching users, sleep and sign-out: signing in again needs a system password. Only the lock and suspend messages were sent to the window
- Signing in at 125/150/200 %: scale was changed only within the session
- Two displays with different scales: one virtual display
- Explorer ended and started again (icon comes back)
- Setup program, update, uninstall (D46): no setup file in the build given to this lane
- Store edition (MSIX): not available here
- Windows Hello items: no Hello on this server
- Hardware key items: no YubiKey
- Real browsers with the extension: none installed; only my own fake client was used
- Win+V history and cloud clipboard: not in Server 2019; only the clipboard formats were checked
- OneDrive, Google Drive, Dropbox items: no accounts
- Narrator by ear and AltGr on Polish or German keyboards
- Start as administrator beside a normal copy
- Open website: would have opened a browser and gone online
- Open with and double-click on .kdbx in Explorer: only opening through the command line was tried
- Dropping files onto the window: I found no code for it, so there is nothing to test
- Edge cases left: lock during a running save, a master key change or a slow merge, denied backup folder, refused merge after a master key change in another app, settings version 2 and unknown keys, old settings file move, skipped network share, 1100 MiB file, clipboard and seconds limits 4 and 601
- Comparison with Server 2025: not used, as told

## Windows 11, ARM64

**Worked:**

- Release build native ARM64: app, proxy, updater and kpz; workspace tests compile and ran in a logged-in desktop: 1163 of 1164 passed, 9 skipped
- Kill during save: 208 random kills (6 MB file), database verified and complete 208/208, new file already in place 77 times
- Automatic conflict merging: different entries, same entry (password kept in history), groups, move, KDF/cipher change, refused merge after a password change, overlapping saves, change made by kpz (two portable copies and the CLI)
- Locked, closed and conflict copies: locked, closed, reopened without rewrite, copy arriving while closed or editing, custom name, unrelated/other password/damaged copy refused, missing file, unrelated file at the path (synthetic, no cloud)
- Backups: Recover opens the Backups folder, latest .bak unlocks with the old password, shows the earlier revision, cannot be edited; Save recovered copy refuses an existing file and works under a fresh name
- Interrupted edits: draft kept on Ctrl+L, minimise and closing the window; found after restart, exported, contains the edit
- Save then close at once: saved and exits; quick back-and-forth saves (favourite, undo, redo x6) leave no pending copy
- Read-only file before and during an edit, exclusive and share-read locks by another program, folder deny write, backup folder denied (draft in memory, quit asks, export works)
- Full disk (11 MB volume): file intact, draft kept, no temporary file left next to the database after a failed save
- FAT32, exFAT and \\localhost share (through Open): open, save, backup, outside change
- Names with spaces, &, %, quotes, Unicode and emoji, .KDBX, blank before the extension, 343-character path, junction, symlink (target written, link kept)
- Clock set back 2 days with the database open: saves, backups and merge right; clock restored and checked
- 2 GB file refused in about 2 s with 26 MB memory; 40 MB file opened in 1.8 s and saved in 6.7 s on a busy machine (525 MB peak, 28 MB after lock)
- Locking behind dialogs: lock message closed and locked behind 18 dialogs and menus (settings, generator, health, move, code, browser, database menu, database settings, change key, message box, new group, new database, attachment, save-as, open, merge and import file dialogs)
- Lock with open form alone, with generator, with custom field dialog and with the discard question: draft kept each time; suspend message and end-session message too
- Idle lock at 1 minute with open form, generator dialog and file dialog: all locked after 59-60 s
- Lock button, session-lock message, suspend message and minimise lock also while a save runs
- Clipboard formats: excluded from history, cloud and monitors; text copied by another program survives expiry and lock
- Proxy: off gives exit 3 'not listening'; on: key exchange works, malformed, non-JSON and 4 GB-length messages handled, ends when stdin closes; proxy from another folder refused
- Portable layout: versioned names in a folder with a space work without renaming; missing proxy is said at switch-on, at start and in the browser dialog
- Second start joins the running program, same file comes to the front; keep running: process stays after the last window closes, next start shows a locked window
- Settings: bad numbers refused, values stored, no secret in settings.json
- One-time code: link pasted, code same as kpz and keepassxc-cli, Ctrl+T copies, bad text refused; history shows the older version
- Attachment Save as onto the open database or into backups refused without naming a path; file unchanged
- Long title, user, URL, notes and 300-character group name: no button lost, too long name refused with a reason
- Scaling 100, 150, 200 % changed while running, smallest window and all main dialogs at 150 %: readable
- Dark mode and high contrast theme changed while running: main window, editor, dialogs, menu, lock screen readable
- AltGr on Polish, German, Hungarian, Turkish layouts in title, user name, website, notes, tags and search: characters arrive, nothing locks, saves or closes; Arabic layout types and Ctrl+B works
- Regional formats hu, tr, de, ar-SA, th-TH, pl: sorting, accent and Turkish i search; for hu, de and th an expiry date was saved as the right moment
- UI Automation and MSAA: controls in every opened dialog have names, default buttons are the safe ones, tab order in dialogs right
- No network: 0 sockets during 40 s of polling through unlock, copy, save, settings, generator, health, browser, update, code and new database; no network library loaded
- Forced crash with a password shown: only event 1000, no dump file, no secret found in event or files
- Memory scan: master password never found while open or locked; decrypted entry password not in memory until shown or copied
- Files written by the app open in keepassxc-cli on the Mac
- package.ps1 -Arch arm64 -SkipSetup makes the programs, checksums and the MSIX

**Found:**

- Copied passwords are never cleared from the clipboard on Windows 11 build 26300
- Ctrl+L while a save is running is silently ignored; the database stays unlocked
- Keyboard focus is lost every time the window comes back to the front
- An interrupted backup stays under a valid backup name and counts as a kept backup
- Editor: Notes is a keyboard trap
- Temporary files of an interrupted save are never removed
- The three main lists have no accessible name
- A database on a network share or a missing file given as argument opens a window without a reason
- Settings on a small screen: the message about a wrong number is out of sight
- Theme change with a dialog open leaves the main window and the scroll bar in the old theme
- Expiry date box follows the Windows calendar, the rest of the app does not
- Wording about recovery is misleading in a few places
- Saving a hard-linked database splits the link without a word
- kpz save fails when another program holds the file for a moment; one test is flaky because of it
- docs/WINDOWS.md: installing the MSIX unsigned cannot work for this app

**Not tried:**

- Real Win+L, switching accounts, sign-out and real sleep: getting back into the session needs the Windows password, which I must not type, and this VM has no sleep state. Their window messages were sent instead and all locked.
- Win+V clipboard history with history switched on: the setting did not take effect without a new sign-in; only the clipboard formats were checked.
- Clipboard sync to a second device: needs a Microsoft account.
- Proxy owner check with a second Windows user: needs another account on the VM.
- Narrator by ear: nothing audible allowed; names and roles were read through UI Automation and MSAA.
- Screen capture protection: none exists, a known open item, so there was nothing to test.
- Trailing dot in a file name: Windows removes it, only a blank before the extension was tried.
- Removing a one-time code and then a passkey through the dialog: my script chose the wrong list line; the repo's native test for it passed.
- Turkish and Arabic: the last expiry save was not read back; opening, search and typing were checked.
- OneDrive or other cloud folders: no account allowed; conflict copies were made by hand.
- ETW network trace: sockets were polled and loaded libraries listed instead.
- x64 build under emulation on this ARM machine: not built here.
- Timing of large files on a calm machine: the Mac was overloaded all the time.
- Fixes for the findings other than the clipboard one were not built or tried.

## Mac app, macOS 26

**Worked:**

- First run: welcome window, both buttons, no unlabelled controls; menus enabled and disabled correctly on welcome, locked, unlocked and with the editor in front
- Open from outside with one file (open -b), cold and running; open panel with 14 files selected; Cmd-O on an already open file selects its window
- Wrong password: clear message, field stays focused; clear errors for random data, unsupported version, truncated file, text file, KDB 1 and a key file opened as a database
- Clipboard (run before the sharing was discovered): Cmd-C/B/U copy, concealed and transient types set, password cleared after 30 s, the user's own later text not cleared
- Create, edit, autosave (about 3 s), Cmd-S, undo/redo, duplicate, favorite, move, drag to a group, recycle bin, restore, Empty Recycle Bin question (cancelled)
- Custom protected field, one-time code by key, tags, expiry date, standard icon
- History: list, comparison, hidden values, restore a version, delete a version with a question
- Attachments: add two, duplicate name refused, saved copy byte-identical after an encryption warning
- Password generator window (Opt-Cmd-G) and passphrases
- Password Health sheet opens and lists reused and weak passwords
- Import CSV and Bitwarden JSON (folder, favorite, code, hidden field), undo of an import; CSV export with a warning, file mode 600
- Merge Another File: adds and saves; unrelated file refused with clear text; 'Nothing to merge'
- Database Settings: name and KDF change verified with kpz; recycle bin off asks 'Delete for good?'
- Change Master Key: mismatch text, strength meter, old password refused, new one opens, backup opens with the old key
- New Database with password plus a newly created key file; existing key file name refused and untouched even after 'Replace'; key file mode 600; remembered key file kept after lock
- Recover a Backup: two copies saved, the one checked opens with the old key; unsaved changes are listed too
- Unsaved form: Cmd-W, Cmd-L and Cmd-Q each ask Save, Discard or Cancel
- Lock and unlock return to the same list and entry; quit and reopen gives locked databases; closing an unlocked window really closes the session
- Lock All, Show Next Tab, Move Tab to New Window, Merge All Windows, lock glyph in tabs
- Screen-lock signal (posted) locks every tab; idle lock at 1 minute works and an open form is kept encrypted and offered after unlock
- KDBX 3.1: nothing written without consent; upgrade writes 4.1 (tested in 'Table with Details Below')
- File changed outside while open: merged in about 6 s; same entry open in the form: warning, typed text kept, nothing overwritten
- kill -9, 22 times from 1.0 to 3.1 s after an edit on a 20,000-entry file: always verifies, nothing left beside it, at most about the last 2.7 s of edits lost
- Quit at 0 s and 0.3 s and lock right after an edit on the 20,000-entry file: saved first
- Full disk image: file unchanged, banner shown, saves after space is freed; pulled volume: edit kept and merged after re-attach; exFAT and case-sensitive APFS images
- 20,027 entries: opens in about 1 s, search instant, memory flat over six lock/unlock rounds
- Privacy: no network sockets and no network entitlement in this build; no titles, users or passwords in the unified log; no plaintext in container temp and cache folders; no KeePassZero crash reports
- Hide windows from screenshots hides the main and editor windows
- Remember recently opened databases off: list, tabs and positions removed
- Dark mode, Increase contrast and Reduce transparency look right; smallest window (820x452) in all three layouts
- German and Hungarian regions: dates and numbers follow the region; right-to-left run mirrors the layout cleanly
- Settings (3 tabs), About and Licence windows; licence window has no unlabelled controls
- keepassxc-cli on the host lists five app-written databases and reads an attachment from the password plus key file database
- Host package tests: KPZCore 15, KPZPlatform 95, KPZCloud 23, KPZUI 309 of 310 (the one failure passes 3 of 3 alone)
- All 145 snapshot PNGs looked at, light and dark where both exist: no product fault beyond those listed in the findings

**Found:**

- Any banner above the entry list pushes the window contents off-screen; often the window is blank
- After closing a locked database window, that database cannot be opened again until the app restarts
- Edits to a file that was read-only when opened are never offered back after quitting
- Cmd-Delete deletes the entry hidden behind an open sheet
- Clicking a group's name or icon in the sidebar does not select it
- New Group: the name field has no keyboard focus, so typing goes elsewhere
- New Group inside a group without subgroups is created out of sight
- The generator button in the entry editor opens an empty popover the first time
- Opening several databases at once from outside loses some of them
- Databases open as separate windows instead of tabs, and stay behind the current window
- Opening an already open database from Finder does not bring it to the front
- Merge Another File does nothing after a merge until the database is locked (not confirmed)
- Right-to-left: one-time codes and other digit groups are shown in the wrong order
- VoiceOver: Cancel and the main button have the same name in three sheets
- Generator popover in the entry editor lacks labels
- Help > KeePassZero Help leads nowhere
- Recover a Backup sheet looks disabled
- Empty History sheet has its button bar in the middle
- Small faults
- Snapshot tests cannot catch the sidebar and banner faults; one test is sensitive to load

**Not tried:**

- Rest of the clipboard checks (cleared at quit, one-time code copy, paste into other apps, copy buttons, Universal Clipboard): the virtual machine shared the clipboard with its host; needs one that does not
- Full screen: neither KeePassZero nor TextEdit enters it in this VM, so it says nothing about the app
- Larger text: the app does not show in System Settings' list of apps that support text size
- Real screen lock, sleep and fast user switching: would need an operating system password; only the posted screen-lock signal and the idle lock were run. The screen saver and sleep signals were not posted
- Finder double click with the mouse: 'open -b' was used instead
- VoiceOver itself (speech): only the accessibility tree was read
- 1Password 1PUX import, custom icon images, Open Website (Shift-Cmd-U, would start a browser), Find Next/Previous, 'Don't Check' in Password Health, Empty Recycle Bin confirmed
- Kill at the exact moment of the file swap was not proven: one of the 22 kills (at 2.8 s) probably fell inside a save
- Two copies of the app running at the same time on one file
- nettop: only lsof and the entitlements were checked, at one point in the session
- Larger text or contrast in the snapshot tests

## iPhone app, simulators (iPhone and iPad)

**Worked:**

- Clean build of the XCFramework and the KeePassZero-iOS scheme from a git archive of 501ded1
- PhoneTests 34/34 (27.3)
- LaunchTests: 5 passed, 1 skipped (cloud sign-in: the build names no service). With KPZ_TEST_FILES on a fresh simulator testSelectFileAndRestoreAfterLock and testTheSetupLinkIsStoredInANewEntry pass; TourTests pass
- First pass: opening by file URL, wrong and empty password, damaged, non-database and missing files, KDBX 3.1 upgraded only after approval
- First pass: key file refused, chosen from Files, remembered over a new start
- First pass: search, reveal/hide, copy, swipe actions, hold menu
- Lock: idle lock at 1 minute (61-66 s, also with a sheet open), app switcher cover, lock on leaving, return to the same entry with secrets hidden
- Editing: cancel leaves the file unchanged; nameless and reserved fields block Save; save, undo, redo, duplicate, favourite, move, delete checked with kpz and keepassxc-cli; icon and multi-line notes saved
- App ended during an edit: file unchanged. Unfinished valid edit in the background: recovery offered and merged. Invalid draft: covered, Face ID asked, a refused face shows nothing, the right face returns to the draft
- File changed outside while an entry is edited (overwritten in place, and replaced by rename): both changes are in the file
- New databases: password mismatch blocks Create, form survives a cancelled picker and going home, new key file (question first, name and warning shown), key-file-only asks 'Use no password?'
- Password health screens
- Import CSV: summary first, 2 entries added, Undo, second import finds nothing; merge of the same file and with another password; CSV export with warning, cancel leaves no temporary file
- Leaving with the CSV or import picker open: locks, picker gone, no crash
- Licences: both pages open and scroll, also with the largest text
- Earlier versions: list, show, restore, old password hidden again
- Database settings: name and version limit changed and saved (name confirmed by keepassxc-cli)
- Change Master Key: old key refused, new one works; password only; 'Stop using the key file?'; recovery with another master key and Discard
- Groups: new, rename, move, delete with question; root group cannot be moved or deleted; Restore from the bin; Empty Recycle Bin with question. Files verified with kpz
- Backups: 'Keep 1' honoured, newest first, Save Copy, all backup files open with kpz; original removed while editing: message, lock, unsaved copy listed and holds the edit
- One-time codes: KeePass TimeOtp, legacy seed, RFC SHA-1 and SHA-256, Steam; password reference resolves
- Clipboard: 10 s expiry in the app, on the home screen and with the app ended; Lock clears at once; newer content survives
- otpauth setup link waits for an unlocked database; camera-denied screen; cancelled scan keeps the draft
- AutoFill: provider switched on in Settings; in Safari: choose database, wrong password message, unlock, matching login under Suggested, user name and password filled, password asked again next time, Cancel fills nothing
- Display: dark, increased contrast, bold text, reduce motion, extra-small text (Pro Max); accessibility-medium and largest text (17e); right-to-left layout; rotation of list, entry, editor (draft survives) and unlock page
- Dates in German, Turkish, US and Hungarian settings, 24 h and 12 h; typing a password in the app works with Arabic locale (27.3)
- iPhone Duo closed, half open and open: entry, editor and draft kept while folding
- iPad mini landscape and iPad Pro 13 portrait and landscape: the app runs in a phone-size window; home, list, entry, editor work
- Large and odd data: 6,027 entries open in 1.8 s and scroll; very long names, 12 group levels, 40 tags, 50 fields, year 2999
- 'Remember databases' off clears recents, also after a restart
- Simulator logs scanned (12 runs or so, 12k to 148k entries each): the app wrote no password, title or user name. Seen: database file names in system file-coordination lines, an attachment name in the crash text, one title in a system accessibility line caused by the test tool

**Found:**

- Crash when returning to the app while an attachment's Save picker is open
- Password generator opened from the entry editor is an empty white sheet
- iPad: window buttons cover Save, Done, Cancel and titles
- Cancel and Save are both read as the sheet's name by accessibility
- Very low contrast of footers in Change Master Key and Database Settings
- Orange warnings are hard to read on white
- Database Settings and Change Master Key look like Mac sheets on the phone
- Icon picker: tiny icons in the middle of an empty full-height sheet
- Largest text size: generator options out of reach and texts cut
- Landscape editor leaves about one row above the keyboard
- Copy Password is offered for an entry without a password and says it was copied
- Database deleted and made again under the same name: message promises a merge that its row cannot do
- AutoFill and recents lists cannot tell two databases of the same name apart
- Merging the phone's own recovered changes says they came from elsewhere
- Hardware keyboard shortcuts missing
- Small touch targets and partly fixed text sizes
- Small display faults

**Not tried:**

- Face ID Quick Unlock and its 1-day / 7-day limits: the simulator has no Secure Enclave (key creation -25293, 'not supported on iOS Simulator'); the app shows 'Quick Unlock unavailable' and stays off
- Whether 'Turn On in Settings' disappears after AutoFill is switched on: it stayed, but the simulator's state query fails (error 4099), so this is inconclusive (PhoneApp.swift:237-256). Check on a real iPhone
- AutoFill: logins suggested above the keyboard, one-time codes, passkeys, filling inside other apps
- Passkey by QR code or Bluetooth, real camera scan: no hardware
- Device passcode prompt: typing into system prompts is not allowed
- VoiceOver speech: audible; only the accessibility tree and the audit were checked
- OneDrive, iCloud Drive and other providers, cloud sign-in: need accounts
- iPad Split View sizes: the app is iPhone-only and runs in a phone-size window; not tried
- Hungarian, German and Turkish were checked for dates only; the app is in English
- Arabic password typing on 27.2: my run ended on the page without the field focused; passed on 27.3
- Full feature tours on iOS 27.2: only the crash, right-to-left and Arabic runs were done there; the rest ran on 27.3
- Third-party notices to the last line with fast swipes: scrolled, end not reached
- Low storage, Files 'Open With', behaviour over days, memory pressure
- The one-line fixes were tried only in a copy; unit tests were not run on that copy

## Android app, emulators (14 and 16)

**Worked:**

- Build: tools/build-android.sh, assembleDebug, assembleAndroidTest, assembleRelease; lint (warnings only); 129 of 129 unit tests
- tools/check-apk.sh: online and offline release packages fine; --offline correctly rejects the online package
- Permissions: the offline package has no INTERNET permission, on the device too; only the intended components are exported; the package rules exclude everything from backup (read, bmgr not run)
- Device suites API 34: core 89, cloud 30, fill 34, app 75, offline 78 all OK
- Device suites API 36: core 89, cloud 30, app 75, offline 78 OK; fill 34 OK in the two later runs (first run 33 of 34, see findings)
- Device suites API 36 with 16 KB pages (getconf PAGE_SIZE 16384): core 89, cloud 30, fill 34, app 75, offline 78 all OK
- tools/android-relay.py on API 36: phone, KeePassXC and kpz in turn; a lost save comes back; copies merged by KeePassXC; every entry, attachment and value is in the final file
- Upgrade Beta 4 online to main (API 36) and Beta 4 offline to main (16 KB image): database, recent list and entry kept; settings kept on online
- ANDROID-MANUAL-TESTS: storage database: open, change, lock, unlock
- ANDROID-MANUAL-TESTS: restart, then open from the recent list without the picker
- ANDROID-MANUAL-TESTS: app swiped away right after Save: the change is there; also after uninstalling right after Save
- ANDROID-MANUAL-TESTS: import CSV (phone storage part only): right summary, second import has nothing to add; junk file and encrypted JSON refused in plain words
- ANDROID-MANUAL-TESTS: export as CSV to phone storage (not opened in a spreadsheet)
- ANDROID-MANUAL-TESTS: database with a new key file on phone storage: old password refused, new password plus key file opens, also with kpz and keepassxc-cli
- ANDROID-MANUAL-TESTS: cancelled key file window changes nothing
- ANDROID-MANUAL-TESTS: device turned while the export window is open: file is written (phone size by hand; tablet size by the suite test)
- ANDROID-MANUAL-TESTS: merge another copy: its new entry arrived; a file with another master key is refused in plain words
- ANDROID-MANUAL-TESTS: favorite and sort by last change kept after a lock
- ANDROID-MANUAL-TESTS: password health lists reused, weak and expired entries (20,027 passwords)
- ANDROID-MANUAL-TESTS: turning on passwords and passkeys from Settings; the 'Filling in Chrome' line leads to the right Chrome page
- Chrome 159 on localhost: inline suggestions, filling from open and locked database, search page with 'Offer the entry I pick from now on', saving a new login
- Passkey created and used in Chrome on localhost; the page verified the signature
- Clipboard: hidden in the system overlay, pastes at 5 s, empty at 17 s with a 10 s setting, also with the app in the background or its process killed
- Locking: screen off locks at once; leaving and idle locks at 1 minute as set
- Screenshots are black by default (FLAG_SECURE); the switch in Settings allows them
- App killed 0 to 1 s after Save, 6 times: the file verified every time; the entry was there from the second kill on
- New database, KDBX 3.1 upgrade question and save (keepassxc-cli reads the result), Files app 'Open with' and save
- File removed or virtual SD card pulled while open: save fails visibly and changes are kept; for the removed file, picking it again merged them back (checked with kpz)
- Hostile intents: missing and private files, /dev/zero, /proc files, bad one-time code links, 5 forged sign-in redirects: no crash. 300 MB and empty files refused in plain words
- Random input: 45,000 monkey events on the offline release, API 34: no crash, no hang
- 20,000 entries: opens, scrolls, searches, saves (seen after about 5 s) and checks health
- Layout: light; dark with font 2.0; tablet both ways, unfolded, cover screen, 360x640 dp, largest display size, font 0.85, landscape, freeform: nothing cut off
- Labels and tap targets: no unnamed button and no real target under 48 dp on the pages walked
- German, Arabic, Hungarian and Turkish app locales: no crash; Turkish search finds MAIL and airline; Hungarian dates right
- Keyboard only: Tab order, visible focus, Enter opens. Back gesture goes edit, entry, list, home
- Privacy: 158,000 log lines hold no test password, title or user name; no socket open for the app's user id before any cloud service was chosen; the in-app keyboard is asked not to learn

**Found:**

- Right-to-left languages: codes, user names and passwords are drawn in the wrong order
- An unsaved edit is lost without a word when the app's process or screen is ended
- Files that were never unlocked are remembered and offered everywhere
- Turning the phone closes several dialogs and drops what was typed
- Logins on a site with its own port are not offered
- If the app is ended while Android's file window is open, the chosen file is ignored and an empty file is left
- Passkey sign-in always claims that the user was verified
- The keyboard may learn from the filling and passkey pages
- A never-opened database says 'Jan 1, 1970'
- Landscape phone: the Edit button covers 'Copy one-time code'
- 'Choose it again' has no way to choose while the database is open
- Capital letter in the middle of a sentence
- Fill test can fail on a busy machine

**Not tried:**

- Split screen: Android refused the adb launch with an error; freeform and small window sizes were used instead
- TalkBack speech: only names and sizes in the accessibility tree were checked
- Backup exclusion with bmgr: only read from the package and its rules
- 'Remember this key file' off after a restart, followed by a master password change (ANDROID-MANUAL-TESTS)
- Editing: scan a code with the camera, remove a passkey (ANDROID-MANUAL-TESTS)
- Merge box in full: only the other copy had a new entry; the same entry changed on both sides by hand was not tried (the relay script covers changes on both sides)
- Filling an app without a linked entry by hand; the fill suite's own app cases passed
- Filling in Chrome with the offline edition by hand; its settings page and suite were checked
- Database settings pages by hand beyond the page walks
- Network use over time: only a look at open sockets and a netstats excerpt that showed no traffic numbers for the app

## Linux app on GNOME, KDE, Cinnamon and LXQt, ARM64

**Worked:**

- Build of kpz, GTK app, proxy and AppImage from a copy of HEAD (AppImage squashfs packed on the Mac, because the VM has no mksquashfs); AppImage .sha256 file matches
- Look and feel: light/dark and accent colour follow the desktop live on GNOME and KDE; Preferences Light/Dark stays when the desktop differs
- Look and feel: 100/125/150/200 % scale on GNOME and KDE, smallest window 760x420, nothing cut off
- Desktop sessions: opens, unlocks, edits on GNOME Wayland, Plasma Wayland, Plasma X11, Cinnamon X11, LXQt X11
- Lock on: loginctl lock-session (all five sessions), Super+L (GNOME, KDE Wayland, KDE X11), VT switch, 1 minute idle, PrepareForSleep signal from a stand-in logind
- Minimize locks on Plasma X11, Cinnamon X11, LXQt X11
- Idle and session lock with an editor open keep an encrypted draft; session lock closes dialogs
- Clipboard: cleared after 30 s, on lock and on quit (GNOME); a newer item of another app survives; PRIMARY untouched
- Two editors saved in reverse order, replace/remove password, Cancel/Discard/Keep a Draft, Alt+F4, Ctrl+L with open editors
- Groups, F2, Ctrl+N/D/Delete/Z/Shift+Z/B/T/U/Shift+F, context menu by right click and Shift+F10, drag entry to group and bin, group into group
- Search incl. tags and custom fields; password, protected fields and bin excluded; Turkish locale 'WI-FI' finds Wi-Fi
- List and table layout, remembered after restart
- Portal file dialogs: Nautilus, KDE and GTK versions; cancel; key file; non-ASCII folder and file names
- KDBX 3.1 decline and upgrade with byte-identical backup; Recover and Save a Copy never replaces an existing file; mode 0600
- New database, differing passwords refused, master key change (old password refused, new one accepted)
- Import CSV (quotes, line breaks, accents), export CSV 0600, merge another copy, merge with another key refused
- Attachments add and save back identical with 0600; history and restore
- Read-only file/folder/mount, moved file, denied recovery folder, full database disk, full state disk, FAT, exFAT, symlink kept, hard link refused
- File changed or replaced by another program while open: merged, conflict kept as pending copy, unrelated file untouched
- 29 x kill -9 during saves (6 ms to 1.1 s): database always verifies with old or new content
- Lock or quit at once after Ctrl+S: 6 of 6 saved
- Two processes and two windows on one or two databases; reopen at start comes back locked
- AppImage by FUSE and with APPIMAGE_EXTRACT_AND_RUN=1; opens from Nautilus and Dolphin once a desktop file and a MIME type are installed; right icon then
- Browser integration: manifest 0600, proxy copy 0700, private socket; from binary and AppImage, still works after the AppImage was moved; turning off removes everything and restores another program's manifest
- Browser protocol through the real proxy: pairing deny/allow (Deny is default), wrong key, fill once / until locked / deny, save, generate, one-time code, revoke while connected, lock while asking, junk and 50 MB frames, nobody listening while locked, second process takes over
- Real Firefox ESR 153 starts the proxy and gets the app's answer (self-written probe extension) when the manifest is in ~/.mozilla
- Browser question comes to the front over other windows on GNOME and KDE
- No network: 0 packets in an nftables counter on the app's cgroup, no inet sockets, only AF_UNIX in a gdb break on socket()
- No secrets from the app in 6 hours of journal or in stderr; no database path logged by the app; GTK app leaves no core dump on SEGV
- Orca reads the sidebar, entry list, editor, preferences and health window with names
- Languages: Arabic (mirrored), Hungarian, Turkish and German locales run without layout faults (app text is English only)
- 3027 entries: unlock and search quick, 249 MB resident
- keepassxc-cli on the Mac opens three databases edited by the app (merge, master key change)

**Found:**

- KDE: Klipper keeps copied passwords in its history, in clear text on disk
- kpz piped into a program that stops reading panics, and the core dump holds database contents
- Browser Integration says 'Firefox: Set up' although Firefox 147-163 with a new profile cannot find the app
- Emptying the recycle bin counts one item too many, and offers to empty an empty bin
- 'Lock when the window is minimized' does nothing on GNOME and KDE Wayland
- Right-to-left languages show passwords and usernames with characters in a different order
- Missing or misleading accessible names
- Ctrl+Q does nothing in any dialog or editor, Ctrl+L does nothing while a question is open
- A failed save does not say why
- .kdbx files have no file type, so the desktop file alone does not open them
- After lock-database one more browser request can still be answered
- A kill during a save can leave .kpz-<hex>.tmp beside the database for good
- Desktop icon themes change the meaning of icons
- Plasma X11 with the Breeze GTK theme: placeholders look like typed text
- GNOME high contrast does not change the app
- LXQt: locking the screen with XScreenSaver leaves the database open
- A recovery copy advises 'Open Database settings to change it', which is not available there

**Not tried:**

- Real suspend and resume: sleep.target is masked in the VM; only the PrepareForSleep signal was tested with a stand-in logind
- GNOME on X11 (gnome-xorg) and Cinnamon on Wayland: X11 was covered by Plasma, Cinnamon and LXQt
- Clipboard managers other than Klipper and Diodon; Diodon, too, keeps a copied password and ignores the hint (LINUX.md says history tools may keep copies)
- Klipper's Qt control on X11: under X11 the raw hint was tried once only
- LXQt: the copied username was still readable after locking; which program held it was not found out
- Orca on KDE, and Orca with real sound (sound muted, speech read from its log)
- Several screens with different scales: the VM has one screen
- Two-minute timeout of an unanswered browser question: only watched for 62 s, still open as documented
- Bitwarden JSON and 1Password import, one-time-code dialog saving, and Password Health 'Leave Out' through the window (dialogs were only looked at)
- Chrome, Chromium, Brave, Edge and Vivaldi: not installed in the VM
- x86-64 build: the VM is ARM64
- run-extension.sh was prepared but not run; the same way of loading an extension worked with the probe

## Linux and command line, x64

**Worked:**

- nextest workspace: 782 of 783 (the one failure is the keepassxc-cli finding); doctests; cargo fmt
- clippy -D warnings: workspace, terminal (tui) and GTK (linux-ui) feature sets
- Slow-KDF ignored tests in release: 9/9, including merge_of_large_divergent_vaults_is_fast (it failed once at 2.999 s while the box was overloaded)
- GTK tests under Xvfb: 56/56. Terminal feature tests: all pass except the same keepassxc-cli 2.7.6 test
- Fuzzing: 14 jobs of 4,501 s each on 11 targets with ASan, seeded, 45.7 million runs, no crash, leak or OOM. Two slow units replay in under 0.7 s. The import target ran at only 7/s and its coverage was still growing
- Property tests in release: 4 core properties x 20,000 cases, different_bins_merge_the_same_way_in_every_order x 30,000 cases
- Added three-device edit histories merged in every order: 5 x 5,000 cases converge and lose no entry. keepassxc-cli read all 1,588 kept merged files with the same entry ids (7,380 entries)
- Hostile files: every bit flipped, every length truncated, bytes zeroed or removed, and about 40,000 extreme header values: no panic, nothing damaged opened as different, worst 0.19 s, at most 39 MB
- Save killed (SIGKILL) at about 3,200 random moments: 0 damaged databases, all recovery copies checked open
- Save killed at every system call on a plain folder, and on ext4, xfs and btrfs with the disk image copied at the kill (power-cut simulation): always old or new, next save works
- Error injected at every system call (about 1,125 cases): always old or new, clear error or a saved file. One case with EINTR on every read never ends, which is the standard library's retry and not a defect
- Full disk, xfs quota, read-only file system, full or read-only state folder, 0400 file, read-only folder, hard-linked and immutable file: refused, file unchanged, no temp file left
- Save on ext4, xfs, btrfs, ext2, FAT, NTFS (ntfs-3g), NFS, CIFS and sshfs. Create on NTFS, CIFS and sshfs
- 10 writers at once on one file, 5 rounds: shared state folder: 6 said saved, 6 entries in the file. Separate state folders: 14 said saved, 13 entries at first and all 14 after the next edits (recovered by the checkpoint)
- package.sh AppImage and package-static.sh build, digests and static checks
- AppImage starts, opens a database, looks right and quits on Ubuntu 24.04 (real FUSE), Ubuntu 26.04, Fedora 45, Arch, AlmaLinux 9, openSUSE 16. On Debian 13 it starts and opens a database
- Static terminal program plus test-terminal.py in containers: Debian 12, Ubuntu 22.04, 26.04, Fedora 45, openSUSE 16, Alpine, Arch
- test-terminal.py with --idle and --minimal, and test-replicas.py
- Browser integration switched on from the AppImage: manifests written, proxy answers, reconnects after the AppImage was moved
- Terminal app in a pseudo-terminal: 13 sizes from 0x0 to 1000x1000, 400 random resizes, resize while editing, 400-line Unicode paste, 1.1 MB paste refused, unfinished paste, invalid UTF-8, Ctrl+Z and fg, closed terminal, HUP/TERM/INT/QUIT keep an encrypted draft, odd TERM and LANG values, 12 rounds of random keys
- valgrind on ls and edit: 0 errors, 0 bytes lost
- Lock/unlock cycles in the terminal app: 100 with 1,000 entries, 30 with 50,000: memory does not keep growing
- 50,000 entries: GTK opens and shows them (735 MB); command line ls 8-13 s and 489 MB, verify 52 s and 948 MB
- GTK app memory: the typed master password was not found in clear, unlocked or locked

**Found:**

- A save drops the file's group, ACL and extended attributes
- Terminal app: a pasted master password stays in memory after locking
- Core dump of the terminal app still reaches a piping crash handler, with the master password in it
- A new database cannot be created on a FAT stick, and the message is wrong
- GTK app: constant CPU use that grows with the database, while nothing happens
- AppImage on an older GTK, or without GTK, ends without an understandable message
- Interrupted saves leave full encrypted copies that are never cleaned up
- An interruption during the backup leaves an empty backup that takes a place among the ten and shows in Recover
- kpz aborts with a panic when its output is closed or cannot be written
- Command line search and scripted changes take quadratic time
- cargo deny fails: yanked crate field-offset 0.3.6
- Interop test fails with the keepassxc-cli of Ubuntu 24.04 (2.7.6)
- On openSUSE without the SVG loader about half the toolbar and sidebar icons are 'missing image' signs

**Not tried:**

- Hostile-file and extreme-header tests on the 64 MiB Argon2 fixture: too slow for thousands of opens, stopped
- Header changes that ask for very expensive key derivation: skipped on purpose (known, listed in AGENTS.md)
- miri: started on kpz-kdbx, only about 4 of 116 tests done in 10 minutes, stopped without a result; cargo-careful not run
- heaptrack: not run; valgrind and the lock/unlock cycles were used instead
- exFAT and f2fs: the server's kernel has no module for them
- New database on FAT in the GTK app: only the command line and the terminal app were tried
- GTK app crash dump content: only its core limit was read
- test-terminal.py in the AlmaLinux 9 and Debian 13 containers: I did not check its result there
- AppImage through real FUSE on the other distributions: containers have no FUSE, so extraction mode was used
- A real Wayland or GNOME/KDE session, screen reader, GPU rendering: only Xvfb with openbox and software rendering
- Real power loss on hardware: simulated only by copying the disk image at the kill

## Files, imports and other apps

**Worked:**

- Foreign files (t1): 144 files from an independent Python writer (AES/ChaCha20 x AES-KDF/Argon2d/Argon2id x gzip/none x KDBX 4.0/4.1 x 6 credential kinds) open and edit in kpz and keep cipher, KDF and compression; every 4th also opened in keepassxc-cli before and after
- Files made by kpz (t1): 15 databases (ChaCha20/AES/Twofish x 3 KDF settings x 5 credential kinds) shown, edited and merged both ways with keepassxc-cli
- Key files: 16 forms (raw 32, hex upper/lower, XML 1/2, BOM, arbitrary, 33 bytes and more) agree with keepassxc-cli; empty file and wrong check hash refused by both
- KDBX 3.1: 8 crafted files (AES/ChaCha20, Salsa20/ChaCha20 inner stream, gzip/none) upgraded with all fields, attachments, history and times kept; refused without --upgrade
- Lossless edit of a rich file: custom icons, 3 MB, empty, duplicate and unreferenced attachments, history, bin, tags, expiry, all code conventions, KPEX fields, KP2A_URL, auto-type, custom data, unknown elements and header record, 1.5 million character values
- References: nested resolve as in keepassxc-cli; cyclic and self references stop without a hang
- 24 fixtures: edit here, edit in keepassxc-cli, merge both ways, second merge adds nothing
- Merge fuzz (t14): 360 rounds of random kpz edits against random keepassxc-cli edits; every value survives in the entry or its history, results converge
- 17 malformed structures (duplicate, zero or missing UUIDs, missing binary, 100 levels, two root groups, bin equal to root and others) open and save with nothing dropped
- Importers: Chrome, Firefox, Safari, Bitwarden CSV/JSON, 1Password CSV/1PUX, LastPass, Dashlane, NordPass, Proton Pass, RoboForm, KeePass 1.x CSV and KeePassXC CSV read correctly from synthetic samples
- CSV quirks: quotes, line breaks, CR only, BOM, UTF-16 LE/BE, semicolon, tab, sep=, short and long rows, duplicate headers; Latin-1, unmarked UTF-16, KeePass XML, encrypted and cut-off files refused
- 50,000 rows import in under 4 s, a repeat import finds all 50,000 already there, export in 1 s; 100,001 rows and 65 MB refused
- Formula-like cells are imported and exported unchanged; no document promises otherwise
- One-time codes: 6,018 vectors equal to Python (RFC 6238, SHA-1/256/512, 6-8 digits, periods 1-300, Steam, past 2038 up to year 9999); times before 1970 refused; 60 live codes equal to keepassxc-cli
- URL matching: 93,379 host strings compared with node's WHATWG parser and a table of about 35 stored addresses x 65 requests (user@host, backslash, homographs, IDN, numeric IPs, public suffixes, trailing dot): no match across registrable domains
- Generator: chi-square clean for 6 profiles (400,000 characters each), every class present when asked, no lookalikes, all 7,776 words used evenly; bad settings refused
- Strength rating plausible for 26 known passwords and for generated ones
- Hardware-key convention: 6 combinations of KDF and credentials agree in both directions with an independent Python implementation of the MIT crate keepass 0.18.9 rule (challenge = 32-byte KDF seed, SHA-256 of the response, last part of the key)
- Passwords: outer spaces, tab, NUL, CR, NFC and NFD kept distinct, empty, 100,000 characters, CRLF; end of input refused
- Exit codes and usage errors for 35 commands as documented; arguments never echoed
- Edit scripts: CRLF, comments, bad line, bad UTF-8, 17 MB refused; a failing script saves nothing
- 60 saves of a 40 MB file interrupted with INT, TERM or KILL: the database always opened
- File handling: symlink kept, mode kept, locked file and read-only folder refused, odd names, rolling backups, exports and key files never overwritten and made with mode 0600
- Time zones, tr_TR, C and Shift-JIS locales change nothing
- Prompts on a terminal: password hidden, mismatch refused, Ctrl+C and Ctrl+D restore the echo
- KDF limits: 64 GiB memory, 2^40 iterations and bad lanes refused at once
- cargo nextest for kdbx, core, store, hwkey and cli with KPZ_REQUIRE_KEEPASSXC=1: 546 passed, 9 skipped
- Website: 12 unit tests pass and the offline build with its own link check succeeds; relative links in the Markdown docs work except one anchor

**Found:**

- Two kpz processes saving at once lose changes that were reported as saved
- Enpass exports are accepted and imported wrongly
- A CLI save drops Finder tags and comments, ACLs, the creation date and the file's group
- kpz crashes with exit code 134 when its output pipe is closed, also after a successful save
- A line break in the database description blocks every settings change
- Merging a copy that KeePassXC saved adds an identical history version to entries without an AutoType element
- Interrupted saves leave encrypted temporary files that nothing removes
- kpz strength shows the typed password on the terminal
- --keep without --backups is ignored without a word
- The port rule in the URL matching documentation contradicts the code
- Website and docs text that does not fit
- A file whose Argon2 memory is not a multiple of 1,024 bytes is refused

**Not tried:**

- Real exports of the other password managers: only synthetic files written from general knowledge of the formats were used
- KeePass 2.x, KeePassium, KeePassDX, Strongbox and the KeePassXC window: only keepassxc-cli was used
- Twofish files from a second writer: my Python tool has no Twofish; Twofish was checked with keepassxc-cli and the fixtures
- The settings form of the Windows and GTK apps with a multi-line description: other machines
- The Mac app's own saving (replaceItemAt) for tags and ACLs: other lane
- Public suffix list compared with a current copy: none found on this Mac; about 35 suffixes were checked by hand
- HTML validity with a current HTML5 checker: the installed tidy does not know HTML5 elements; only the site's own tests ran
- External links of the website and docs: no internet requests were made
- Build commands in the guides for Apple, Android, Windows and Linux, and the static Linux terminal build: other lanes
- Slow-KDF fixtures as cargo tests (--run-ignored): not started; the 2 slow fixtures were opened, edited and merged through the CLI instead
- Fuzzing targets in fuzz/: not run
- Importing 50,000 entries by edit script: only up to 4,000 entries (1.3 s, growing about with the square)

## Second round, on the repaired builds

**Windows Server 2019: setup, clipboard, KeePass 2.62 and KeePassXC 2.8.0**

- tools/windows/test-setup.ps1: all checks passed (exit 0) with the fixed app and proxy and fresh settings. The script builds its own setups with NSIS 3.11 and a test-channel updater that I built on the server with the Rust 1.100.1 GNU toolchain.
- Shipped setup by eye at 100 %: install for one user, finish page starts the app, update question appears once the window is in front, No is saved (update_check false).
- .kdbx double-clicked on the desktop opens in KeePassZero at its unlock page (100 % and 150 %), with the database icon.
- Setup over an app sitting only beside the clock: it says KeePassZero is open and offers Retry or Cancel. After Quit from the icon, Retry installs.
- Uninstall with the app open: same message, then completes after Quit. Without the settings box, settings.json and Backups stay. With it ticked, settings.json is removed and Backups stay. Program folder, uninstall key, file type and shortcuts are gone both times.
- 150 % (switched live): wizard is readable (bitmap-scaled by Windows), first-start update question and main window are sharp, database opens, uninstaller works.
- Clipboard, read back to prove it: a copied password is empty after the 10 s timeout, after Ctrl+L, and after closing the window quits the app.
- KeePass 2.62 file (history, attachments, TOTP, tags, colours, override URL, auto-type, custom data, custom icons, expiry, recycle bin): an edit and a delete in the Windows app change only what was meant when re-read by KeePass.
- KeePassXC 2.8.0 rewrite of that file (keepassxc-cli on the Mac), then an edit in the Windows app: KeePass sees only the changed user name and one new history item.
- The Windows app reloads a change KeePass wrote while it was open ('Updated from disk').
- Divergent copies: kpz merge of a stale copy brings no deleted entry or group back. Merging the newer file into the stale one applies the deletions. KeePass Synchronize agrees. The losing password of a two-sided edit is in history.
- KeePassXC merge keeps the deleted items in its own result (its merge behaviour); merging that result back with kpz did not bring them back.
- Browser protocol only, with a scripted client over the fixed proxy (not the extension): Deny, Pair, fill consent, one-time code (equals kpz totp at that time), save new login, denied update, allowed update, lock, locked database refused. Saved and updated logins verified with kpz.
- Browser integration > Install for Firefox writes the HKCU key and manifest pointing at the portable proxy.

**Linux: browsers, clipboard**

- Firefox ESR 153.9 with KeePassXC-Browser 1.10.5.1 (sha256 matched): pairing with Deny and with Pair; fill question with Deny (nothing filled) and Allow Until Locked; user name and password filled on the 127.0.0.1 page with 0.5 s delay; one-time code filled; save of a new login (in 'Browser Passwords', 'Saved and verified'); update of an existing password (history kept). Needed the native messaging manifest copied to ~/.mozilla, see notes.
- Chromium 156 with Debian's webext-keepassxc-browser 1.9.7 (official Debian source): pairing, fill, one-time code, update; Deny on a save left the entry count unchanged; locked database gave no fill
- Locked database in both browsers: nothing filled; after unlock and Reload in the Firefox popup it asked for permission again
- GTK clipboard: copied password gone after 32 s (30 s setting), at lock and at Ctrl+Q. No clipboard manager ran, so the quit case would also clear by X11 ownership alone.
- Terminal app (run in a pty, checking the OSC 52 sequences): clear sent after 30 s, on Ctrl+L, Ctrl+C, SIGHUP and SIGTERM
- Idle CPU with 10,000 entries, browser integration on, 75 s after unlock: 2 and 0 ticks per 20 s
- Ctrl+L locks and Ctrl+Q quits with the editor, generator, preferences, delete-for-good question, rename group, shortcuts and browser integration dialogs open; a changed editor left an encrypted draft
- Right-to-left (Arabic): password '12-34#5!' shown in the right order in the entry view and when typed and revealed in the editor; user name right in the list and entry view
- Web address with a password in it: list and entry view hide the password, the editor shows it, and it survived a title-only save and an edit of the path
