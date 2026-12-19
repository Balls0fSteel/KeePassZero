# User experience

The Mac app is designed first; iPhone and iPad reuse the same views where they fit. This is
the starting design, to be refined against real builds. Decision numbers refer to
[DECISIONS.md](DECISIONS.md).

## Principles

- **Familiar to KeePass users:** groups on the left, a sortable table of entries, details
  beside it, one database per tab.
- **A Mac app first:** standard menus, toolbars, shortcuts, drag and drop, Quick Look,
  undo, full keyboard access, VoiceOver. Nothing custom where the system has a control.
- **Calm:** no upsell, no nagging, no onboarding tour. Empty states say what to do next.
- **Keyboard-first:** every frequent action has a shortcut and is in the menu bar.
- **Safe by default:** secrets hidden until asked for, destructive actions undoable.

## Windows and tabs (D8)

- Each open database is a tab in the main window, using the system's window tabs. Tabs can
  be dragged out into their own window and merged back; the tab overview works.
- A tab's title is the database name, with a lock glyph when locked and a dot when it has
  unsaved changes.
- Opening a database that is already open selects its tab.
- A locked tab shows the unlock form in place of its content. Locking never closes a tab.
- With no database open the window shows the welcome view: Open, Create, and recent
  databases (the recent list can be turned off).
- Open tabs are restored on launch, locked, while the recent list is on (it keeps only
  bookmarks and names; turning the list off forgets the open tabs too).

## Main layout

Three columns in a split view:

1. **Sidebar:** the group tree; below it smart lists (All Entries, One-Time Codes, Passkeys,
   Expiring, Recycle Bin) and tags. Groups accept drops of entries and groups
   from the same unlocked tab. A drag expires on lock.
2. **Entry table:** columns Title, User Name, URL, Modified by default; Notes, Tags,
   Created, Expires, Group, Attachments on request. Sortable, reorderable, resizable,
   remembered per database. Multi-selection for move, tag and delete. A compact list style
   is an option for narrow windows.
3. **Detail:** the selected entry. Fields in rows with a copy button on hover; password
   concealed with a reveal toggle and a strength bar; one-time code with its countdown;
   passkey summary; URLs; notes; custom fields; attachments with Quick Look; tags; history.

Toolbar: sidebar toggle, New Entry, search field, Lock. Standard toolbar customisation.

## Unlock form

