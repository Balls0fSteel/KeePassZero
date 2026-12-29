# KeePassZero in a Linux terminal

The local preview combines the existing CLI and a keyboard editor in **one
static executable per architecture**. No GTK, AppImage launcher, display server,
D-Bus service or network is required. Start with a disposable copy of a
[synthetic fixture](../tests/fixtures/MANIFEST.md). Keep a separate baseline.

## Run

From the local `dist/linux` directory, choose `aarch64` for ARM64 or `x86_64`
for Intel and AMD. The checksum file covers both the raw executable and
the archive. The archive adds the project licence and third-party notices.
Checksums detect transfer errors and do not authenticate the publisher.

```bash
app="kpz-static-1.0.0-beta.4-$(uname -m)"
sha256sum --check "$app.sha256"
"./$app" --help
"./$app" tui
```

Use a terminal with ANSI cursor addressing and an alternate screen. In a
locale that is not UTF-8 the frames and signs are drawn in ASCII.
The minimum is 28 columns by 9 rows. From 97 columns the sidebar, entries
and details appear together. **?** lists every key in the unlocked library.
Use **Ctrl+L** to lock before you leave, detach a multiplexer or let the
computer sleep. A terminal cannot guarantee notification of a desktop lock,
forced process stop, machine suspend or disconnected client.

A master password that was **pasted**, or typed faster than the program reads it,
can stay in the program's memory after locking: the buffers of the terminal
library are not wiped. Typed key by key it is not kept. To be sure after a
paste, quit the program.

## Open and navigate

- Type a path or launch with `"./$app" tui demo.kdbx --key-file demo.key`.
  Omit the key option when unused. Inside the form, enter literal paths
  relative to the starting directory or absolute paths. Shell expansion is
  disabled. Use **Tab** or **Shift+Tab** to change fields, **Ctrl+U** to clear
  one and **Enter** to move to the password or submit. Leave the password
  blank for a key-only file. **Ctrl+O** locks and returns to path entry.
- The unlock page lists the databases opened lately. **Down** goes past the
  password into the list and **Enter** takes a file. Only paths are kept, and
  only while **Recent files** is on in the preferences.
- **Ctrl+N** on the unlock page makes a new database with a password, a key
  file or both. It can also make the key file. It never replaces a file.
  It asks before it leaves out the password.
- The keys that work now are in the last line, the most needed ones first, and **?** lists
  all of them. From 71 columns the sidebar stands beside the entries, from 97 also the
  details. The frame of the part that has the keys is in the accent colour. The app uses
  the 16 colours of the terminal, so it follows a light or dark theme, and a 24-bit accent
  where `COLORTERM` says `truecolor`. It uses no colour when `NO_COLOR` is set or the
  terminal type is monochrome. A pointer marks the chosen row in every case.
