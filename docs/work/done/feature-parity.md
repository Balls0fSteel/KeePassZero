# Password health, import and export

**Goal:** close the gaps a person notices when they come from KeePassXC, KeePassium, Strongbox or
Keepass2Android, without network access (D1) and without looking at their source (D5). Started 2026-12-24.

**Done when:** each feature below works in the core and is reachable in the Mac, iPhone, Android and
Windows apps and in `kpz`, with tests, and the guides describe it.

- [x] Core and FFI: `Vault.health`, `ImportFile`, `Vault.importSummary`, `Vault.importEntries`,
  `Vault.exportCsv`, `EntryEdit.setPasswordChecked`.
- [x] `kpz report`, `kpz import`, `kpz export`.
- [x] Mac
- [x] iPhone, and new databases on the iPhone
- [x] Android
- [x] Windows
- [x] iPhone: move entries and groups, rename and delete groups, duplicate, earlier versions, empty the
  recycle bin, database settings, change the master key (Mac: **Move to…**, also by keyboard)
- [x] Favorites, Duplicate and the default user name in the four apps; sorting on both phones

## What the apps show (same words everywhere)

**Password Health** (a page of the open database):

- Sections, in this order, each only when it has entries: **Reused passwords** (entries that share a
  password stay together), **Weak passwords**, **Expired**, **Expires soon** (30 days), **Not checked**.
  An entry may be in several sections. Selecting one opens the entry.
- A weak password says why in a few words, from its first weakness (short, common, ...).
- Nothing found: "No problems found" and how many passwords were checked.
- An entry can be left out: **Don't check this password**, and taken back: **Check this password again**.
  This is an ordinary edit, saved in the file (`QualityCheck`), so other apps respect it.
- A line says that the check runs on this device and nothing is sent.

**Import** (from the menu of an open, writable database):

1. The user picks a file: `.csv`, `.json` or `.1pux`. The format is recognized from the content.
2. A summary before anything changes: how many entries; how many are already here and are skipped; with
   how many one-time codes; what does not come along (passkeys, files, old passwords), only when not zero.
   When every entry is already here, there is nothing to import and the button is off.
3. **Import** puts them in a new group, "Imported", at the top level, with the file's folders below. It is
   one undo step and is saved like any edit.
4. Afterwards a reminder: the exported file is not encrypted, so delete it.

Errors: not recognized ("Export as CSV, Bitwarden JSON or 1Password 1PUX"), encrypted (export again without a
password), damaged, too large, empty.

**Export as CSV**: first a warning that the file is **not encrypted** and that anyone who gets it can read all
passwords; that custom fields, attachments, passkeys and history are not in it. The default choice is Cancel.

## Decisions

- Formats: CSV recognized by its column names (browsers, Apple Passwords, Bitwarden, 1Password, LastPass,
  Dashlane, NordPass, Proton Pass, RoboForm, KeePass, KeePassXC), Bitwarden JSON, 1Password 1PUX.
- Nothing is dropped silently: an unknown column becomes a custom field, an unreadable one-time code stays
  as a protected field, and what cannot come along is counted.
- Passkeys in a Bitwarden export are counted, not imported: there is no real export to check against.
- Weak means below the "fair" rating. A password that refers to another entry is not checked twice.
