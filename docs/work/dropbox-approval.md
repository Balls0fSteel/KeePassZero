# Dropbox production approval

Ready to paste when the app reaches 50 linked users. Why it matters: after the 50th, Dropbox must **approve** the app within
two weeks, or nobody new can connect until it does. Unlinking people does not help. Until approval 500 is the most.
An application sent before 50 waits, unless a compelling reason with evidence goes into **Request early review**.
Dropbox does not say what counts as one.
Read on 2026-12-22 in Dropbox's [developer guide](https://docs.dropboxapi.com/dropbox-api/docs/developer-resources/developer-guide)
and [branding guide](https://docs.dropboxapi.com/dropbox-api/docs/developer-resources/branding-guide). The whole form is
not documented, so it may ask more.

## Steps

- [ ] Now and then look at the number of linked users: [App Console](https://www.dropbox.com/developers/apps), the app, **Settings**.
- [ ] Any time: fill in the **Branding** tab with the texts and icons below. The name cannot be changed after approval.
- [ ] Check that **Permissions** has only the four rights below ticked.
- [ ] At 50 users, on the same day: **Settings → Apply for production**, paste the description, send it.
- [ ] A refusal comes with reasons. Fix them and send it again at once: the two weeks keep running.

## Branding tab

| Field | Value |
|---|---|
| Icons | [64 × 64](../../packaging/dropbox/icon-64.png) and [256 × 256](../../packaging/dropbox/icon-256.png) |
| App name | KeePassZero |
| Publisher | Duke Corp 1996 (the author named in `Cargo.toml`) |
| Website | <https://balls0fsteel.github.io/KeePassZero/> |
| Privacy policy | <https://balls0fsteel.github.io/KeePassZero/privacy.html> |

Description:

> A free password manager for KeePass databases. Sign in to open and save your encrypted .kdbx file in your own Dropbox.

## How the app uses the API

> KeePassZero is a free password manager for Android. It opens and saves databases in the KeePass format (.kdbx), which are
> encrypted files that belong to the user. People keep such a file in their Dropbox to use it on several devices.
>
> What the user does: they tap "Sign in to Dropbox" in the app and sign in on Dropbox's own page in their browser (OAuth 2
> with PKCE; the app contains no app secret and never sees the password). The app then lists the .kdbx files it finds and
> lets the user browse folders. The user picks a database, unlocks it with their master password on the phone, and saves
> changes back to the same file. They can also create a new database in a folder they choose.
>
> API calls: users/get_current_account to show which account is connected and to find a team's shared space;
> files/search_v2 and files/list_folder to find databases; files/get_metadata and files/download to open one; files/upload,
> or upload sessions for large files, to save; auth/token/revoke when the user signs out.
>
> Protecting the user's files: a save names the revision it replaces (update mode with strict_conflict), so it never
> overwrites a newer version. If the file changed on another device, the app downloads it, merges the changes and saves again.
> If they cannot be merged, it tells the user and leaves the file in Dropbox as it is.
> The app never deletes, moves, renames or shares files. It uploads only databases, and their contents are encrypted on
> the phone first.
>
> Data: the phone talks to Dropbox directly over HTTPS. There is no server of ours, no analytics and no advertising, and we
> receive no files or account details. The refresh token is encrypted with a key from the phone's Android Keystore. Signing
> out deletes it from the phone and, when the phone is online, revokes the access at Dropbox.

## Why these permissions

> account_info.read: show the connected account and find a team's shared space.
> files.metadata.read: list folders and find .kdbx files.
> files.content.read: open the database the user picks.
> files.content.write: save that database, or create a new one.
>
> Full Dropbox instead of an app folder: users already have their database somewhere in their Dropbox, often shared with other
> KeePass-compatible apps on other devices that expect it at that place. An app folder could not open it there.

## Rules to keep

- Neither the name nor the icon may contain or resemble Dropbox's. Name Dropbox only where the app connects to it, and never
  suggest a partnership.
- Dropbox's terms ask that users are told who is responsible for the privacy, security and integrity of the data
  the app handles. `site/privacy.html` says so; **publish that page** before applying.
