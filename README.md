<img align="right" src="site/img/icon-128.png" width="100" alt="VaultBadger icon">

# VaultBadger

A free, native password manager for KeePass databases (KDBX) on Mac, iPhone, Android, Windows and Linux.

**Previously called KeePassZero.** Beta 7 introduces the VaultBadger name and badger icon.
Your existing `.kdbx` files work as they are.

## 1.0 beta downloads

[Android Beta 8](https://github.com/Balls0fSteel/VaultBadger/releases/tag/android-v1.0.0-beta.8)
fixes an Autofill crash on password-only screens. Update your existing edition in place.

**Windows users through Beta 6** need to install Beta 7 manually from
[Releases](https://github.com/Balls0fSteel/VaultBadger/releases). The old updater checks the former website address.

[Windows and Linux Beta 7](https://github.com/Balls0fSteel/VaultBadger/releases/tag/v1.0.0-beta.7) · [Test guide](docs/BETA.md) · [Report a problem](https://github.com/Balls0fSteel/VaultBadger/issues)

> **Test with disposable databases.** Keep an independent backup and check
> changes on both devices before trusting a sync provider. Never share real
> data in bug reports.

Windows has a setup program with updates and portable downloads, each for x64 and ARM64, and Android has two apps: one with cloud sign-in and one that
cannot use the internet at all. Linux is available to build
from source. Mac and iPhone builds remain invitation-only through TestFlight.

**Try desktop passkeys.** On Mac, Windows and Linux GTK you can [create a passkey
and sign in without a phone](docs/BETA.md#desktop-passkeys). You can also paste
a screenshot or choose a QR image to set up a one-time code.

The [Mac app](docs/MAC-GUIDE.md) includes editing, local recovery and AutoFill.
See the [Mac test checklist](docs/MANUAL-TESTS.md).

The [iPhone preview](docs/IPHONE-MANUAL-TESTS.md) edits KDBX files
through Files, including providers such as OneDrive. It also creates databases. Signing in
to OneDrive, Dropbox or Google Drive in the app itself comes later. It verifies saves, keeps
encrypted backups and offers recovery, Face ID Quick Unlock and AutoFill for
passwords and one-time codes. Use disposable files during device testing.

The [Windows desktop preview](docs/WINDOWS.md) edits KDBX entries with verified saves, encrypted backups and recovery.
It reconciles changes on unlock and monitors the open file and recognized conflict copies.
Use a synthetic copy while testing. The Windows target is opt-in.

The [Android preview](docs/ANDROID.md) opens and edits databases on the phone and, after you sign in there, in
OneDrive, Dropbox or Google Drive. It fills passwords and codes, keeps passkeys and scans the passkey QR
codes other devices show. **VaultBadger Offline** is the same app without any internet access.

The [Linux GTK 4 preview](docs/LINUX.md) makes and edits databases with verified saves,
encrypted backups and recovery. It has password health, import and export, browser
integration and YubiKeys. Both GTK and the terminal editor
[merge late changes and recognized Nextcloud and OneDrive conflict copies](docs/LINUX.md#automatic-merging-and-onedrive)
while open and on the next unlock. Local AppImages for ARM64 and x86-64 require
system GTK 4.10 or later. Start with disposable copies and follow the
[Linux test checklist](docs/LINUX-MANUAL-TESTS.md).

The [Linux terminal preview](docs/LINUX-TERMINAL.md) combines the CLI and
a keyboard editor in one static executable for each architecture. Use
`kpz-static tui` for interactive use or `kpz-static --help` for commands.

## How it works

- **Your file, your storage.** VaultBadger opens and saves standard `.kdbx` files (KDBX 3.1
  and 4.x). Keep them wherever you like and keep using other KeePass apps next to it.
- **Native.** A Rust core with a native interface per platform. On the Mac that means
  SwiftUI, window tabs with one database per tab, and Liquid Glass the way the system does it.
- **Easy to move in and out.** The Mac, iPhone, Android, Windows and Linux apps import CSV files from
  browsers and other password managers, Bitwarden JSON and 1Password 1PUX, export CSV, and list reused, weak and expired
  passwords. All of it happens on your device. The terminal tool `kpz` does it, too.
- **Free features.** Support for AutoFill, passkeys, hardware keys and browser integration
  varies by platform. There is no paid tier.

## Privacy and pricing

VaultBadger has no paywalls, accounts or telemetry. Keep your databases locally or use
your own storage provider. Cloud sign-in is optional. The installed Windows app can
check for updates if you allow it.

## Roadmap

The Mac app and the iPhone, Android, Windows and Linux previews share a Rust core. See
[docs/ROADMAP.md](docs/ROADMAP.md) for the milestones and
[docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) for how it fits together.

## Support

VaultBadger is free, and nothing in it is locked. Its development is paid for by donations:
[GitHub Sponsors](https://github.com/sponsors/Balls0fSteel) or [PayPal](https://www.paypal.com/ncp/payment/2UDQNM8TGRUA4). The current Apple betas have no in-app purchases.

## Licence

[PolyForm Noncommercial 1.0.0](LICENSE.md). The source is available and free to use, change
and share for noncommercial purposes. This is a source-available licence, not an OSI
open-source licence.

## Security

Please report vulnerabilities privately; see [SECURITY.md](SECURITY.md). The design and its
limits are described in [docs/SECURITY_DESIGN.md](docs/SECURITY_DESIGN.md).

## Not affiliated

VaultBadger is an independent project. It is not affiliated with or endorsed by KeePass,
KeePassX, KeePassXC, KeePassium or any other KeePass-compatible application. It shares their
file format, not their code.
