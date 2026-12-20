# Graphical Nextcloud and shared folders

**Goal.** Check automatic delivery between independent desktop sessions,
including what happens when folders or write access disappear. See the
[remaining owner checks](../../LINUX-MANUAL-TESTS.md#nextcloud).

## Setup

One disposable server ran Nextcloud 35.0.4 with PostgreSQL. Three separate
x86-64 VMs ran the Debian 13 graphical Nextcloud client 3.16.7 with separate
non-admin accounts, desktops, keyrings, sync journals and recovery folders.
The owner shared folders with an editor and a reader. A private control
folder was never shared. The tests used synthetic databases only.

Each virtual X11 desktop had a window manager and tray. KeePassZero ran as
the GTK AppImage in extraction mode, the static CLI and the terminal editor.
Nextcloud ran continuously, including while KeePassZero was closed.
The harness controlled connectivity and checked delivery without launching
one-shot sync commands or copying files between clients. Server reads used
WebDAV over private tunnels. KeePassXC opened independent downloads.

Command-line account setup wrote profiles but the clients asked for sign-in
again. Normal browser authorization worked. After an initial two-way test,
we restarted the clients with a six-second remote polling setting for the
remaining cases. These trials do not measure default sync latency.

## Results

- [x] **Normal use.** Changes traveled in both directions. An open GTK form
      kept its typed entry while another edit arrived. Two open TUIs refreshed
      and a locked TUI stayed locked through an incorrect password.
- [x] **Restarts.** All three sync apps resumed without a browser. One whole
      desktop container restarted with its existing profile and keyring,
      received changes made while it was down and uploaded a new edit.
- [x] **Connectivity loss.** Disconnect the editor's server tunnel, save
      separate branches on both sides, then reconnect. The live TUI, locked
      GTK editor and closed CLI database reopened in the TUI recovered both
      edits. Each conflict file matched the original offline bytes. Local
      backups also preserved the earlier revisions.
- [x] **Real notifications.** The virtual trays exposed Nextcloud icons and
      responded to clicks. With a German client locale, a conflict triggered
      a Nextcloud notification and produced a recognized conflict filename.
      A separate trial with a fresh KeePassZero state recovered from the
      sibling alone. Check other languages separately.
- [x] **Read-only access.** The reader received owner updates. Its CLI save
      was refused. The TUI kept a pending edit that could be exported outside
      sync. The shared primary and server version stayed unchanged. Granting
      edit rights let this recipient publish a new entry. Downgrading the
      other editor during an open form blocked its save after permissions
      arrived. Restoring access allowed a later save.
- [x] **Offline downgrade.** The disconnected editor could still save to
      its writable local file. On reconnect, the server revision became the
      read-only primary. The local branch survived in a conflict copy and
      checkpoint. Automatic reconciliation refused to replace the primary.
      After edit access returned, the file remained read-only for at least
      38 seconds. It became writable after another owner update arrived.
      Reopening then preserved both edits across all accounts.
- [x] **Revocation.** The former editor lost server access, the synced
      primary disappeared and KeePassZero locked. The local checkpoint still
      exported the exact earlier revision. New edits stayed unavailable
      until the owner shared the folder again. Two-way sync then resumed.
- [x] **Concurrent editing.** Pause all three sync processes while the
      accounts have write access. Add a different entry in each TUI, leave
      all editors open and resume the processes together. All three new
      entries and both existing additions appeared exactly once. Every
      original branch remained recoverable. An owner rename also propagated
      after a separate two-writer conflict.
- [x] **Final audit.** The owner had 15 primary databases. Each recipient
      had the 14 shared databases and could not read the private control.
      All local primary hashes matched their server downloads. KeePassXC
      opened all 15 downloads. No backup or pending file appeared in the
      shared folders. After 35 seconds idle, the server ETags and client
      bytes were unchanged. Removed the four VMs, temporary addresses and
      test SSH key.

## Limits

Process suspension and a fresh virtual desktop session do not exercise
hardware sleep, OS screen locking, physical reboot or Wayland. Verify those
on the devices intended for daily use. Sharing was between individual
accounts on one server. Group shares, federation and independent OneDrive
clients remain separate cases.
