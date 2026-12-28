# Backlog

Open design items that a milestone must settle, and ideas for after 1.0. Finished items are
deleted; what mattered about them goes to CHANGELOG.md or DECISIONS.md.

## Open design items

### AutoFill extension memory limit on iPhone (M9)

Settled for the Mac in M6 (measured; password unlock refused above 128 MiB of Argon2
memory, Touch ID skips the KDF; see docs/work/m6-autofill.md). On iPhone the extension
gets about 120 MB in practice: measure on a device, pick the extension's budget and
whether new databases made on iPhone default below 64 MiB.

### Native-messaging manifest inside the sandbox (built in M8; hand check open)

Implemented as described below (see docs/work/m8-browser.md, hand checks). Still to confirm on a team-signed build:

Browsers read host manifests from per-browser folders in the user's Library. A sandboxed
app cannot write there without the user granting the folder. Prototype: ask once through
an open panel pointed at the folder, keep a bookmark. Also confirm the proxy binary inside
the app bundle can be launched by Chrome, Firefox and their relatives, and that it can
reach the socket in the app-group container.

### Hardware-key transport on the Mac (spike before M7)

USB HID versus smart-card (CCID) access, which entitlements each needs in the sandbox, and
which the App Store accepts. NFC and USB-C on iOS for later.

### Cloud storage through file providers (settle in M5, again for iPhone)

Most people keep the database in OneDrive, Dropbox, Google Drive or iCloud Drive and open it
on several devices. D1 rules out network code in the app, so we reach those services only
through the system: the provider's own app supplies a File Provider extension, and we open
the file with a security-scoped bookmark and coordinated reads and writes (ARCHITECTURE.md,
D11). That path is known to be uneven across providers: files that are not downloaded yet
or are evicted to save space, a stale local copy served while offline, conflict copies
instead of a coordinated replace, bookmarks that stop resolving after a provider update,
and the AutoFill extension (M6) needing the file when the provider's app has not run.

To settle: test the Mac, and later iPhone, against OneDrive, Dropbox and Google Drive as
well as iCloud Drive and Nextcloud (open, edit on two devices, offline, eviction, AutoFill access); show
plainly when the copy we read may be stale and when the last save reached the provider;
keep a local cached copy so the database opens offline; merge on external change (D11).
If a provider still cannot be made reliable, talking to its service directly would be
network use and needs a new decision against D1 (opt-in, off by default); do not add it
without one.

**Android and iPhone** now also reach OneDrive, Dropbox and Google Drive directly (D35-D37, D39). The item stays open for the Mac
and for other providers.

### Gap review of 2026-12-28 (read from the code, nothing run)

What people who switch would miss and no list had yet. Order is the suggested one.

- **Browser protocol:** `get-totp` is refused without a page `url`, and `generate-password` without an encrypted `message`, but the public protocol page
  shows both requests without them. Our tests add them themselves. Try the real extension first (M8), then fix; the `url` rule was a security choice.
- **Recycle bins:** a new database has none, and the first deletion makes one with a random ID. Two devices that both delete before they sync can then not merge.
  Make the bin with the database; later, merge two bins without bringing deleted entries back to life.
- **Android and Chrome:** Chrome ignores other autofill services until its own setting "Autofill using another service" is on. The app should detect that and link to it.
- **YubiKey:** the MIT crate `keepass` has a test database with a public software secret. It can check our challenge convention without a real key.
- **Browser and a locked database:** a request does not bring up the unlock window (Windows, Linux).
- **Windows:** a second start (a file opened in Explorer) runs a second program instead of using the first; no tray icon and no start with Windows; window size
  and place are forgotten; no setting against screen capture, which D12 promises; files cannot be dropped on the window; status messages are perhaps not read aloud.
- **All desktop apps:** only one entry can be chosen at a time, so nothing can be moved, deleted or tagged in bulk; nothing can be copied to another database.
- **Passkeys through the browser extension** (`passkeys-get`, `passkeys-register`) would bring them to Windows and Linux without a packaged app.
- **Mac:** no guide to turning AutoFill on in the app (the iPhone has a button); no unlock with Apple Watch, though SECURITY_DESIGN.md mentions it.
- **Android:** no password generator while filling a sign-up form. **Both phones:** attachments can only be saved out, not viewed.
- **Merging:** a revoked browser pairing in the other copy comes back; changed database settings can lose to the other copy without a word.
- **Languages:** the Windows, Linux and terminal apps have no mechanism for translations, against UX.md.
- **Release:** publish the Linux AppImage and static terminal builds; an outside security review (SECURITY_DESIGN.md asks for one before 1.0).

