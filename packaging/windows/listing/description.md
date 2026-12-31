# Microsoft Store listing (draft)

Draft text for the Partner Center listing, for the owner to review and paste. Nothing here
is published. Keep the "Store version" paragraph whatever else changes: D25 says the
difference is stated plainly.

## Product name

VaultBadger – KeePass & KDBX

## Short description

A free password manager for KeePass databases. Your passwords stay in a file you own.

## Description

VaultBadger opens and edits KeePass databases (KDBX 3.1 and 4.x; it saves KDBX 4.1). The
database is a file you choose: on this PC, on a USB stick, or in a folder that OneDrive or
another service keeps in sync. VaultBadger itself never goes online.

- Find entries quickly, and copy user names and passwords; the clipboard is cleared after
  a set time.
- Add and edit entries, groups, tags, custom fields and attachments, with history.
- A password generator and a strength check.
- Safe saving: every save is checked before it replaces your file, a backup of the
  previous version is kept, and changes another app made in the meantime are merged
  rather than overwritten.
- Locks itself when you are away, when you minimise it, or when Windows locks.
- Windows Hello unlocks a database you opened recently with its password.
- Several databases, each in its own window.

## The Store version

The Store version keeps its settings, recent files, Windows Hello data, backups and
unsaved-change drafts inside the app. Uninstalling it removes them. Your databases stay
untouched wherever you keep them.

The Store version cannot work with the KeePassXC-Browser extension. If you want your
browser to fill in passwords from VaultBadger, use the portable download from GitHub
instead. You can use both versions; they keep their settings and Windows Hello separately,
and both can open the same database.

What the Store version gives you: updates arrive automatically, and Windows trusts it
without a SmartScreen warning.

## Notes for the submission (not listing text)

- Privacy policy: the app collects and sends nothing (D1). The policy page says exactly
  that.
- Screenshots: the demo database only, with nothing personal in title bars or dialogs.
- `runFullTrust` justification: a classic desktop app (Win32), packaged for the Store.
