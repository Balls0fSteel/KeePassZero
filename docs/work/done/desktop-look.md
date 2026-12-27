# Windows, Linux and terminal apps as good as the Mac app

**Goal.** The Windows app and the GTK app look as modern as the Mac app and offer the same
everyday features. The terminal app loses its dated look and its known gaps.

**Done when**

1. Windows main window: counts beside every place, details in rounded cards with tag chips, quiet
   scroll bars, selection without a heavy frame, menus that follow the theme, sharp text on every display.
2. Windows dialogs and form: generator with a length slider and a strength bar, grouped settings with
   switches, health grouped by problem, an entry form in groups.
3. Windows and GTK: choosing an entry's icon, how many backups to keep, searching protected fields when a setting
   says so, digits and symbols of a shown password in their own colours, a table layout of the entry list.
4. GTK: locking when minimized, reopening at start, time of day for expiry, a new entry from a code link, any
   number of minutes and seconds in the preferences.
5. Terminal: a calm palette that follows the terminal's colours, sorting, health and code lists, recent files, settings.
6. All tests pass on Windows, Linux and the Mac; pictures in light and dark; guides updated.

**Out of scope:** signing in with passkeys, Auto-Type, new network features, changes to saving, merging, locking
or clipboard clearing beyond the settings named above.

## Decisions

- Windows and Linux keep their own look (Windows 11 and GNOME), with the Mac's structure.
- Shared pieces live in `crates/ffi/src/desktop/looks.rs`: icon names, password colouring runs, the range for backups (1 to 100).
- Backups cannot be turned off on Windows and Linux.

## Checklist

- [x] Shared helpers
- [x] Windows: main window
- [x] Windows: dialogs, form, settings
- [x] Windows, second round: new database and master key, browser page, scroll bar, date box, contrast theme
- [x] GTK app
- [x] Terminal app
- [x] Review with fresh eyes, full tests, guides
- [x] After that review: closing groups and dragging onto a group, Windows and Linux

## Findings

- Windows 11's round corners did not show in the virtual machine, for the window or the menus. Check them on real hardware.
- The calendar of the date box stays light in dark mode, and Windows clips a digit while a part of the date is being typed.
- Not looked at: a screen reader, installed and paired browsers on the new browser page, x86-64 builds.