### Smaller items

- Favourites: which tag or convention other apps use (KDBX.md).
- App icon and artwork.
- Whether `kpz` ships to users or stays a test tool.
- User documentation: in the repo's wiki, a site, or in-app help only.
- Enable private vulnerability reporting on the GitHub repository before the first release.

## After 1.0

- **iPhone and iPad app** on the shared packages (first after 1.0).
- **New databases at a cloud service from the iPhone.** Android can do that; the iPhone makes them in Files.
- **Direct remote storage:** optional SFTP, WebDAV and Nextcloud after 1.0. Require a
  new D1 decision and design authentication, interrupted writes and conflict recovery first.
- **Linux GTK app, later:** a way to call off the wait for a touch during a save, quick unlock, choosing
  between several YubiKeys, signing in with passkeys.
- **Windows app, later:** dragging the borders between the three parts of the window, as on Linux and the Mac.
- **Merging a file that brings nothing** still clears the undo steps; on Android the Undo button stays on and is refused.
- **Merging one entry field by field in the engine.** Two devices that change different fields of one entry: the newer
  entry wins whole and the older one goes to its history, as in other KeePass apps. Windows, Linux, the terminal and `kpz` make their own change again on the
  newer file. A login the browser updated twice before a save can still take back a change made in between. On the Mac, iPhone and Android
  the older change goes to the history when the file changed after the app last read it. A version deleted from the history can come back the same way. A solution in the engine needs a rule that gives
  the same result on every device.
- **Deleting for good on two devices.** Windows and Linux keep an entry that was restored or changed elsewhere when the recycle bin is
  emptied here. On the Mac, iPhone and Android, and when conflict copies are merged, a deletion wins over an earlier change, as in other
  KeePass apps.
- **Counter-based one-time codes** (HOTP): the apps show the code, but none advances the counter afterwards.
- **Details of the look, later:** the preview of an entry beside the list in a wide terminal.
- **Limits that differ between apps:** attachments up to 32 MiB on Android and 16 MiB on Windows and Linux; the time until
  an idle lock starts at 10 minutes on the Mac and 5 elsewhere.
- **References in plain fields** (`{REF:...}` in a user name or address) show as stored on the Mac, iPhone and Android; Copy resolves them.
- **Terminal app, later:** hardware keys (its saves must then use `commit_or_keep`, as the GTK app does).
- **Android: an export while the app locks.** If it locks while the system's file window is open, that window may leave an empty
  file behind. It should be removed, or a message should say that nothing was exported.
- **Entry templates**, and a large-type view of a password for typing it elsewhere.
- **Auto-Type** and global hotkeys (needs Accessibility permission; check store rules).
- **Menu-bar quick search.**
- **More importers:** KeePass 1.x (KDB), KeePass XML, encrypted Bitwarden exports, passkeys and attached files in
  exports, choosing the columns of an unknown CSV by hand. CSV, Bitwarden JSON and 1Password 1PUX are built (D40).
- **Breach check** in the health report: needs the network, so a decision under D1 first.
- **Favicon download:** network, opt-in, decision under D1.
- **SSH agent** integration; **Secret Service / credential-helper** style integrations.
- **Sharing a single entry** safely.
- **Other platforms** on the same core include [Linux](work/done/linux-feasibility.md)
  and Android. [Windows](WINDOWS.md) reconciles copies on unlock and while open.
  Independent provider trials and localized naming patterns remain open.
- **Apple Watch and Vision** only if there is a clear use.
- **Android app, later:** hardware keys (USB and NFC), a
  tablet layout beyond two panes, attachments above 32 MB, checking an app's certificate for
  `androidapp://` entries.
- **Windows setup, later:** a code-signing certificate against the SmartScreen warning, winget, the setup in more languages.
- **Windows app, later:** signing in with passkeys (Windows 11's provider interface; needs a
  packaged app), an open dialog that follows a change of the display's scale.
