# VaultBadger for Linux

The GTK 4 app makes, opens and edits local KDBX 3.1 and 4.x databases. Saves write KDBX 4.1.
Use [synthetic copies for testing](LINUX-MANUAL-TESTS.md). The 1.0 beta provides Linux source for local builds.

For a terminal or a system without GTK, use the [static CLI and TUI](LINUX-TERMINAL.md).
Both clients share the same recovery directory and writer lock. The private
`keepasszero` directories stay in place across upgrades so settings, backups
and browser registrations remain available.

## Run a local build

Choose `x86_64` for Intel or AMD and `aarch64` for 64-bit ARM. In the directory
containing the AppImage and its matching checksum, run the following in Bash.

```bash
app="VaultBadger-1.0.0-beta.7-$(uname -m).AppImage"
sha256sum -c "$app.sha256" && chmod +x "$app" && "./$app"
```

These builds need a graphical desktop with **system GTK 4.10 or later** and
compatible GNU/Linux libraries. GTK is dynamically linked and isn't bundled.
With an older or a missing GTK the AppImage says so and ends; on a system
without the GNU C library (Alpine) it does not start at all. The icons come from
the Adwaita icon theme and need the SVG loader of gdk-pixbuf, which a minimal
installation can lack (`gdk-pixbuf-loader-rsvg` on openSUSE).
The builds were made on Debian 13. When FUSE mounting is unavailable, try
`APPIMAGE_EXTRACT_AND_RUN=1 "./$app"`. This still requires the system libraries.
The local checksums detect transfer errors. They do not authenticate a publisher.

### Open databases from the file manager

Desktops do not know the `.kdbx` type by themselves. From the source folder,
install the type and the desktop file for your user:

```bash
xdg-mime install --mode user packaging/linux/vaultbadger-kdbx.xml
install -Dm644 packaging/linux/org.vaultbadger.VaultBadger.desktop \
  -t ~/.local/share/applications
install -Dm644 site/img/icon-128.png \
  ~/.local/share/icons/hicolor/128x128/apps/org.vaultbadger.VaultBadger.png
```

Then edit `Exec=` in the installed desktop file to the full path of the AppImage
or the program, keeping `%f`, and run
`update-desktop-database ~/.local/share/applications`.

## Open and browse

- Open a file with **Ctrl+O**, the start page or **Open** at the top left, whose menu also has the
  files opened last. Or pass local files when launching. Each
  distinct path opens a window. With desktop integration, you can also use
  **Open With** on a KDBX file. Choosing
  another database locks the current one. **Cancel** leaves it open.
- After locking or quitting, open and unlock the same file to return to its
  group or one-time codes list and entry. GTK keeps only IDs in the private
  per-database state file named `view`. The search starts empty. Recovery
  copies have no saved position. The terminal client has its own interface.
