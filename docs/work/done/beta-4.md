# 1.0 Beta 4

A GitHub prerelease with the source, the portable Windows files and both Android apps, and TestFlight 1.0 (12) for Mac
and iPhone from the same commit. Steps as for [Beta 3](beta-3.md).

**Done.** The prerelease, the website and TestFlight have Beta 4. The hand checks below are still open and are listed in `PLAN.md`, too.

## Done locally (2026-12-26)

- [x] Every outgoing commit passes `tools/privacy-check.sh`; one identity, all times in UTC.
- [x] Rust: 737 tests and the nine slow fixtures, format and Clippy. Swift: 15, 93, 23 and 306. iPhone app tests on the simulator.
- [x] Android 14, 16 and 16 with 16 KB pages: 302 device tests each, 125 unit tests, lint.
- [x] Windows: 284 app tests on a logged-in desktop and all library tests. Debian: 47 desktop and 70 terminal tests, Clippy, the static ARM64 package.
- [x] Android packages: signed with the key and IDs of Beta 3 and checked. Beta 4 installed over Beta 3 and started.
- [x] Windows packages for x64 and ARM64, built in the VM: hashes and private paths checked; both apps opened the demo database. A trial:
  the published files come from the hosted run.
- [x] Mac and iPhone 1.0 (12): signed, exported, all package checks passed. Not sent to Apple, so Apple's validation is still open.
- [x] Notices name every crate the apps ship; the third-party packages are those of Beta 3. `cargo deny` is not installed here: the
  hosted run checks it.
- [x] The website builds and its tests pass.

Not built: the AppImage (the Linux VM lacks `mksquashfs`) and the x86-64 static package. Neither is part of the release.

The release files, notes and checksums are in the untracked `target/beta-4/`, the Apple packages in `target/tf12.noindex/`.
After the packages were built only tests and documents changed.

### Findings

- The unit tests of the Android app had not compiled since the redesign (one missing import), so the design pass had not run them.
- With web view 159 three AutoFill device tests failed: it no longer reports a placeholder as a hint, and it names the base address of a page
  without one. Filling itself works there. The tests now fit old and new web views.
- The first hosted run (`b27d82c`) failed in the interactive test of the terminal app, which had not been run here since the redesign. The
  app was right: the script expected old texts and could not read words with a style between them. It passes on Debian now.
- The hosted Mac job compiles with the older macOS 26 SDK, which refused three places in the Swift code (Beta 3 had the first of them too).
  Changed without a change in behaviour, so the Apple packages were not built again.
- Once it compiled, seven interface tests failed on the hosted Mac: all 306 start together and share the main thread, so on that slow machine
  waits ran out. A slowed macOS 26 VM showed the same for one of them; one after another all seven pass there. The hosted job now runs that package that way.
- One of the seven failed there for another reason: its four open browser questions each held one of the threads that tasks share, and that Mac has three
  cores. The app gives each connection its own thread; the tests do so now. Seen and fixed on a macOS 26 VM with three cores.
- A test of cancelling a YubiKey request could cancel before the key was asked, when another test held the lock.

## Hand checks (owner), open when it was published

- [ ] The new sections of the hand checks: [Mac](../../MANUAL-TESTS.md), [iPhone](../../IPHONE-MANUAL-TESTS.md),
  [Android](../../ANDROID-MANUAL-TESTS.md), [Windows](../../WINDOWS-MANUAL-TESTS.md), [Linux](../../LINUX-MANUAL-TESTS.md).
- [ ] Windows on a real screen with high scaling, with a contrast theme, with Narrator and on Windows 10; Windows Hello.
- [ ] An import of a real export into a disposable database.

## Publishing

1. [x] Push `main` and wait for the hosted checks. All nine pass on `fc0cbdc`, both Mac jobs included.
2. [x] Run the Windows packaging workflow on that commit: [run](https://github.com/Balls0fSteel/KeePassZero/actions/runs/52103702397).
   Same texts, version details, resources and security flags as the trial, and no private paths. The bytes differ because GitHub links with
   Microsoft's newer tools (14.52, as for Beta 3; the VM has 14.44). In the VM both apps started with the demo database and closed cleanly.
   These files and their checksums are now in the release folder.
3. [x] Tag `fc0cbdc` as `v1.0.0-beta.4` with a UTC date and make the prerelease with the nine files. Published 2026-12-27 16:01 UTC.
   All nine anonymous downloads are byte for byte the prepared files. The Android packages have the app IDs and the signing key of Beta 3.
4. [x] Validate and upload 1.0 (12) for Mac and iPhone, add the testing notes and the internal group. Both passed Apple's validation and are in
   internal beta testing. They come from `20c3485`; the later app changes (`3b01436`) do not alter behaviour, checked by a separate review.
5. [x] Refresh the website branch: `c59c250` is live. All pages match the reviewed text and every GitHub link works. The privacy page now also
   says that a later iPhone version will offer cloud storage; build 12 does not.
6. [x] Take the errors of the older betas out of the known problems in `PLAN.md` and move this file to `done/`.
