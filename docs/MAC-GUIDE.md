# KeePassZero for Mac • testing and recovery

This is a development build. Start with a synthetic database and keep an
independent backup before trying a separate copy of personal data.

## Open, edit and lock

Use Command-O to select a KDBX file. Provide the password and any required key
file. Keep a safe copy of that key file separately. Use Command-F to find an
entry, Command-G and Shift-Command-G to move through matches, Command-C to copy
its password and Command-L to lock the tab. Shift-Command-L locks all tabs.

Settings → General controls auto-save and the number of previous versions kept.
The first edit of an older 3.1 file may request a format upgrade. Keep a copy
in its original format for older clients. A master-key change applies to new
saves. Existing backups still require the credentials in use when they were made.

## Sync through Finder

Open the file in your provider's Finder folder. For offline use, keep a local
download. Wait for the provider to report that it has finished syncing before
switching devices. A successful local save only confirms the local write.
When the provider reports a conflict, preserve all copies before editing again.

## Recover a version

1. Stop editing on other devices. Copy the current database and all conflict
   files to a separate safe folder. Leave the originals in place.
2. Open Settings → General → Saving → Recover a Backup. This works even if the
   original cannot be opened. Look for the date, size and short identifier.
   Copies saved during a failed lock are labelled **Unsaved changes**.
   Shared extension backups are marked **AutoFill**.
3. Choose **Save Copy…** and select an empty writable folder. This creates a
   separate encrypted KDBX file. If the destination already exists, use a different
   folder. Exporting leaves the stored backup and original untouched.
4. Open the exported copy with the credentials used at the time. Check entries,
   history, attachments and one-time codes in another compatible application.
   If a version is missing, check other backups and the provider's version history.
5. For changes kept at lock, reopen the original and choose **Merge Them In**
   when offered. Check the result before resuming synchronization. Keep independent
   copies until every device agrees. Never discard changes to dismiss an error.

A successful export checks the encrypted bytes. Only reopening can establish that
the credentials work and that the file contains the edits you intended. Local
backups live in app containers. Keep an independent copy before removing the app.

## AutoFill

A team-signed build is required. Run the app, enable KeePassZero in System
Settings → General → AutoFill & Passwords, then open the database once in the
app to grant access. Keep the file available locally. Pre-unlock suggestions are
optional and share site and account information with macOS. Turn them off in
Settings → General if you prefer to search after unlocking.

## Browser extensions (KeePassXC-Browser)

Needs a team-signed build (the proxy and the app meet in the app group's folder) and
is off until you turn it on in Settings → Browser. Then:

1. Unlock the database. Browsers talk to the database you used last (else the first
   unlocked one); a locked app refuses them.
2. In Settings → Browser, press Install… for your browser, choose the folder the open
   panel suggests (its `NativeMessagingHosts` folder, or the folder that contains it)
   and press Choose. KeePassZero writes one small file there that points at its helper
   program. It replaces the same file written by KeePassXC, so use one app per browser.
   Restart the browser.
3. In the KeePassXC-Browser extension press Connect. KeePassZero asks to pair: check the
   fingerprint, name the browser, press Pair.
4. Every fill, save and one-time code asks again: Allow Once or Deny. Nothing is allowed
   by default and there is no "always".
5. Revoke a browser in Settings → Browser (the database is then saved like after an edit).