- Password field (focused), optional key file (the choice can be remembered per database as
  a bookmark, never the file's contents), hardware key picker when the database needs one.
- Touch ID button when quick unlock is on, offered automatically when the tab gets focus.
- Errors say what is known: "wrong password or key file" versus "this file is damaged"
  versus "this format is not supported".
- A slow KDF shows progress and stays cancellable where possible.

## Editing

- Edit in place in the detail column (Command-E or double-click), with Save and Cancel.
  Each saved edit adds a history item.
- New Entry opens the same editor with the generator one click away.
- Password generator: length, character classes, exclusions, word-based passphrases;
  Copy and Use Password remember settings for the active mode, including exclusions
  or a separator. Reopening the popover or standalone window draws a fresh candidate.
- The entry icon picker offers the database's existing custom PNG icons up to
  256 KiB and the standard icons. Choosing a standard icon clears the entry's custom
  selection and leaves the database icon available to other entries.
- Deleting moves to the recycle bin when the database has one; emptying the bin and
  deleting without a bin ask for confirmation.
- **Auto-save is on by default:** each committed edit is saved with the safe-save path
  (D11), two seconds after the last one. With auto-save off, Command-S saves. Locking,
  closing a tab and quitting always save first; changes the file cannot take are kept,
  encrypted, and offered at the next unlock ("Merge Them In" or "Discard").
- History view: list of earlier versions with a field-by-field comparison and Restore.
  Versions appear newest first. The selected version marks fields added, cleared,
  removed or changed since that edit. If either value is protected, both start hidden.
  Reveal shows only the historical value. Restore and Delete act on the selection.
- Undo and Redo (Command-Z, Shift-Command-Z) undo edits and moves in the database while no
  text field is being edited; in a text field they act on its text.
- Status: the close button's dot marks unsaved changes; the toolbar shows Saved, Save,
  Saving… or Not Saved; banners above the entry list report a merge from another app or
  device, a failed save (with what to do) and changes kept at an earlier lock.

## Search

- The toolbar field searches the current database as you type: title, user name, URL,
  notes, tags, custom field names and non-protected values. Protected values are searched
  only when a setting says so.
- A scope control switches to all unlocked databases.
- Field prefixes (`user:`, `url:`, `tag:`) and exclusion come after the basics work.

## Keyboard (starting set)

| Action | Shortcut |
|---|---|
| Copy password / user name / one-time code | Command-C / Command-B / Option-Command-C |
| Copy URL / open URL | Command-U / Shift-Command-U |
| Reveal or hide the password | Shift-Command-R |
| New entry / new group / new database | Command-N / Shift-Command-N / Option-Command-N |
| Open database (in a new tab) | Command-O or Command-T |
| Edit entry / delete entry | Command-E / Command-Delete |
| Search | Command-F |
| Save | Command-S |
| Lock this database / lock all | Command-L / Shift-Command-L |
| Find next / previous | Command-G / Shift-Command-G |
| Password generator | Option-Command-G |
| Quick Look an attachment | Space |

Command-C copies the password only when no text is selected; otherwise it copies the text. Revealed
passwords and other protected values cannot be selected as text, so they only reach the
clipboard through the copy commands and their clipboard rules.

## Liquid Glass (D9)

- Toolbar, sidebar, sheets, popovers, menus and alerts are the system's own and get the
  material for free. Do not restyle them.
- Custom glass only for elements that float over content: the "copied, clears in 30 s"
  notice, the one-time-code countdown chip. Group such elements in one glass container.
- Entry table, detail fields, editors and the unlock form sit on opaque, high-contrast
  surfaces. Passwords use a monospaced face that tells `0`/`O` and `1`/`l`/`I` apart.
- No decoration behind text that would lower contrast. Light and dark follow the system.
- With Reduce Transparency or Increase Contrast on, custom glass becomes a solid surface.
- Motion follows Reduce Motion.

## Settings

General (startup, recent list, auto-save, backups) . Security (auto-lock triggers and
times, clipboard clearing, quick unlock and its expiry, screen-capture block) . AutoFill .
Browsers (paired browsers, revoke) . Generator defaults . Advanced.

AutoFill (M6, Mac): the extension's sheet says what is asked ("Sign in to example.com",
"Save a passkey for example.com"), lists the recent databases (one goes straight to
unlock), offers Touch ID once by itself, then shows the site's passkeys and logins first;
search shows the rest. Arrow keys and Return pick, Escape cancels (also during a save).
Registration shows site, user name, database and a group picker; the site hears of the
passkey only after the file holds it. Every error says what to do next. Settings >
General > AutoFill: suggestions before unlock (opt-in), with what macOS is given.

Support (D26): a "Support" tab in Settings, present only in a build that has support products
(`KPZ_SUPPORT_PRODUCTS`). It says KeePassZero is free and nothing is locked, then lists the
tips and the support subscription through Apple's in-app purchase; they unlock nothing. It
is the only place: no prompt at launch, badge, reminder or thank-you elsewhere; pending and
cancelled purchases are silent. StoreKit is first touched when the pane is opened.

Database settings (per file): name, description, credentials, cipher and KDF with a
"test unlock time" button, recycle bin, history limits.

## Accessibility and language

- Every control has a VoiceOver label; the table and tree are navigable by keyboard alone.
- Text scales with the system setting; nothing is conveyed by colour only.
- Strings live in string catalogs from the first build. English first; other languages when
  someone can review them.

## iPhone and iPad (later)

The split view collapses to a stack on iPhone; tabs become a database switcher. iPad keeps
three columns and gains multiple windows. Face ID, the AutoFill extension and Files-app
integration carry over from the shared packages.

## Not in 1.0

Auto-Type, a menu-bar quick search, global hotkeys, favicon download, importers and
exporters, reports on weak and reused passwords. See [BACKLOG.md](BACKLOG.md).
