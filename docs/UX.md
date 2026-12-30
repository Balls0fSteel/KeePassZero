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

The Mac database window starts at 1080 × 640 points with a 400-point minimum
content height. The welcome and unlock forms scroll when space is short.
The detail column keeps at least 280 points. When the countdown no longer fits
beside a one-time code, it moves below the digits and copy button.

Three columns in a split view:

1. **Sidebar:** smart lists (All Entries, Favorites, One-Time Codes, Passkeys,
   Expiring, Recycle Bin), the group tree and tags. Groups accept drops of entries and groups
   from the same unlocked tab. A drag expires on lock.
   Each shows how many entries it holds. The first opening expands the groups (only the top
   level of a big tree). The `Favorite` tag is not among the tags: Favorites lists it.
2. **Entry list:** two lines an entry, its tile (D42), title and user name (else the
   website), with quiet marks for favorite, one-time code and passkey at the end. A menu
   beside the search field sorts it by title, user name or last change.
   **As a table** it has the columns Title, User Name, Website and Modified, sorted by a
   click on a header. The title keeps most of the room; in a narrow window Modified goes
   first, then Website.
3. **Detail:** the selected entry. A bar that stays in sight holds the group path, the
   favorite star, Edit and one More menu. Below it, in cards: user name, password,
   one-time code with a ring and its seconds, website, passkey; custom fields; notes, files
   and tags; then expiry, dates and earlier versions. What is empty is left out. Each value
   has its actions beside it: copy always, reveal for a hidden one, open for a website.
   An address without a scheme (`example.com`) opens with https; only http and https open.

