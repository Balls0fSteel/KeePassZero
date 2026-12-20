# KeePassZero for Linux

The GTK 4 preview edits existing local KDBX 3.1 and 4.x databases. Saves write KDBX 4.1.
Use [synthetic copies for testing](LINUX-MANUAL-TESTS.md). There is no Linux release yet.

For a terminal or a system without GTK, use the [static CLI and TUI](LINUX-TERMINAL.md).
Both clients share the same recovery directory and writer lock.

## Run a local build

Choose `x86_64` for Intel or AMD and `aarch64` for 64-bit ARM. In the directory
containing the AppImage and its matching checksum, run the following in Bash.

```bash
app="KeePassZero-0.1.0-$(uname -m).AppImage"
sha256sum -c "$app.sha256" && chmod +x "$app" && "./$app"
```

These previews need a graphical desktop with **system GTK 4.10 or later** and
compatible GNU/Linux libraries. GTK is dynamically linked and isn't bundled.
The builds were made on Debian 13. When FUSE mounting is unavailable, try
`APPIMAGE_EXTRACT_AND_RUN=1 "./$app"`. This still requires the system libraries.
The local checksums detect transfer errors. They do not authenticate a publisher.

## Open and browse

- Open a file with **Ctrl+O** or pass one local file when launching. Choosing
  another database locks the current one immediately, even if you cancel.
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
- Use a fully downloaded local copy in a synced folder. There is no provider
  login, watch service, conflict-copy scan, hardware key, quick unlock or
  browser integration in this preview.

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
- There is no background merge after save. Lock and unlock to read later
  changes. Never delete provider-created conflict copies until compared.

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
