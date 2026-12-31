# VaultBadger plan

[Roadmap](docs/ROADMAP.md) · [Decisions](docs/DECISIONS.md) · [Backlog](docs/BACKLOG.md) · [Architecture](docs/ARCHITECTURE.md)

## Now

Updated: 2026-12-31_145723_1798725443

**[VaultBadger](docs/work/done/vaultbadger.md)** is ready locally. Use **VaultBadger – KeePass & KDBX** in the [stores](packaging/STORES.md).
[Beta 6](docs/BETA.md) is live as KeePassZero. Keep current update URLs and ship both Windows setup filenames.
Apple testing is private and Linux builds are local. See [road to 1.0](docs/work/road-to-1.0.md).
The Windows Store still needs a developer account, identity and hand checks.

**Next checkpoint:** reliable Mac daily use with OneDrive. Use the
[manual checklist](docs/MANUAL-TESTS.md), [provider trials](docs/work/mac-daily-use.md)
and [release checklist](docs/work/mac-release.md). Before each release, recheck hosted CI, signed builds,
and the [privacy](docs/work/done/release-privacy.md) of all later changes, the tag and the packages.

1. TestFlight 1.0 (14) for Mac and iPhone is in beta testing in the private internal
   group. Check creating and using a passkey after reopening the database.
   Test the upgrade from Mac 0.1 (3) and iPhone 0.1 (5). Keep France out of initial distribution. See the [internal beta checklist](docs/work/mac-release.md#first-mac-internal-beta).
   Enable AutoFill, check that a site accepts a new passkey, and run the
   [Finder and window checks](docs/MANUAL-TESTS.md#first-session--local-copies-only) with synthetic copies.
2. Run the signed [M4](docs/work/m4-mac-read.md#hand-checks-for-the-owner),
   [M5](docs/work/m5-mac-edit.md#hand-checks-for-the-owner) and
   [M6](docs/work/m6-autofill.md#hand-checks-for-the-owner) checks with synthetic files.
   Test OneDrive first. A community tester handles Touch ID.
3. Check Google Drive, Dropbox, two-device iCloud and self-hosted Nextcloud.
   Complete desktop KeePassXC fixtures for KDBX 4 defaults, custom icons and passkeys.
4. After the personal trial, check M7 hardware keys and M8 browser integration. M9 uses TestFlight and the Mac App Store only (D21).

**Windows preview.** Both unsigned [native builds](docs/WINDOWS.md) passed shared-folder trials with the Mac OneDrive client.
Run the [Windows checklist](docs/WINDOWS-MANUAL-TESTS.md) on hardware, especially [locked and closed sessions](docs/WINDOWS-MANUAL-TESTS.md#locked-closed-and-conflict-copies)
with two independent clients and actual OneDrive-generated conflicts.

**Android preview.** The [app](docs/ANDROID.md) opens, edits, saves, fills logins and keeps
passkeys. OneDrive is built in (D35) and works with a real account. Dropbox (D36) is
registered and opens and saves there. Next: a change from two devices at once in it, a file someone
else shares, the [phone checks](docs/ANDROID-MANUAL-TESTS.md).
Google Drive (D37) works with a real account and is open to everyone; branding is unverified.
**Watch Dropbox:** at 50 linked users apply at once; approval must come within two weeks. [Icons and text](docs/work/dropbox-approval.md) are ready.
**VaultBadger Offline** (D38) is the same app without internet access. [State and gaps](docs/work/android.md).

**iPhone cloud storage** (D39) is built: OneDrive, Dropbox and Google Drive, also in AutoFill. Tested against simulated services only.
Next: [register the iPhone app](docs/IPHONE-MANUAL-TESTS.md#registering-the-iphone-app) with the three services, put the IDs in
`Local.xcconfig`, and run the checks there. Publish the website's changed privacy text before or with that build, and check
the App Store privacy answers.

**Beta 6 hand checks still open**

- run the new sections of the hand checks ([Mac](docs/MAC-GUIDE.md#move-from-another-app), [iPhone](docs/IPHONE-MANUAL-TESTS.md),
  [Android](docs/ANDROID-MANUAL-TESTS.md), [Windows](docs/WINDOWS-MANUAL-TESTS.md), [Linux](docs/LINUX-MANUAL-TESTS.md)), and import real exports;
- look at the Windows app on a real screen with high DPI, with Narrator and on Windows 10.

**New look of the Windows, Linux and terminal apps** is in Beta 5 ([record](docs/work/done/desktop-look.md)). It needs a look on two real displays.

**Browser, recycle bins and Windows** are in Beta 5: codes and passwords through the real extension (D47), two recycle bins become one (D48),
one Windows program with an icon beside the clock (D49), several entries at once on Windows. Open: the Mac app with the extension, and Chrome on a [phone](docs/ANDROID-MANUAL-TESTS.md).

**Everything untested was tested** on virtual machines ([record](docs/work/done/test-round-2026-12.md)); about 140 findings are repaired in Beta 5.
**Betas 1 to 4 for Windows never clear a copied password from the clipboard;** Beta 5 does. Left: [these items](docs/BACKLOG.md#from-the-test-round-of-december-2026)
and what needs real devices: fingerprint and face, YubiKey, real cloud accounts, a real Windows 10 PC, screen readers by ear, sleep.

**Windows setup and updates** (D46) offer Beta 6. [Renew the signed list](docs/WINDOWS.md#setup-program) with every release. Check on real hardware
([checks](docs/WINDOWS-MANUAL-TESTS.md#setup-program-and-updates-d46)), [steps for a release](docs/work/windows-release.md#github-release-checklist-owner).

The website and the store texts have no pictures of the apps yet; the stores need some before a submission.

**Questions for the owner:**

00. **Android passkeys:** ask for the fingerprint or master password whenever a site requires a verified user? Today the app always claims it.
0. **M8 for the Mac 1.0:** required before release, or can it follow? (Windows answers
   are D22 and D23.)
0b. **Before App Store submission:** confirm the App Store seller identity and support
   contact plan. Keep [GitHub Pages](docs/WEBSITE.md) separate from the app
   source. Decide whether to enable optional
   [support purchases](docs/work/support-purchase.md).
0c. **Android:** the final app ID (the betas keep the preview one) and whether to publish on Google Play,
   which needs a developer account. A verified publisher at
   Microsoft, without which work and school accounts cannot sign in to OneDrive.
1. **Common-password list:** about 700 written by hand. A larger one (for example SecLists, MIT) needs a download. Wanted?

## Milestones

| | Milestone | State |
|---|---|---|
| M0 | Foundation | done |
| M1 | Engine: read | built and fuzzed |
| M2 | Engine: write and merge | done |
| M3 | Core services and FFI | done |
| M4 | Mac app: read | built; owner's hand checks pending |
| M5 | Mac app: edit | built; owner's hand checks pending |
| M6 | AutoFill extension (passwords, one-time codes, passkeys) | built (Mac); owner's hand checks pending |
| M7 | Hardware keys | Mac, Windows and Linux built, real-key checks open |
| M8 | Browser support | built (Mac, Windows, Linux); hand checks with Chrome and Firefox open |
| M9 | 1.0 hardening and release | in progress, see [release checks](docs/work/mac-release.md) |

The [iPhone beta](docs/work/done/iphone-editing.md) is in internal TestFlight as 1.0 (14).
Run the [device checks](docs/IPHONE-MANUAL-TESTS.md) for saves, recovery, OneDrive, Face ID and AutoFill.
iPad and additional features remain in the [backlog](docs/BACKLOG.md#after-10).
The [Linux AppImage](docs/work/linux.md) and [static terminal](docs/work/static-terminal.md) passed the Nextcloud and
OneDrive trials. Check sleep, screen lock, separate OneDrive clients and x86-64 FUSE in the [checklist](docs/LINUX-MANUAL-TESTS.md).

## Open design items

In [docs/BACKLOG.md](docs/BACKLOG.md): the AutoFill extension's memory limit on iPhone, the provider tests for cloud storage,
installing the browser manifest from the sandbox (M8), the hardware-key transport on the Mac (M7).

## Known problems
- The Beta 6 preparation log uses an old path for the [archived checklist](docs/work/done/beta-6.md).
- [Existing build warnings](docs/work/done/vaultbadger.md#existing-build-warnings) on iPhone and Android remain open.
- **A file from another app that already holds control characters** may refuse to save.
- **A waiting master key change and a restart:** the old key is kept in memory only. If the app ends first and another device then
  writes the file with the old key, the two are not merged. The unsaved copy stays.
- **AES-KDF databases saved by Beta 1 or Apple 1.0 (8) and earlier** do not open in KeePassium. Fixed for the next builds.
- **Desktop passkey [creation](docs/work/done/desktop-passkey-registration.md) and [sign-in](docs/work/done/desktop-passkey-sign-in.md)** passed in Firefox on Linux GTK. Check the extension on a signed Mac build, Windows and Chromium browsers.
- **[Desktop QR images](docs/work/done/desktop-qr.md)** still need a [phone check](docs/IPHONE-MANUAL-TESTS.md#autofill-on-the-device) with a live browser prompt (D33).
- **Windows ARM64 saves.** Investigate intermittent save and checkpoint failures under load. The [desktop checks](docs/work/done/desktop-passkey-sign-in.md) record two cases.
- **Mac search:** the fix in 1.0 (10) needs a check with a large real database: unlock, then search.
- Signed development builds share the app ID of the TestFlight build, so macOS may open
  one instead. Delete them after use and keep release archives in folders ending in `.noindex`.
- Linux Clippy with the Windows UI enabled reports unused Win32-only helpers. Lint each native UI on its target.
- Open security items from the M2 and M3 reviews (details there): KDF cost of a hostile file confirmed in the extension (M6; the app
  asks since M4). Model parse and serialize still recurse, bounded by the 128-level group limit; a tree built by hand can still overflow on drop.
- Hardware keys: where the response enters the composite key is a belief until checked
  against a KeePassXC YubiKey database (docs/work/m7-hwkey.md).
- Browser: `crypto_box` 0.9 adds a second `cipher` generation. The extension was run in Edge, and on Linux in Firefox ESR and Chromium.
- Merging stops for unsupported attachment references, extensions that cannot be preserved and a few cases of
  recycle bins that contradict each other (D48). Keep both files for manual resolution. Equal
  modification times favor the merge destination (disk on Windows).
- The gzip encoder's internal window is not wiped after a save (`flate2` keeps it).
- A group deleted in another app comes back after a merge if that app does not record
  the group's contents as deleted (safe by design). KeePassXC and KeePass 2.x record them.
- On the Mac, iPhone and Android two devices that change different fields of one entry: the newer entry wins whole, the other is in its
  history ([backlog](docs/BACKLOG.md#after-10)).
- Two copies that change one entry in the same second produce two versions with one time after a merge.
- Conventions in [docs/KDBX.md](docs/KDBX.md) not yet checked in desktop apps: passkeys, extra URLs, browser-extension data, the favorites tag
  (before M5/M6/M8), and the hardware-key challenge-response (before M7). One-time codes and references are verified.
- A cancelled Argon2 run finishes in the background before its key copy is wiped (documented limit). A search in the core cannot be
  cancelled (a lock makes the vault refuse further reads).
- M6 gaps: no password saving from AutoFill on the Mac (no macOS API); the extension's
  bookmarks need one open of each database in a signed build; a passkey whose sheet
  closes mid-save stays in the file without the site knowing.
- M5 checks remain for sandboxed file replacement, backups and cloud providers. A writer that ignores file coordination
  can still change a file between the last check and replacement.
- Still plain in RAM: group names, tags, field names, snapshot strings, one-time codes on
  their way to Swift; UniFFI buffers and Swift copies are not wiped (SECURITY_DESIGN.md).

Ideas are in [docs/BACKLOG.md](docs/BACKLOG.md), with a [gap review](docs/BACKLOG.md#gap-review-of-2026-12-28-read-from-the-code-nothing-run).
