# Independent Nextcloud sync trials

**Outcome.** Three Linux clients and a fresh fourth client agreed on all
20 primary files. Two additional sync passes changed neither the server
ETags nor the client file hashes. This proves byte agreement, including for
the deliberately truncated negative test. Content checks used the valid
fixtures separately.

## Setup and scope

One temporary server ran Nextcloud 35.0.4. Three separate x86-64 VMs each
ran the Debian 13 Nextcloud desktop command `nextcloudcmd` 3.16.7 with its
own disk, sync journal, home and private KeePassZero recovery state. They
signed in to the same disposable non-admin account through SSH tunnels.
The fourth client ran in a clean container on one of those VMs.

The tests used synthetic KDBX files, the static CLI and TUI in private
pseudoterminals, and the x86-64 GTK AppImage in extract-and-run mode under
Xvfb. The controller started real sync passes on demand. It never copied
database revisions from one client to another. Direct WebDAV reads and
KeePassXC provided independent checks. KeePassZero itself remained offline.

## Scenarios and observations

- [x] **Retry after server failure.** SQLite locked under concurrent downloads
      and the server returned HTTP 503. One client received eight of 18 files.
      A retry brought all 18 into agreement. We repeated the larger trials
      with PostgreSQL and fresh sync journals.
- [x] **Offline edits.** Start from identical copies. Edit independently,
      publish one branch, then reconnect the other clients. Nextcloud created
      five local conflict files in the first batch. All five matched the
      original offline revisions exactly. The live TUI, locked TUI after an
      incorrect password, locked GTK editor and closed sessions merged the
      independent additions. The original conflict files stayed intact.
      A third writer reconciled a CLI edit after reopening in GTK.
- [x] **Editing during delivery.** A GTK form preserved its typed entry on
      save. Discarding a TUI form showed the new server revision without
      adding the draft. A scripted edit after a conflict kept all three edits.
- [x] **Competing operations.** Independent reads verified the later protected
      value and its earlier version in history, an entry move plus a field
      change, and a newer permanent deletion alongside an unrelated addition.
- [x] **Three simultaneous uploads.** Three clients added different entries
      offline and started sync together. Two retained their local branches
      as real conflict copies. Reopening and syncing each client in turn
      produced one file with each entry exactly once. Two further syncs
      preserved the bytes, server ETag and local file metadata.
- [x] **Interrupted download.** Stop the sync process while a partial download
      exists. The old primary stayed intact. The next sync completed, the
      open TUI refreshed and KeePassXC extracted the exact 12 MiB attachment
      from a server download.
- [x] **Unsafe replacements.** Rename or delete a primary remotely, replace
      it with an unrelated same-password database, truncate it or change its
      master password. In each trial the TUI locked, opened the previous
      checkpoint read-only and exported an exact copy to a new path. It
      left the external result untouched.
- [x] **Provider recovery.** Downloaded seven historical versions across
      three databases and opened them independently. The final listing item
      in each case matched the current modification time and returned HTTP
      404 from the versions endpoint. We read that revision from the primary.
      Restoring a deleted file from trash recovered its exact bytes. Rolling
      another file back on the server propagated the older bytes. An open
      client then merged its newer edits back in and all clients received them.
      Keep intentional rollbacks at a separate path outside sync.
- [x] **Conflict files without a checkpoint.** A fresh state directory
      recovered the offline entry from the conflict file alone. The live GTK
      watcher also merged a genuine conflict. A password-plus-key-file trial
      merged both branches and refused the password alone on all three
      machines. The key file stayed outside sync.
- [x] **Final audit.** Only the expected KDBX files were present in the
      server folder. The clean client downloaded all 20 and reproduced
      every primary hash. Removed all four rented VMs, their temporary
      addresses and the test SSH key.

## Remaining checks

The [graphical client trials](linux-nextcloud-desktop.md) subsequently
covered continuous sync and shared folders across accounts. Use the
[desktop checklist](../../LINUX-MANUAL-TESTS.md#nextcloud) for physical
sleep, screen lock and local desktop behavior. Native AppImage FUSE
mounting and independent OneDrive clients remain separate tests.