View > List with Details on the Right (the default), Table with Details on the Right and
Table with Details Below switch every window (also in the toolbar's Database Options menu);
the divider position is remembered.

The toolbar holds the sidebar toggle, New Entry and Lock, and the save state only while a
change is unsaved, being saved or not saved. Search never goes into the toolbar, where it
can cross a column divider: it sits on top of the entry list, in the list's own column.
After unlocking a recent database, restore expanded folders, the group or smart list and
any still-visible entry; else the first entry is selected. The list has the keyboard, so
the arrows and Command-C work at once.

## Codes and passkeys in the entry editor

- **One-time code:** add, change or remove it. The key field takes a Base32 key or a whole
  `otpauth://` link and fills in the rest; kind, algorithm and period can be set by hand. The
  current code shows before saving, to compare it with the site. The key is concealed until
  revealed. iPhone and Android can also scan the QR code from here.
- Desktop apps read QR images from a file or an explicit paste. One authenticator setup link
  goes to the normal review step. A nearby-device passkey request offers to show only the QR
  for a phone, for up to 90 seconds. No QR opens a URL. Never store the picture or the request.
- A code the app cannot read is kept as it is until it is replaced or removed.
- **Passkey:** the site and account, and Remove. Its key is never shown, typed or changed here.
- A removal happens on Save, says what to do at the website first, and stays in the history.
  Windows has no such form: a button opens a list and asks before it removes.

## Unlock form

- App icon, name of the database, password field (focused, with an eye) and a wide Unlock
  button right below. The rest is quieter: Touch ID, then the optional key file (the choice can be
  remembered per database as a bookmark, never the file's contents) and the hardware key.
  A message has its place kept, so nothing moves when it comes. On the iPhone the form
  starts at the top and stays there when the keyboard comes.
- Touch ID button when quick unlock is on, offered automatically when the tab gets focus.
- Errors say what is known: "wrong password or key file" versus "this file is damaged"
  versus "this format is not supported".
- A slow KDF shows progress and stays cancellable where possible.

### Hardware key (M7, D27)

- A "Use a hardware key" toggle under the key file row: off by default, pre-set for a
  database remembered as using one (the slot only, never a response). On, it lists the
  attached YubiKeys (a picker when there are several, "No YubiKey found. Plug it in." when
  none; it follows plug and unplug) and a Slot 1 / Slot 2 choice (default 2, what KeePassXC
  setups use). Nothing touches the HID system until the toggle is turned on.
- While the key is asked the busy row says "Touch your key if it blinks." with Cancel. The
  same prompt with Cancel appears as a banner above the entries when a save asks the key,
  and in the New Database and Change Master Key sheets.
- Errors in words: no key found, not touched in time, no answer, not the right key (save
  after another key was plugged in), and access denied, which points at System Settings >
  Privacy & Security > Input Monitoring. A wrong password or key keeps the usual wrong-key
  message.
- Touch ID is not offered for these databases; the form and the menu say why (each save
  renews the KDF seed and the key's answer belongs to one seed).
- New Database: the same toggle; with it on, password and key file are optional, and
  creating with nothing typed asks "Protect the database with the hardware key alone?"
  (losing the key loses the database). Creating asks the key at the first save and the new
  tab asks it again to unlock.
- Change Master Key: a Hardware Key section. Without a key: turn it on to add one. With
  one: it is kept by default ("Use another key or slot" replaces it); turning the toggle
  off removes it, which needs a password or key file (the form says so and stays disabled).
  The key is asked during the change; the save then asks again.
- Database Settings and the weak-KDF warning (D27): Argon2 under 32 MiB or 2 passes, or
  AES-KDF under 100,000 rounds, shows an inline warning under the settings. Saving settings
  the user just made weak asks "Save with weak key derivation?" (Save Anyway); a database
  that already had weak settings and keeps them gets the warning but no question. Never
  refused. The New Database sheet has no KDF controls and uses the defaults, above the floor.

## Editing

- On the Mac, double-click, Return or Command-E opens a separate resizable editor.
  Keep the detail pane available for browsing. Reuse an existing window for the
  same entry in the same database. Each saved edit adds a history item.
- Keep window titles generic and never restore editors on launch. Ask about
  unsaved drafts on window or tab close, explicit lock and quit. Automatic
  security locks clear drafts without waiting for input.
- New Entry opens the same editor with the generator one click away.
- Password generator: length, character classes, exclusions, word-based passphrases;
  Copy and Use Password remember settings for the active mode, including exclusions
  or a separator. Reopening the popover or standalone window draws a fresh candidate.
- The entry icon picker offers the database's existing custom PNG icons up to
  256 KiB and the standard icons. Choosing a standard icon clears the entry's custom
  selection and leaves the database icon available to other entries.
- A one-time-code setup link opens a sheet over the unlocked database used last: entries
  that fit the link first, then the rest, New Entry on top, and a database picker when
  several are unlocked. While everything is locked, a banner says what waits and offers
  Cancel. Afterwards the entry is selected, because the site asks for its code next.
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
- Status: the close button's dot marks unsaved changes; the toolbar shows Save, Saving… or
  Not Saved, and nothing once all is saved; banners above the entry list report a merge from another app or
  device, a failed save (with what to do) and changes kept at an earlier lock.

## Search

- The search field searches the current database as you type: title, user name, URL,
  notes, tags, custom field names and non-protected values. Protected values are searched
  only when a setting says so.
- The first match is selected while typing. Return or Down goes to the list, Escape clears
  the field.
- A scope control switches to all unlocked databases.
- Field prefixes (`user:`, `url:`, `tag:`) and exclusion come after the basics work.

## Keyboard (starting set)

| Action | Shortcut |
|---|---|
| Copy password / user name / one-time code | Command-C / Command-B / Option-Command-C |
| Copy website / open website | Command-U / Shift-Command-U |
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

Help > Licence and Third-Party Notices opens a window with the licence and the notices of
the dependencies, read from the two files the app bundle carries. On the iPhone the same texts are under
Settings > Licences, laid out for a narrow screen.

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
search shows the rest. When the site accepts none of the database's passkeys for it, the
sheet says so and what to do. Arrow keys and Return pick, Escape cancels (also during a save).
Registration shows site, user name, database and a group picker; the site hears of the
passkey only after the file holds it. Every error says what to do next. Settings >
General > AutoFill: suggestions before unlock (opt-in), with what macOS is given.

Support (D26): a "Support" tab in Settings, present only in a build that has support products
(`KPZ_SUPPORT_PRODUCTS`). It says KeePassZero is free and nothing is locked, then lists the
tips and the support subscription through Apple's in-app purchase; they unlock nothing. It
is the only place: no prompt at launch, badge, reminder or thank-you elsewhere; pending and
cancelled purchases are silent. StoreKit is first touched when the pane is opened.

Database settings (per file): name, description, credentials, cipher and KDF,
recycle bin, history limits.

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

Auto-Type, a menu-bar quick search, global hotkeys, favicon download. See [BACKLOG.md](BACKLOG.md).
