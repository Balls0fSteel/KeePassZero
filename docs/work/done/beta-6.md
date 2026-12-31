# 1.0 Beta 6

**Goal.** Ship [desktop passkey creation](desktop-passkey-registration.md),
[sign-in](desktop-passkey-sign-in.md) and [QR images](desktop-qr.md) through
the beta channels. Keep Apple testing in the existing private group.

## Release

- [x] Review the outgoing commits, notices, identity, release notes, packages
  and annotated tag. The tag and both Apple archives use `687d742`.
- [x] Publish [v1.0.0-beta.6](https://github.com/Balls0fSteel/KeePassZero/releases/tag/v1.0.0-beta.6)
  as a prerelease on 2026-12-31 at 08:29 UTC. The public ZIP and tar archives both
  match all 988 files and executable bits in the tag. Each of the 11 anonymous
  downloads matches the prepared file and the digest from GitHub.
- [x] Distribute Mac and iPhone 1.0 (14) to the same private TestFlight group.
  Both passed package checks and Apple validation. App Store Connect confirms
  internal beta testing and the testing notes for each platform. No new testers.
- [x] Publish the [download page](https://balls0fsteel.github.io/KeePassZero/download.html)
  and signed Windows update list together on the independent website branch
  (`632d1df`). The live list is byte-identical and its signature verifies.
  All six pages and four static assets match the reviewed files. Checked
  the nine download links, eight GitHub links and site navigation.

## Checks

- [x] All nine [CI jobs](https://github.com/Balls0fSteel/KeePassZero/actions/runs/52924721112)
  and the [site checks](https://github.com/Balls0fSteel/KeePassZero/actions/runs/52924721235)
  passed. Locally, 825 Rust tests and nine slow fixtures, doctests, formatting,
  Clippy, dependency and notice checks and 12 website tests passed.
- [x] The [hosted Windows packages](https://github.com/Balls0fSteel/KeePassZero/actions/runs/52924720869)
  passed setup, update and removal tests for one user and all users. The
  [tag build](https://github.com/Balls0fSteel/KeePassZero/actions/runs/52928228655)
  passed both installation modes again. Checked the hosted artifact, the six public executables,
  their version and architecture, and bundled texts. The Store packages are outside this prerelease.
- [x] Windows 11 ARM64, native and emulated x64, passed 384 native tests,
  16 browser passkey tests and Clippy on each. Both hosted installers launched
  with a synthetic KDBX and uninstalled cleanly. The portable apps unlocked a
  test database and read a dotted image through the file picker. The desktop
  option opened Browser integration. The phone QR appeared only on request.
  The file stayed byte-identical.
- [x] On both architectures the installed Beta 5 updater initially reported
  current. After the site changed it found and verified Beta 6, installed
  it and relaunched the app. Both updated copies reported current. The installed
  app, proxy and notices matched the public downloads. The first attempt on
  ARM64 reported offline. A check from the guest and the full rerun succeeded.
- [x] Linux ARM64 and emulated x86-64 each passed 61 GTK, 88 CLI and terminal,
  and 16 browser passkey tests. CI covered the external KeePassXC CLI.
  Both AppImages passed the save, backup and reopen checks under FUSE and
  extract-and-run. The static tools passed the terminal and replica checks.
  The installed Mac `mksquashfs` packed the Debian staging directories.
  Linux ships as source under D28 and D30. Public binary distribution still
  needs the runtime and relinking review.
- [x] Apple packages passed 467 Swift tests. The iPhone simulator passed
  39 tests and skipped the optional cloud and screenshot checks.
- [x] Android code 6 kept the two application IDs and signing key. Checked the
  network permissions, notices, 16 KB alignment and three native architectures.
  Both editions upgraded in place from Beta 5, launched and coexisted on
  Android 14 (4 KB pages) and Android 16 (4 KB and 16 KB pages).
  Lint and 146 unit tests passed. Each of the three emulator profiles had
  317 passes across five suites. The two conditional cases cover a hardware
  fingerprint prompt and the separate database relay below. The upgrade
  harness used the APK's declared launcher activity after the package-only
  launch command could not resolve the intent.
- [x] Android, KeePassZero CLI and KeePassXC edited one synthetic database
  in turn. Lost-save recovery and a conflict merge preserved every entry,
  attachment and value, including one conflicting field in history.

## Follow-up

A Mac hardware-key test and an Android background-lock test timed out under
load. Both passed in their respective full suites on rerun. Three additional
immediate-lock trials passed. The x64 clipboard test passed on its own and in
the complete x64 suite after an initial failure.

See the [beta guide](../../BETA.md) for what to try. The signed Mac app and
the Windows app still need hands-on browser trials with the real extension.
Hardware authentication, cloud accounts, screen readers and physical devices
remain on the [manual checklists](../../../PLAN.md#now).
