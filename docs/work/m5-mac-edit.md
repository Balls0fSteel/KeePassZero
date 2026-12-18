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

- [ ] A. Rust/FFI: undo/redo; history list, reveal, restore, delete; entry icon; group
      edit (notes, icon); database settings read and write; custom icons; duplicate
      entry; upgrade flags in `VaultInfo`; tests.
- [ ] B. KPZPlatform: safe save, backups, file presenter, new file, fault injection; tests.

Wave 2

- [ ] Entitlement read-write; session editing, save orchestration, merge on change,
      auto-save, save before lock and quit.
- [ ] Views: entry editor (fields, protect, tags, expiry, attachments, icon), generator
      popover and window, history, groups (add, rename, move, delete, drag and drop),
      database settings, change credentials, create database, undo menu, unsaved mark.
- [ ] Snapshots, VoiceOver labels, catalog strings.

Wave 3

- [ ] Codex security review of save, merge and undo; Gemini UI review; fixes.
- [ ] Docs: SECURITY_DESIGN (save as built), UX (editing, shortcuts), ARCHITECTURE,
      PLAN, CHANGELOG; owner hand checks below.

## Workers

| Part | Worker | State |
|---|---|---|

## Findings

## Hand checks for the owner

(Filled in when the app can edit.)
