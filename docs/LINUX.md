# KeePassZero for Linux

The GTK 4 preview opens **read-only** snapshots of local KDBX 3.1 and 4.x files.
Use [synthetic copies for testing](LINUX-MANUAL-TESTS.md). There is no Linux release yet.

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

## Use the reader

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
- **Ctrl+L** locks. The reader also locks after five minutes without input in
  the window and listens for GTK screensaver and system login manager events.
  Desktop support varies. Lock manually before leaving. The file selection
  stays in the window for unlocking. Closing the window forgets the selection.
- A synced file must be available locally. Lock and unlock to read changes.
  The preview doesn't watch, merge, edit or save. It has no provider login,
  browser integration, hardware key support or quick unlock.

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
