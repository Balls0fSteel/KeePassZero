# Design pass over all apps

**Goal:** every app looks and works like a careful product of its own platform, and all of them look like one family. Started 2026-12-26.
Screens of all apps with one demo database (`tools/demo-db.py`) were judged by two outside reviewers and by us. This file holds what
follows from it.

**Done when**

- the main window, unlock page, entry form and settings of each app stand up beside a good commercial password manager, in light and dark;
- finding an entry, copying its password, making one and editing one take no more steps than there;
- nothing is cut off, overlaps or jumps, also in the smallest window and with large text;
- all tests pass on every platform, and nothing about saving, locking or secrets has changed.

## The same in every app (D42)

- **Letter tile.** An entry without an icon of its own (no custom icon, `icon_id` absent or 0) shows a rounded square with the letter and colours of
  `entry_badge(title, dark)`; with an empty letter it shows the key icon in these colours. An entry with a standard icon shows that icon in the same tile and
  colours. A custom icon fills the tile. Corner radius about 22% of the side. The tile is decoration: screen readers skip it.
- **Entry row:** tile, title in a stronger weight, user name (else the address) below in a quieter colour; at the end quiet marks for favorite, one-time code,
  passkey. The marks never shorten the title to a few letters.
- **Order in the details:** user name, password, one-time code, website, own fields, notes, files, tags, expiry and dates, earlier versions. Empty ones are left out.
- **Each value has its actions beside it:** copy always, show for protected ones, open for a website. Everything else is Edit, favorite and one **More** menu.
- **One-time code:** in groups (`123 456`), with the time left as a ring or bar and seconds.
- **After a copy** a short message says what was copied and when it goes: "Password copied. Clears in 30 seconds."
- **Unlock page:** the app's icon, the database's name, a password field that has the focus, one wide **Unlock** button right below; key file and hardware key
  are quieter and below. The page does not jump when an error comes.
- **First start:** Open, New, and what the app is in one line. Nothing that cannot be used yet.
- **Colour:** teal from the app icon where the platform leaves the accent to the app (iPhone, Android, Windows): `#056673` on light, `#5CD6C8` on dark. The Mac and
  Linux keep the accent of the system.
- **Favorites** are a list, so the tag `Favorite` does not show again among the tags.

## Rules for the work

- Hard rules in `AGENTS.md` hold. The code for saving, merging, locking, clearing the clipboard and wiping secrets is not to be changed; if a screen needs
  it, call what is there. A hidden value is never written into a control, an accessibility name or a log. No new dependency. No code from GPL password managers.
- Every command that exists stays reachable, by mouse and by keyboard, and the shortcuts stay.
- Tests that check the old look are changed to check the new one. Tests about data stay as they are. New behaviour gets a test.
- The platform's guide in `docs/` is corrected where it describes what changed. `PLAN.md`, `CHANGELOG.md` and this file belong to the main agent.

## State

- [x] Core: `entry_badge`
- [x] Windows
- [x] Mac and iPhone
- [x] Linux and the terminal app
- [x] Android
- [x] Second outside review of the new screens

Finished 2026-12-26. The second review had no severe finding left; what it named and we left for later is in the [backlog](../../BACKLOG.md).