- **New Database…** makes one with a password, a key file or both. It can write a
  passphrase and the key file for you, and protect it with a [hardware key](#hardware-key).
  A KeePass database cannot be the key file of a new master key, because every save changes it.
- **New Window** in the main menu opens another database beside this one. One database opens in one window only,
  also when you reach it through a link. **Quit** (Ctrl+Q) closes all windows. If the preferences reopen databases
  at the start, those that were open then come back, each locked.
- Minimizing a window locks it where the desktop tells the app. GNOME and KDE on Wayland do not.
  There, use **Ctrl+L** or a short idle time in the preferences.
- Supply a password, a key file, a [hardware key](#hardware-key), or several of them. Leave
  the password blank for the others alone.
  The app limits databases to 512 MiB and key files to 16 MiB. It asks before an unlock
  that needs more than 1 GiB of memory or unusually much work: a file from someone else may be
  made to freeze your computer. The answer holds for that cost until you quit.
- The side bar lists all entries, favorites, one-time codes, passkeys, groups, tags, entries that
  expire soon and the recycle bin. A group shows its own entries, not those of its subgroups.
- Groups close and open with their arrow, or with **Left** and **Right**. Drag an entry or a group onto a group to
  move it, or an entry onto the recycle bin to delete it; a closed group opens when you hold the drag over it. Dragging works within one window, and not in
  recovery copies, during a save or while an editor is open.
  **Ctrl+F** searches the whole database outside the recycle bin, whatever is chosen on the left:
  titles, usernames, websites, notes, tags and custom fields that are not protected, and passwords
  and protected fields too if the preferences say so. Choose the
  recycle bin first to search in it.
  The button above the entries orders every list and switches between a list and a table with
  sortable headings. The numbers are the entries of each list.
  Drag the lines between the three columns to change their widths.
- Use the copy button beside a field, or the shortcuts. **Ctrl+?** lists them all. Passwords
  and protected fields stay masked until you show them. Time-based codes
  update every second, with the time they have left. A message says what was copied and when it is
  cleared. Clipboard clearing only applies
  while the app owns the copied item. A save does not shorten the time, a lock clears at once.
  Clipboard history tools may retain copies. **KDE's Klipper does**: it keeps copied passwords in
  its history, in clear text on disk (`~/.local/share/klipper`), also after the app cleared the
  clipboard or locked. The hint that asks a history to leave a value out does not reach it. Turn
  the history off, or clear it in Klipper, if that matters. GNOME's clipboard extensions and tools
  such as Diodon may do the same.
- **Ctrl+L** locks. The app also locks when it was not used for a while and
  listens for GTK screensaver and system login manager events.
  Desktop support varies. A screen locked by XScreenSaver (the LXQt default on Debian) is not
  seen. Lock manually before leaving, or set a short idle time. The file selection
  stays in the window for unlocking. Closing the window forgets the selection.
- **Preferences** (**Ctrl+,**) sets the time until locking (5 minutes at first) and until the clipboard
  is cleared, locking when minimized, light or dark, whether recent files are remembered and whether the
  databases that were open come back at the next start (locked), searching in hidden fields and how many
  backups to keep. The appearance and the accent
  colour follow the desktop through its portal, and so does the request for higher contrast.
  A GTK theme of your own, also one with high contrast, keeps its colours. Settings are in `$XDG_CONFIG_HOME/keepasszero`. They hold
  file paths while recent files are on, never passwords or key files.
- Use a fully downloaded local copy in a synced folder. The provider handles
  transfers. The app works on local files without signing in to any service.
  Quick unlock remains separate work.

## Edit and save

Double-click an entry or use **Ctrl+E**. Open different entries in separate
windows. Use **Ctrl+N** for a new entry and **Ctrl+Shift+N** for a subgroup.
Select a group first or the new item goes in the root. **F2** renames the
selected group. The menu above the details and a right-click on an entry or a group (**Menu** or
**Shift+F10** on the keyboard) move, duplicate, restore and delete. **Group** in the main menu has
the same for the selected group.

The editor holds the icon, the standard fields, tags, expiry (date and time) and custom fields. Passwords and other protected
fields start blank. Leave these untouched to keep their values, type a replacement or
select **Remove the password**. Separate tags with commas or semicolons. **Generate…** makes a password or passphrase and shows its
strength. **Ctrl+G** opens the generator alone. **Delete** (**Ctrl+Delete**) moves an entry
to the recycle bin at once, and **Undo** (**Ctrl+Z**) brings it back. While you type in the search
field these keys edit its text instead. The app asks first when the deletion is for good.

An entry's menu also has:

- **One-Time Code…**: paste a setup link or key, compare the new code with the website, then save.
- **Attachments…**: add, save and remove files. A saved copy is not encrypted, but only your user can read it.
- **History…**: see what changed since a version, show or copy its password, restore or delete it.
  In the recycle bin and in a recovery copy it is for reading only.

The main menu has the following, some of it under **Database**:

- **QR Code or Setup Link…** lets you **Choose QR Image…** (PNG, JPEG or BMP), **Paste Screenshot**
  or paste an `otpauth://` link. Include a single code and its white border. For an authenticator
  setup, check the preview and choose **Add Entry**. Use **One-Time Code…** on an existing entry
  to save it there. Delete setup screenshots and clear any clipboard history when you finish.
  They contain the setup key.
- A browser's passkey QR connects a nearby phone. For direct sign-in on Linux, choose
  **Open Browser Integration** and follow the [passkey steps](#sign-in-with-a-saved-passkey).
  To continue on a phone for a request you started here, choose **Show QR Code for Phone** and scan with
  VaultBadger on the phone while the browser waits. Keep Bluetooth on. The picture closes
  after 90 seconds. If the browser stopped waiting, request a fresh code there. Never scan a code someone sent you.
- **Undo** and **Redo** of saved changes, until the database is locked or merged.
- **Password Health…**: reused, weak and expired passwords, checked on this computer.
  **Leave Out** keeps an entry out of the check.
- **Import Passwords…** from CSV, Bitwarden JSON and 1Password 1PUX, into a new group.
  **Export Passwords…** writes an unencrypted CSV file. Delete it when you are done.
- **Merge Another File…**: bring in the changes of another copy of this database that has the same master key.
- **Database Settings…**: name, history limits, recycle bin, cipher and key derivation.
  **Change Master Key…**: password, key file and hardware key. It asks before the password or the key file goes.

**Ctrl+S** or **Save** submits one editor. **Cancel** or **Esc** closes it, and asks first when you
changed something: go on editing, keep an encrypted draft in **Recover**, or discard. Saving a 3.1 file requires explicit
approval for conversion to 4.1. The previous format remains in the backup.
When the editor reports weak derivation settings, saving retains them.

- A private snapshot is encrypted and verified in the recovery folder.
  A sibling temporary file is flushed, read back and checked against the
  updated vault. The previous disk contents are backed up and checked before
  atomic replacement. The app verifies the installed bytes before retiring
  the pending copy.
- If an outside writer changed the database, the editor tries one compatible
  entry merge against the authenticated file. Your edits are made again on what the file
  holds now, so other fields changed elsewhere stay. If the submitted fields would
  be lost, the file is incompatible, a structural change conflicts or another
  race occurs, compare the pending copy and the current file. A simultaneous
  save can also leave a pending copy. Avoid concurrent writes. A writer that
  ignores coordination can still race the final check and rename.

## Automatic merging and OneDrive

**A successful unlock can update the primary file without pressing Save.**
GTK and the TUI reconcile local KDBX 4 files with the `.kdbx` extension.
Recovery previews never start monitoring. Convert a KDBX 3.1 file explicitly
before relying on automatic merging.

When using UTM VirtFS with OneDrive, download the file on the Mac before
opening it in Linux. An online-only placeholder can return a temporary
read error in the VM. If that happens, let the Mac finish downloading the
file and reopen it in Linux. See the [OneDrive trials](work/done/linux-onedrive.md).

While unlocked the app checks the primary file and the surrounding folder
every two seconds. It compares content about every 30 seconds even if size
and timestamp match. It waits for two stable observations before responding
to a change. Leave the database open after saving. An open editor defers
the refresh until you save or close it. A brief rename gap is tolerated.
Persistent read failures or an incompatible replacement can lock the app.
Check the primary and **Recover** before continuing.

- If a new file already includes the local changes, the view updates without
  another write. Identical file contents do not trigger another save.
- If the incoming file lacks local changes, the app merges on top of that
  authenticated version, preserving its encryption settings. It backs up
  the incoming version and verifies the replacement. For competing changes
  to one entry, check entry history and the previous local copy in Recover.
  The disk version wins a timestamp tie.
- Locking stops monitoring. A submitted operation may finish without
  reopening the vault. On the next unlock at the same path the app compares
  the current file with the last encrypted local **checkpoint**. This works
  after quitting too. No password, key file or background service is needed
  while closed. A moved file or different state directory starts a new history.
- If a checkpoint cannot be authenticated, both files remain available for
  inspection and automatic merging pauses. If the primary is missing, open
  the checkpoint from Recover with its original credentials and export to a
  **new path**.

### Conflict copies

Nextcloud can leave an offline edit in a local `(conflicted copy …)` file
while the primary contains the server revision. Open the primary on the
machine that has the conflict copy. Check both edits, keep the sibling and
let Nextcloud upload the merged primary before checking the other clients.
In the [three-client trials](work/done/linux-nextcloud.md) these siblings
stayed local. A fresh client could download only the primary.

**For a deliberate rollback**, close the editors on every machine. Download
the historical version into a separate folder outside sync and review it
there. Give it a new path if you decide to use it. Restoring over the active
path can cause an unlocked client or its checkpoint to put newer edits back.

For `Vault.kdbx`, recognized names include `Vault-DESKTOP-123.kdbx`,
`Vault-LAPTOP-456.kdbx`, `Vault-PC2.kdbx` and
`Vault (conflicted copy 2026).kdbx`. Matching is case-insensitive. Names
are only hints. Each copy must authenticate with the current credentials,
have the same nonempty database root identifier and pass the merge checks.
The original sibling files stay untouched.

The automatic scan skips links, limits input to 512 MiB total and leaves a
set of more than eight matches for manual review. A custom device suffix,
numbered duplicate such as `Vault (1).kdbx`, or translated conflict label
may not match. Compare these separately on disposable copies. Keep
intentionally independent branches outside matching names. Never remove a
provider copy until you have independently checked the result.

### Nextcloud shared folders

**A verified save confirms the local file.** Check Nextcloud's status and
an independent server download before relying on a change on another device.
Permissions can reach the desktop later than the server. In the [desktop
trials](work/done/linux-nextcloud-desktop.md), a local file stayed read-only
after editing rights returned, until the owner's next update arrived.

If a save is refused, inspect **Recover** and export any pending copy outside
sync. Keep the original conflict file too. When edit access returns, reopening
the primary can merge offline changes and upload them. Compare the versions
before resuming if those changes should stay separate.

**Removing a share does not erase existing copies.** Revocation removed
the synced primary in the trial. A previous encrypted checkpoint could still
be opened locally with the original credentials.

## Browser integration

Through the unmodified KeePassXC-Browser extension, VaultBadger can fill and save
logins, create passkeys and use them to sign in. Browser integration is **off**
until you turn it on. It opens no network connection.

1. Open the main menu, **Browser Integration and Passkeys…**, and turn on
   **Let browsers use the open database**.
2. Install the KeePassXC-Browser extension from your browser's own store and
   restart the browser.
3. Unlock a KDBX 4 database and choose Connect in the extension. Compare the key
   fingerprint, name the connection and choose **Pair**. The pairing is saved
   in the database.
4. When a site has a login, VaultBadger asks before it hands it over: **Allow Once**, **Allow
   Until Locked** (this browser, this site and the entries that match now) or **Deny**. Saving a
   login asks every time.

- Chrome, Chromium, Brave, Edge, Vivaldi and Firefox are set up when their
  configuration folder exists. Firefox 147 and later can keep it in `~/.config/mozilla`. There
  the extension needs Firefox 164 or later. If a browser already uses another program,
  usually KeePassXC, nothing changes until you choose **Use VaultBadger…** and
  confirm. That program's file is kept beside ours and put back when you turn
  browser integration off.
- **Flatpak and Snap browsers cannot connect.** Their sandbox keeps them from
  starting the helper program. Use a browser package of your distribution.
- VaultBadger asks before it fills or saves. **Deny**, closing the question,
  locking and two minutes without an answer all refuse the request.
- Locking or closing the database ends the browser's access at once. The extension
  stays connected and hears only that no database is open. A click on it brings the
  window forward to unlock, where the desktop lets a program do that, and after the
  unlock it goes on without **Reload**. What a
  browser saved goes through the same verified save as your own edits. If you
  lock just after it, the save finishes in the background.
- The unlocked database you used last answers. When you started the app several
  times, one of these processes answers. Another with an open database takes over when the
  first has none open any more or ends; then press **Reload** in the extension.
  KDBX 3.1 files and recovery copies never answer.
- **Paired with this database** in the same window lists the browsers and
  revokes them.

The helper `vaultbadger-proxy` must be beside the app. Turning the feature on
copies it to `$XDG_DATA_HOME/keepasszero` (`~/.local/share/keepasszero`), so the
AppImage can move. It talks to the app over a private socket in
`$XDG_RUNTIME_DIR/keepasszero` that only your user can open. Turning the feature
off removes the copy, the socket and the browser files.

### Sign in with a saved passkey

1. Pair the extension as above. The **Browser Integration…** button under an
   entry's passkey opens the same settings. In KeePassXC-Browser settings, choose
   **General → Passkeys → Enable passkeys**.
2. Start passkey sign-in on the website. If the browser already shows a phone QR,
   close it and start again. No screenshot or phone is needed.
3. Check the website and browser shown in VaultBadger. Select the account,
   enter the database master password when required and choose **Sign In**.
   If you use a key file, keep it available.

Approve each sign-in separately. **Deny** cancels the request. With **Enable
passkeys fallback** on, the browser may then offer another method. It can also
do this if the database has no matching passkey. A database without a master password
can answer only requests that allow you to skip user verification.

### Create a passkey on this computer

Use the GTK app and a writable KDBX 4 database.
Pair KeePassXC-Browser and enable passkeys as above. No phone is needed.

1. Sign in to the website. In its security settings, choose **Add passkey**.
2. Check the website, browser and account in VaultBadger. Under **Save to**,
   keep the suggested login, pick another login for this site or choose a
   new entry in **Browser Passwords**. If there are no eligible logins,
   VaultBadger offers a new entry. Existing passwords and passkeys stay intact.
3. Enter the database master password when required and choose **Create Passkey**.
   Keep your key file or hardware key available if you use one. Wait for the
   website to confirm, then try signing in with the saved passkey.

If the browser closes during the save, check the site's passkey list before
removing a local key. Keep another way to sign in until you have tested it.

## Hardware key

A KDBX 4 database protected with a YubiKey (HMAC-SHA1 challenge-response, the way
KeePassXC does it) opens with **Use a hardware key** in the unlock form. Choose
the slot, unlock and touch the key when it blinks. **Cancel Unlock** ends the wait.
The app remembers the choice for each database while recent files are remembered:
a digest of the path and the slot number, nothing else.

- **Every save asks the key again.** Leave it plugged in and watch the status line.
  Reading a version that another program saved can ask for it too. If the key is
  missing or not touched in about 15 seconds, nothing is written and the change
  stays open to be tried again. If you lock meanwhile, or close an editor with
  unsaved changes, an encrypted copy goes to Recover. It needs the same key.
- With more than one YubiKey attached, unplug the others.
- If the app says that this computer does not let you use the key, your user has
  no access to its `hidraw` device. Install the package of your distribution that
  brings the udev rules for YubiKeys, for example `libu2f-udev`, `libfido2` or
  `yubikey-personalization`, and plug the key in again. Do not run the app as root.
- **Change Master Key…** adds a key, replaces it, keeps it with a new password, or removes it.
  Plug in only the key to use from now on. To keep the current key, plug that one in: another
  one is refused.
- Keep a second YubiKey with the same secret: without it a lost key means a lost database.

## Backups and recovery

**Ctrl+R** or **Recover** locks the library and lists encrypted copies by
time, type, database identifier and size. Unlock one with the credentials
that protected that version, including any key file. Inspect it read-only
and use **Save a Copy** to export to a **new filename** on a filesystem
supporting hard links. An existing destination is never replaced. Reopen
the export to edit it.

The recovery folder is `$XDG_STATE_HOME/keepasszero/recovery` or
`~/.local/state/keepasszero/recovery` by default. Keep it private, persistent
and outside synced storage. Each canonical path has its own subfolder.
The app retains ten rolling backups per path after successful rotation, or as many as the
preferences say (1 to 100).
The checkpoint is the exact authenticated encrypted KDBX, including for a
file opened without editing. Up to three prior checkpoint generations are
kept separately when a normal backup did not already cover that revision.
Pending copies are separate and do not expire. Review them before removing
unneeded copies. Moving a database changes its identifier.

- **Discard** drops the editor's unsaved changes. Closing a changed editor,
  locking or quitting normally attempts to keep each draft separately as
  an encrypted KDBX 4.1 pending copy. A submitted save may finish after lock.
  Refresh the recovery list if encryption was still running when you opened it.
- A draft is not guaranteed. A crash before staging, encryption failure,
  invalid input or unavailable storage can prevent it. The app locks even if
  draft creation fails. If an ordinary save reports a storage problem and
  leaves the form open, correct the problem and retry before closing.
- Read-only and multiply linked files are refused for replacement, and the
  message says which it was, as it does for a full disk. Keep
  independent backups while testing. A recovery folder on the same disk
  cannot protect against loss of the disk.

## Build and test

Use the repository's Rust toolchain, a C toolchain, pkg-config and GTK 4
development files (at least 4.10). The tests also need Xvfb, xauth and
dbus-run-session; with python3-xlib installed they also press keys. Run these
commands at the repository root.

```bash
export CARGO_INCREMENTAL=0
nice -n 19 cargo build --locked --release -p kpz-linux --features linux-ui
nice -n 19 cargo build --locked --release -p kpz-browser --bin vaultbadger-proxy
nice -n 19 cargo clippy --locked -p kpz-linux --features linux-ui --all-targets -- -D warnings
GDK_BACKEND=x11 GTK_A11Y=none GSK_RENDERER=cairo GSETTINGS_BACKEND=memory GIO_USE_VFS=local \
  nice -n 19 xvfb-run -a dbus-run-session -- cargo test --locked --release -p kpz-linux --features linux-ui
```

The feature is off by default. Normal workspace tests alone skip the Linux UI.
The native executable is `target/release/vaultbadger`. Browser integration needs
`vaultbadger-proxy` in the same folder. The packaging script puts both in the AppImage.

## Make an AppImage

Install build prerequisites separately. Packaging uses Bash, jq, curl,
GNU coreutils, desktop-file-validate and mksquashfs. Run
`nice -n 19 tools/linux/package.sh`. Output and a matching SHA-256 file land
in `dist/linux/`. For a cross-build, pass `x86_64` or `aarch64` after configuring
the Rust target, linker, pkg-config and target GTK development libraries.

The build script fetches the architecture's pinned Type 2 runtime from GitHub.
For offline packaging, set `KPZ_RUNTIME_DIR` to a directory containing
`runtime-aarch64` or `runtime-x86_64` and cache the Rust dependencies first.
A missing or mismatched local runtime stops packaging. Review the
[distribution gates](work/linux.md) before sharing any build.