- **Tab** switches between the sidebar and the entries. The sidebar holds All
  entries, Favorites, One-time codes, Passkeys, Expiring (expired or within 30
  days), Recycle bin, the groups as a tree and the tags. Move with arrows,
  **j/k**, **Home/End** or page keys. **s** sorts the entries by title,
  username, website or last change, as the GTK app does; the order in use, chosen again,
  turns around. **/** searches titles, usernames, URLs, notes,
  tags and custom fields that are not protected. More terms narrow the list, and
  `tag:work`, `title:`, `user:`, `url:`, `notes:` and `-word` are understood.
  Press **Enter** to accept or **Esc** to clear. From the entry list **Esc**
  resets all filters.
- **Enter** opens details. Up and down scroll by field. **p** reveals a
  resolved password and **t** a time-based code for up to ten seconds, with a
  bar for the time the code has left. Digits and symbols of a shown password
  have their own colours.
  Press the same key again to hide. **Esc** returns to the list. Long values
  may require resizing. Control characters are replaced for display.
- A click chooses a place, an entry or a field, a second click on an entry opens
  it, and the wheel scrolls. The mouse never changes anything. Hold **Shift** to
  select text with the terminal, or start with `--no-mouse`.
- Five minutes without input locks the vault, or the time in the preferences. **Ctrl+Z** locks before job
  suspension. Closing the terminal window locks and ends the
  app. **q** exits from the library, **Esc** from unlock, **Ctrl+C**
  from any screen. Terminal logging, screenshots and multiplexer history can still capture visible data.
  Use only trusted terminals and disable recording.

- **c** lists the values of an entry. **p** shows the selected one and
  **Enter** copies it. Copying uses the terminal's own clipboard sequence
  (OSC 52). The app asks the terminal to clear the clipboard after 30 seconds
  (or the time in the preferences), at lock and at exit. It cannot check either step: some terminals ignore the
  sequence, some ask first, and a clipboard history can keep a copy. Clearing
  also replaces anything copied elsewhere in the meantime. The app does not copy
  inside tmux, screen or on the Linux console, nor values over 16 KiB.

## Edit, save and recover

**n** adds an entry, **e** edits it and **d** requests deletion. **g** adds
a subgroup and **r** renames the selected group. New items go into the selected
group or the root when using a virtual list. **Tab** advances through title,
username, URL, password, notes, tags, expiry date and custom fields. Separate
tags with `;`. The expiry date is `YYYY-MM-DD` or `YYYY-MM-DD HH:MM` in UTC,
and empty means never. **Ctrl+J** inserts a newline in notes, and a
paste keeps its lines. **Ctrl+G**
opens the password generator for the password or a protected field. **Ctrl+N**
adds a custom field and **Ctrl+T** switches its protection.
Existing protected values are never prefilled. Leave their inputs empty to
keep them, type a replacement or toggle removal with **Ctrl+D**. **Ctrl+S**
saves. **Esc** cancels with a discard question for changed forms. Answer
**y/n** to confirm or decline deletions, discards and KDBX 3.1 upgrades.

These keys work in the library. Each change is one verified save. Whatever
deletes, replaces or writes an unencrypted file asks first.

| Key | Action |
|---|---|
| **u**, **U** | Undo and redo the changes since unlocking |
| **d** | Delete the entry, or the group in the group list. It goes to the recycle bin, or for good if it is in the bin already or the bin is off. The question says which |
| **m** | Move the entry, or the group in the group list. This also takes an entry out of the bin |
| **E** | Empty the recycle bin |
| **y**, **f** | Duplicate the entry, or make it a favorite or not |
| **h** | History: compare, show an old password, restore or delete a version |
| **a** | Attachments: add, save a copy (not encrypted), remove |
| **o** | Set up, replace or remove the one-time code, from a link or a key |
| **w** | Password health, grouped by problem. **Enter** opens the entry, **x** leaves it out |
| **i** | Import CSV, Bitwarden JSON or 1Password 1PUX, after a summary |
| **X** | Export CSV (not encrypted) to a new file |
| **S** | Name, recycle bin, history limits, cipher and key derivation |
| **K** | Change the master key. The key file in use stays unless you choose another one, or none after a question |
| **,** | Preferences: minutes until locking (0 for never), seconds until the clipboard is cleared, recent files, backups to keep, search in hidden fields |

The preferences and recent files are those of the GTK app, in
`$XDG_CONFIG_HOME/keepasszero/settings.json` (`~/.config` by default).

A recovery copy is read-only, so keys that change it are refused.

The TUI shares [GTK save and recovery](LINUX.md#backups-and-recovery).
A save stages an encrypted, verified pending copy, checks the source, backs up
the previous file and verifies the replacement. Compatible external entry
changes can merge during save. If the file changed incompatibly, inspect the
pending copy. [Automatic merging](LINUX.md#automatic-merging-and-onedrive)
watches for late replacements and recognized Nextcloud and OneDrive conflict
copies while browsing. During such a check you can go on reading and searching.
What changes the database has to wait a moment. After lock
or quit it reconciles the encrypted checkpoint on the next unlock. A merge
may update the primary at unlock. Locking
or exiting with a dirty form attempts an encrypted draft. A submitted save
can finish after lock. If storage is unavailable or encryption fails, a
draft may be lost. Retry a failed save while the editor is still open.

Press **Ctrl+R** to lock and list checkpoints, drafts and backups, newest first. Wait for
any active operation and press again if prompted. Select with **Enter**, supply
that version's original credentials and inspect it read-only. **x** restores
to a **new path** on a filesystem that supports hard links. Reopen the result
with **Ctrl+O**. Keep the original until you have compared the two.

The recovery directory is `$XDG_STATE_HOME/keepasszero/recovery`, defaulting
to `~/.local/state/keepasszero/recovery`. Use the same private state location
across clients for writer exclusion and shared recovery. Each database path
gets ten rolling backups. Pending copies are separate. Keep independent backups.

## Command line

```bash
"./$app" create demo.kdbx
"./$app" verify demo.kdbx
"./$app" ls demo.kdbx
"./$app" tui demo.kdbx
```

Use **create** for new databases. CLI commands keep their stdin and exit-code
conventions. No arguments print usage. Only **tui** enters full screen and it
requires terminal input and output. Passwords come from a hidden prompt or
a trusted pipe with `--password-stdin`. Never enter real secrets in arguments,
shell history, redirected output or test scripts. **show --reveal**, **totp**
and **generate** intentionally print secrets. File paths and search arguments
can be visible to the shell and other processes.

**edit** takes a [tab-separated script](../crates/cli/src/script.rs) on stdin
after any password line. `--help` lists every line it knows, among them
`favorite`, `expires`, `set-otp`, `restore-history` and `setting`.
**history** lists the versions of an entry, **save-attachment** writes one
attachment to a new file (not encrypted) and **settings** shows the database
settings or changes the encryption with `--kdf` and `--cipher`.
**show --resolve** follows field references and prints their values only
together with `--reveal`. **create** and **passwd** make a new key file with
`--create-key-file`. None of these replace an existing file.
 The static CLI checks compatible checkpoints and
conflict copies before applying `edit`, `merge` or `passwd` and records
verified writes. Read commands and `verify` leave the primary untouched.
One-shot commands stop when they exit. Use `tui` for continuous monitoring.
CLI replacements use the shared writer lock and
default backups. An explicit `--backups` directory uses the existing custom
policy of three copies unless overridden by `--keep`. Open custom backups
by path. Only interactive edits have automatic pending drafts. The test
hardware key is disabled. The preview limits database and attachment reads
to 512 MiB, key files and CLI scripts to 16 MiB, and interactive input to
1 MiB per field. An unusual derivation cost is refused by the command line.
The terminal app asks first: after **y** it is allowed until the app ends, and
you type the password again.

## Build and reproduce

Use the repository Rust version, a GNU Linux target with static C runtime
and linker, Bash, binutils, jq, tar, gzip and coreutils. Cross builds need
the Rust target and matching target linker. The build rejects an unexpected
architecture, dynamic loader, required shared objects and local build paths.
The GTK feature stays off. The 1.0 beta ships terminal source only.

```bash
export CARGO_INCREMENTAL=0
arch=$(uname -m)
target="$arch-unknown-linux-gnu"
nice -n 19 tools/linux/package-static.sh "$arch"
app="$PWD/dist/linux/kpz-static-1.0.0-beta.4-$arch"
nice -n 19 cargo clippy --locked -p kpz-cli --features tui --all-targets -- -D warnings
state=$(mktemp -d)
XDG_STATE_HOME="$state" RUSTFLAGS="-C target-feature=+crt-static" \
  nice -n 19 cargo test --locked --release --target "$target" -p kpz-cli --features tui
# Also the preferences, recent files, mouse reports and ASCII signs.
nice -n 19 ~/.venv-linux/bin/python tools/linux/test-terminal.py "$app" --idle
nice -n 19 ~/.venv-linux/bin/python tools/linux/test-terminal.py "$app" --minimal
nice -n 19 ~/.venv-linux/bin/python tools/linux/test-replicas.py --local "$app"
```

Remove the disposable test state afterwards. The Python harness uses only the
standard library. **--idle** adds a real five-minute wait. **--minimal** needs
bubblewrap with user namespaces and builds an isolated root containing only
the executable, test workspace and kernel interfaces. For x86-64 on ARM64,
pass **--qemu** with a static qemu-x86_64 installed. Set `KPZ_TEST_TERMINAL`
to the absolute local binary path in the [GTK tests](LINUX.md#build-and-test)
to exercise a terminal write while a GTK form is open. Finish the
[manual tests](LINUX-MANUAL-TESTS.md#static-cli-and-tui) before daily use.

The [three-client test](work/done/linux-replicas.md) runs separate processes
with independent local files and recovery directories. It can also use
three preconfigured SSH hosts to run the same scenario across machines.
