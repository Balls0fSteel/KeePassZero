# VaultBadger rename

Use VaultBadger in the apps and VaultBadger – KeePass & KDBX in store metadata.
Keep installed copies able to find their credentials, recovery data and updates.

- [x] Inventory names, stable interfaces and published links.
- [x] Rename the native targets, messages, packages and guides.
- [x] Integrate the badger artwork across all icon sizes and platforms.
- [x] Verify builds, tests, release links and upgrade compatibility.

## Scope

[Decision D52](../../DECISIONS.md#d52--vaultbadger) records what keeps its old
identifier. The [store metadata and artwork](../../../packaging/STORES.md)
include a transparent mascot and the commands to regenerate the icons.
A clean export of the index reproduced the artwork and the site byte for byte.
The name check rejected a stale name in each of its ten inputs.

## Verification

- Rust passed 820 workspace tests, all 9 slow fixtures, formatting, Clippy and
  doc tests. Changing the KDBX generator changed the merge baselines. Reversing
  just that field restored all 400 original fingerprints in both directions.
- Apple passed 468 Swift package tests and 40 iPhone Simulator tests. A test
  client ID exercised cancellation before sign-in. The universal Mac build and
  its AutoFill extension passed local checks. A browser registration pointing
  to the former Mac helper refreshed correctly. A simulator upgrade from
  build 13 to 14 kept the database and both bundle IDs.
- Both Android editions passed lint and package checks. The 129 unit and
  319 emulator tests passed. Each edition upgraded from the published Beta 6,
  kept AutoFill and reopened its saved synthetic database without changing
  the file. The Android, command-line and KeePassXC interoperability test passed.
  A screenshot exposed an ambiguous setup hint when both apps are installed.
  The provider instructions and actions now use the full edition name. Rebuilt
  both packages, repeated both upgrades and verified the corrected settings
  with both apps installed together.
- Windows passed 385 desktop tests per architecture, 10 updater tests and
  7 release tool tests. Setup, update and removal passed for per-user and
  machine-wide installs. Upgrades from the published x64 and ARM64 Beta 6
  installers preserved browser paths and backups. Verified package names,
  shortcut targets, icon resources and unsigned Store manifests.
- Linux passed 61 GTK and 88 command-line tests. Validated the launcher and
  checked the ARM64 AppImage contents and checksum.
- All 15 site tests passed. Checked navigation, images, download targets and
  narrow layouts. The separate Pages commit `4cb525b` retains the signed
  Windows list byte for byte. Existing downloads keep their original names.

## Existing build warnings

Xcode warns about an environment closure in `EntryCodeViews`, text concatenation
in `LibraryView` and actor isolation in `PhoneCloud`. Android lint recommends a
newer SDK and a window-size API in `EntryScreen`.

## Release boundary

Only local builds and commits were made. The public release remains
[Beta 6](beta-6.md). Use new build and release numbers when publishing.
Keep both Windows [setup filenames](../../WINDOWS.md#setup-program) in future
releases so installed updaters can still fetch the correct files.
