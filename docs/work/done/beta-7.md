# VaultBadger 1.0 Beta 7

Release the renamed apps with the badger icon and preserve existing installations.

- [x] Verify the source tag, hosted packages and Android upgrades.
- [x] Distribute Mac and iPhone 1.0 (15) to the existing internal TestFlight group.
- [x] Publish Windows and Android on GitHub with source for all platforms.
- [x] Verify public downloads, the signed update list and the Pages deployment.

Windows users through Beta 6 need the new setup manually once. Keep the
two setup copies identical. Linux remains a source release.

## Verification

- [GitHub prerelease](https://github.com/Balls0fSteel/VaultBadger/releases/tag/v1.0.0-beta.7)
  published 2026-12-31 at 14:42 UTC from `89b1133`. Both source archives
  matched all 998 files and executable bits. All 13 public downloads matched
  the reviewed files and GitHub digests.
- All nine [CI jobs](https://github.com/Balls0fSteel/VaultBadger/actions/runs/52980365334),
  [site checks](https://github.com/Balls0fSteel/VaultBadger/actions/runs/52980365391)
  and [Windows packaging](https://github.com/Balls0fSteel/VaultBadger/actions/runs/52980495215)
  passed. Locally checked Rust, slow fixtures, updater, website, branding and notices.
- Apple validated both signed packages. VaultBadger Internal shows both
  platforms in beta testing with their upgrade notes. No external distribution.
  The 468 Swift package tests passed after a timing-sensitive hardware key test
  passed on rerun. The iPhone simulator passed 34 unit and six UI tests.
  Physical device upgrades remain to be checked.
- The two signed Android editions passed 129 unit tests and six emulator
  upgrades across Android 14 and 16, including 16 KB pages. Both kept AutoFill
  and reopened an unchanged synthetic vault on Android 16. The KeePassXC
  transfer and conflict checks passed.
- Hosted Windows setup passed per-user and machine-wide checks. Windows 11
  ARM64 and emulated x64 upgraded the actual Beta 6 installs in place.
  Checked shortcuts, settings, installed app and proxy hashes, the updater
  and clean removal. Both compatibility copies match the corresponding setup.
  Windows executables remain unsigned. Store test packages are excluded.
- Debian ARM64 built the tagged source and passed 61 GTK, 88 CLI and TUI,
  ten terminal checks and five browser passkey tests. CI covered KeePassXC.
- The [site](https://balls0fsteel.github.io/VaultBadger/download.html) at
  `1f6a78f` serves the verified pages, media and signed beta update list.
  Checked nine download links, eight project links and internal navigation.
