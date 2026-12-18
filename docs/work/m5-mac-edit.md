# M5: Mac app, edit

**Goal (ROADMAP M5):** entry and group editing, generator, attachments, custom icons, tags,
history view; create database; database settings; auto-save; safe save through file
coordination; external-change merge and its UI; backups; undo for edits and moves.

**Done when:** two devices editing one file in iCloud Drive converge without loss (hand
check); every injected save failure leaves the original intact and the user informed; the
app is used daily by the owner on a real database with backups on.

## Design

- **File access** becomes read-write (`files.user-selected.read-write`); still nothing
  else (D10). The welcome window gains New Database (save panel).
- **Safe save (D11) in KPZPlatform:** under one coordinated write: re-check the identity;
  if it changed, hand the new bytes back for a merge and start again; write the new bytes
  to a file in the item-replacement directory for the target's volume, read them back, let
  the caller verify them (`Vault.verify_saved`), copy the current file to the backups,
  then `replaceItemAt`, and note the new identity. Any failure before the replace leaves
  the original untouched; the temporary file is removed. Every step has a fault-injection
  seam for tests.
- **Backups** live in the app container (`Application Support/Backups/<database key>/`),
  encrypted as they are, newest N kept (setting, default 10, 0 = off).
- **External change:** an `NSFilePresenter` per open database notices writes by others;
  the session reads the file, merges it (`Vault.merge`) and, when it had unsaved changes,
  saves the result. A merge that needs other credentials stops and asks; nothing is
  overwritten meanwhile.
- **Auto-save** (setting, default on): a short pause after the last edit, and before lock,
  tab close and quit. With auto-save off, Command-S saves and closing asks.
- **Undo** lives in the core: a bounded stack of whole-model snapshots per vault (values
  stay sealed), cleared by a merge, a credential or KDF change, and lock. Undo after a
  merge could drop the other side's changes, so it is not offered across one.
- **3.1 files:** the first save asks before upgrading to 4.1 (and warns when the file has
  no header hash), per the M2 review item.

## Checklist

Wave 1 (parallel, disjoint files)

- [x] A. Rust/FFI: undo/redo; history list, reveal, restore, delete; entry icon; group
      edit (notes, icon); database settings read and write; custom icons; duplicate
      entry; upgrade flags in `VaultInfo`; tests.
- [x] B. KPZPlatform: safe save, backups, file presenter, new file, fault injection; tests.

Wave 2

- [x] Entitlement read-write; session editing, save orchestration, merge on change,
      auto-save, save before lock, tab close and quit.
- [x] Views: entry editor (fields, protect, tags, expiry, attachments, icon), generator
      popover and window, history, groups (add, rename, move, delete, drag and drop),
      database settings, change credentials, create database, undo menu, unsaved mark.
- [x] Snapshots, VoiceOver labels, catalog strings.

Wave 3

- [x] Codex security review of save, merge and undo (15 findings, all fixed). The Gemini
      UI review was skipped to save quota; workers and the orchestrator checked snapshots.
- [x] Docs: SECURITY_DESIGN (save as built), UX (editing, shortcuts), PLAN, CHANGELOG;
      owner hand checks below.
- [ ] Owner hand checks (below), then M5 is done.

## Workers

| Part | Worker | State |
|---|---|---|
| A. Engine and FFI | Claude Opus | done, reviewed, committed |
| B. Safe save in KPZPlatform | Claude Opus | done, reviewed, committed |
| Session editing and saving | orchestrator | done |
| Entry editor, history, detail pane | Claude Opus | done, reviewed, committed |
| Groups, menus, settings, new database, banners | Claude Opus | done, reviewed, committed |
| Security review | Codex | 15 findings, all fixed |

## Findings

- Tests run outside the App Sandbox: whether `replaceItemAt` with the item-replacement
  directory works for a file granted through the open panel (and on iCloud Drive,
  external and network volumes) is a hand check.
- Bookmarks made by M4 are read-only: such a database cannot be saved until it is opened
  again with File > Open (the banner says so).
- A writer that does not use file coordination can still slip in between the last check
  and the swap (a narrow window; coordinated writers, iCloud and other apps using
  `NSFileCoordinator` cannot).
- The core adds no history version for two edits of one entry within the same second.
- Built and tested locally: history field comparisons, remembered generator settings,
  existing database icons in the editor and a declared, process-only drag type. Check
  drag and drop in a signed window and between tabs with copies of the same file.

## Hand checks for the owner

The app can now change your databases. **Try it on a copy first**, then on the real one
with backups on (Settings > General > backups; 10 by default). Backups are in
`~/Library/Containers/<app>/Data/Library/Application Support/<app>/Backups/`.

Build as in the [M4 work file](m4-mac-read.md) (same steps). A database
opened in M4 must be opened again once with File > Open before it can be saved.

| # | Check | Steps | Result |
|---|---|---|---|
| 1 | Edit and save | Open a copy, Command-N, fill in a title and password (try the dice button), Command-Return. Wait 2 s: the close button's dot goes away. Open the file in KeePassXC: the entry is there. | |
| 2 | History | Edit the entry twice, open History: earlier versions, Restore one, it comes back. | |
| 3 | Groups | Shift-Command-N, name it; drag an entry onto it; delete the group (to the recycle bin); Command-Z brings it back. | |
| 4 | Undo in text | While typing in a field, Command-Z undoes typing, not the database. | |
| 5 | Two apps | Keep the database open here, change it in KeePassXC and save there: within a few seconds the change appears here with a "Merged" banner; edit here and save: KeePassXC sees both. | |
| 6 | Two Macs or iCloud | With the file in iCloud Drive, edit on two devices (or in KeePassZero and KeePassXC on another Mac): after both save, both changes are in the file. (Roadmap "done when".) | |
| 7 | Lock saves | Edit, then Command-L right away: it saves, then locks. Same with closing the tab and Command-Q. | |
| 8 | File gone | Edit, move the file to the Trash in Finder, Command-L: it locks; put the file back, unlock: a banner offers the kept changes; Merge Them In; they are in the file. | |
| 9 | New database | Option-Command-N, name and password, save next to your other files: it opens unlocked; KeePassXC opens it with that password. | |
| 10 | Settings | Database > Database Settings: rename the database, turn the recycle bin off and on, save; KeePassXC shows the new name. | |
| 11 | Change master key | Database > Change Master Key, new password, lock, unlock with the new one; the old one fails. | |
| 12 | KDBX 3.1 | Open an old 3.1 file copy and edit: the banner asks to save in the newer format. | |
| 13 | Sandbox, other places | Save a database on an external drive and in a folder synced by another app (Dropbox, OneDrive): saves work, no "(conflicted copy)" appears. | |
| 14 | Daily use | Use it as your daily KeePass app for a while with backups on. (Roadmap "done when".) | |
