# KeePassZero for Linux

The GTK 4 preview edits existing local KDBX 3.1 and 4.x databases. Saves write KDBX 4.1.
Use [synthetic copies for testing](LINUX-MANUAL-TESTS.md). The 1.0 beta provides Linux source for local builds.

For a terminal or a system without GTK, use the [static CLI and TUI](LINUX-TERMINAL.md).
Both clients share the same recovery directory and writer lock.

## Run a local build

Choose `x86_64` for Intel or AMD and `aarch64` for 64-bit ARM. In the directory
containing the AppImage and its matching checksum, run the following in Bash.

```bash
app="KeePassZero-1.0.0-beta.3-$(uname -m).AppImage"
sha256sum -c "$app.sha256" && chmod +x "$app" && "./$app"
```

These previews need a graphical desktop with **system GTK 4.10 or later** and
compatible GNU/Linux libraries. GTK is dynamically linked and isn't bundled.
The builds were made on Debian 13. When FUSE mounting is unavailable, try
`APPIMAGE_EXTRACT_AND_RUN=1 "./$app"`. This still requires the system libraries.
The local checksums detect transfer errors. They do not authenticate a publisher.

## Open and browse

- Open a file with **Ctrl+O** or pass local files when launching. Each
  distinct path opens a window. With desktop integration, you can also use
  **Open With** on a KDBX file. Choosing
  another database locks the current one immediately, even if you cancel.
- After locking or quitting, open and unlock the same file to return to its
  group or one-time codes list and entry. GTK keeps only IDs in the private
  per-database state file named `view`. The search starts empty. Recovery
  copies have no saved position. The terminal client has its own interface.
- Supply a password, a key file, or both. Leave the password blank for key-only.
  The preview limits databases to 512 MiB and key files to 16 MiB. It refuses
  unusual derivation costs and memory requests above 512 MiB.
- Choose all entries, entries with codes, or a group's direct entries. The
  recycle bin stays hidden. **Ctrl+F** focuses search within the current list.
  Search matches public titles, usernames, URLs and tags, ignoring case.
- Use the copy button beside a field. Passwords stay masked. Time-based codes
  update every second. Counter-based codes and protected custom fields are
  unavailable. Clipboard clearing after 30 seconds or on lock only applies
  while the app owns the copied item. Clipboard history tools may retain copies.
- **Ctrl+L** locks. The app also locks after five minutes without input in
  the window and listens for GTK screensaver and system login manager events.
  Desktop support varies. Lock manually before leaving. The file selection
  stays in the window for unlocking. Closing the window forgets the selection.
- Use a fully downloaded local copy in a synced folder. The provider handles
  transfers. The app works on local files without signing in to any service.
  Hardware keys, quick unlock and browser integration remain separate work.

## Edit and save

Double-click an entry or use **Ctrl+E**. Open different entries in separate
windows. Use **Ctrl+N** for a new entry and **Ctrl+Shift+N** for a subgroup.
Select a group first or the new item goes in the root. **F2** renames the
selected group. Start with an existing database. New database creation,
moving items and editing attachments or custom fields are still pending.

Edit the standard fields. Passwords and other protected fields start blank.
Leave these untouched to keep their values, type a replacement or explicitly
select **Clear existing value**. Deleting an entry needs confirmation and
uses the database's recycle-bin setting. Deletion can be permanent.

**Ctrl+S** or **Save** submits one editor. Saving a 3.1 file requires explicit
approval for conversion to 4.1. The previous format remains in the backup.
When the editor reports weak derivation settings, saving retains them.

- A private snapshot is encrypted and verified in the recovery folder.
  A sibling temporary file is flushed, read back and checked against the
  updated vault. The previous disk contents are backed up and checked before
  atomic replacement. The app verifies the installed bytes before retiring
  the pending copy.
- If an outside writer changed the database, the editor tries one compatible
  entry merge against the authenticated file. If the submitted fields would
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
The app retains ten rolling backups per path after successful rotation.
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
- Read-only and multiply linked files are refused for replacement. Keep
  independent backups while testing. A recovery folder on the same disk
  cannot protect against loss of the disk.

## Build and test

Use the repository's Rust toolchain, a C toolchain, pkg-config and GTK 4
development files (at least 4.10). The tests also need Xvfb, xauth and
dbus-run-session. Run these commands at the repository root.

```bash
export CARGO_INCREMENTAL=0
nice -n 19 cargo build --locked --release -p kpz-linux --features linux-ui
nice -n 19 cargo clippy --locked -p kpz-linux --features linux-ui --all-targets -- -D warnings
GDK_BACKEND=x11 GTK_A11Y=none GSK_RENDERER=cairo GSETTINGS_BACKEND=memory GIO_USE_VFS=local \
  nice -n 19 xvfb-run -a dbus-run-session -- cargo test --locked --release -p kpz-linux --features linux-ui
```

The feature is off by default. Normal workspace tests alone skip the Linux UI.
The native executable is `target/release/keepasszero`.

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
