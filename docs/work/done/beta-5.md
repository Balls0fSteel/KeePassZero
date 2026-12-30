# 1.0 Beta 5

**Done.** The prerelease, the website with the update list and TestFlight have Beta 5. The hand checks below are still open.

A GitHub prerelease with the source, the Windows setup programs and portable files and both Android apps, and TestFlight 1.0 (13) for
Mac and iPhone from the same commit. Steps as for [Beta 4](beta-4.md). New: the setup programs, and the list that offers
the version to installed copies ([D46](../../DECISIONS.md)).

**Goal:** Windows users get the fix for copied passwords that were never cleared from the clipboard. All earlier betas have that fault.

## Done locally (2026-12-29)

The tests ran on `762c638`, the version commit. A review of the texts then changed only documents and the notices, which the packages contain,
so all packages were built again from `9bc2d97` and passed their checks again, `test-setup.ps1` included.

- [x] Every outgoing commit passes `tools/privacy-check.sh`; one identity, all times in UTC.
- [x] Rust: 797 tests and the nine slow fixtures, format and Clippy. Swift: 15, 97, 23 and 323. iPhone app tests on the simulator.
- [x] Windows 11 on ARM64: 1,183 tests on a logged-in desktop. `test-setup.ps1` for one user and for all, 51 checks each.
- [x] Windows packages for x64 and ARM64: hashes, private paths and security flags checked. Both finished setup programs were installed, opened a
  database and were removed again (x64 under emulation). A copied password was gone after a lock and after the time was up or the app was closed.
  A trial: the files to publish come from the hosted run.
- [x] Debian on ARM64: 61 desktop and 88 `kpz` and terminal tests; the static ARM64 package passed the interactive terminal test.
- [x] Android packages: signed with the key and IDs of Beta 4 and checked. 146 unit tests, lint. All five device suites (319 tests) on Android 14, 16 and
  16 with 16 KB pages. Beta 5 installed over Beta 4 and started, both apps.
- [x] Mac and iPhone 1.0 (13): signed, exported, all package checks passed. Not sent to Apple, so Apple's validation is still open.
- [x] The website builds and its tests pass. The notices in the packages are the current ones.

Not built: the AppImage and the x86-64 static package. Neither is part of the release. `cargo deny` is not installed here and the hosted run
checks it; the hosted Mac job compiles with an older SDK than the one used here.

The release files, notes and checksums are in the untracked `target/beta-5/`, the Apple packages in `target/tf13.noindex/`.

### Findings

- The first drafts of the notes were wrong in places (what the terminal app has, when the iPhone app crashed) and left out the Enpass imports,
  the Android filling faults and that the Linux app now locks when minimized. A review against the code found it.
- Two emulators still held the signed Beta 4 of the offline app from an upgrade test, so its test build could not be installed. Removed and run again.

## Hand checks (owner), open

- [ ] Fingerprint and face, YubiKey, Windows Hello, real cloud accounts on two devices, a real Windows 10 PC, screen readers by ear, sleep.
- [ ] The extension in Firefox and Chrome on Windows, and with a signed Mac app.

## Publishing

1. [x] Push `main` and wait for the hosted checks. All nine pass on `ecb9821`. The Rust job on the hosted Mac was cancelled twice, as no machine
   was free, and passed on the third start.
2. [x] Run the Windows packaging workflow on that commit: [run](https://github.com/Balls0fSteel/KeePassZero/actions/runs/52635589622). `test-setup.ps1` passed
   there for one user and for all, for the first time on a hosted machine. These files are the published ones. In the VM both setup programs were
   installed, copied passwords were cleared, and both were removed again.
3. [x] Tag `ecb9821` as `v1.0.0-beta.5` with a UTC date and make the prerelease. Published 2026-12-30 00:31 UTC. All eleven anonymous downloads
   are byte for byte the prepared files.
4. [x] Validate and upload 1.0 (13) for Mac and iPhone, add the testing notes and the internal group. Both are in internal beta testing.
5. [x] Refresh the website branch together with the signed `update.txt`: `1c59290` is live. The live list is byte for byte the signed one, and every GitHub link works.
6. [x] **Check for updates** against the live site, with the updater of an installed copy on Windows 11 (ARM64): a fresh Beta 5 is current. A copy built as
   version Beta 4 found Beta 5, downloaded it, installed it and started again as the published file.
7. [x] Update `PLAN.md` and move this file to `done/`.
