# KeePassZero

A free, native password manager for KeePass databases. Apple platforms first, others later.

> **Mac development build.** Opening, editing, local recovery and AutoFill are
> implemented. Signed acceptance and real provider trials are pending. Use
> [synthetic test copies](docs/MANUAL-TESTS.md) and see the
> [Mac recovery guide](docs/MAC-GUIDE.md) before testing.

The [iPhone preview](docs/IPHONE-MANUAL-TESTS.md) edits existing KDBX files
through Files, including providers such as OneDrive. It verifies saves, keeps
encrypted backups and offers recovery, Face ID Quick Unlock and AutoFill for
passwords and one-time codes. Use disposable files during device testing.

The [Windows desktop preview](docs/WINDOWS.md) edits KDBX entries with verified saves, encrypted backups and recovery.
It reconciles changes on unlock and monitors the open file and recognized conflict copies.
Use a synthetic copy while testing. The Windows target is opt-in.

The [Linux GTK 4 preview](docs/LINUX.md) edits existing databases with verified saves,
encrypted backups and recovery. Both GTK and the terminal editor
[merge late changes and recognized Nextcloud and OneDrive conflict copies](docs/LINUX.md#automatic-merging-and-onedrive)
while open and on the next unlock. Local AppImages for ARM64 and x86-64 require
system GTK 4.10 or later. Start with disposable copies and follow the
[Linux test checklist](docs/LINUX-MANUAL-TESTS.md).

The [Linux terminal preview](docs/LINUX-TERMINAL.md) combines the CLI and
a keyboard editor in one static executable for each architecture. Use
`kpz-static tui` for interactive use or `kpz-static --help` for commands.

## What it will be

- **Your file, your storage.** KeePassZero opens and saves standard `.kdbx` files (KDBX 3.1
  and 4.x). Keep them wherever you like and keep using other KeePass apps next to it.
- **Native.** A Rust core with a native interface per platform. On the Mac that means
  SwiftUI, window tabs with one database per tab, and Liquid Glass the way the system does it.
- **Complete, for everyone.** System AutoFill with passkeys, one-time codes, hardware keys
  and browser-extension support are part of the app, not of a paid tier.

## The "Zero" in the name

- Zero paywalls: every feature is in the one free app.
- Zero accounts: nothing to sign up for.
- Zero telemetry: the app does not report anything to anyone.
- Zero network use by default: 1.0 opens no connections at all.

## Roadmap

The Mac app and the iPhone, Windows and Linux previews share a Rust core. See
[docs/ROADMAP.md](docs/ROADMAP.md) for the milestones and
[docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) for how it fits together.

## Support

KeePassZero is free, and nothing in it is locked. Its development is paid for by donations:
[GitHub Sponsors](https://github.com/sponsors/Balls0fSteel) or [PayPal](https://www.paypal.com/ncp/payment/2UDQNM8TGRUA4). On the Mac and
iPhone, optional support purchases through the App Store do the same; they unlock nothing.

## Licence

[PolyForm Noncommercial 1.0.0](LICENSE.md). The source is available and free to use, change
and share for noncommercial purposes. This is a source-available licence, not an OSI
open-source licence.

## Security

Please report vulnerabilities privately; see [SECURITY.md](SECURITY.md). The design and its
limits are described in [docs/SECURITY_DESIGN.md](docs/SECURITY_DESIGN.md).

## Not affiliated

KeePassZero is an independent project. It is not affiliated with or endorsed by KeePass,
KeePassX, KeePassXC, KeePassium or any other KeePass-compatible application. It shares their
file format, not their code.
