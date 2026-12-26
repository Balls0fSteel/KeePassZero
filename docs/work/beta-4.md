# 1.0 Beta 4

A GitHub prerelease with the source, the portable Windows files and both Android apps, and TestFlight 1.0 (12) for Mac
and iPhone from the same commit. Steps as for [Beta 3](done/beta-3.md).

**Prepared, not published.** Pushing, the tag, the prerelease, TestFlight and the website each need the owner's word.

## Done locally

- [ ] Every outgoing commit passes `tools/privacy-check.sh`; authors, dates and time zones checked.
- [ ] Rust, Swift, Android, Windows and Linux tests pass on the release commit.
- [ ] Dependency policy and notices checked.
- [ ] Android packages signed and checked; they install over Beta 3.
- [ ] Windows packages built on both architectures as a trial of the hosted packaging run.
- [ ] Mac and iPhone 1.0 (12) signed, exported and checked.
- [ ] Website builds with the new texts.

## Before publishing (owner)

- [ ] The new sections of the hand checks: [Mac](../MANUAL-TESTS.md), [iPhone](../IPHONE-MANUAL-TESTS.md),
  [Android](../ANDROID-MANUAL-TESTS.md), [Windows](../WINDOWS-MANUAL-TESTS.md), [Linux](../LINUX-MANUAL-TESTS.md).
- [ ] Windows on a real screen with high scaling, with a contrast theme, with Narrator and on Windows 10; Windows Hello.
- [ ] An import of a real export into a disposable database.

## Publishing

1. Push `main` and wait for the hosted checks. The two Mac jobs did not start for Beta 2 and 3.
2. Run the Windows packaging workflow on the release commit and compare its files with `SHA256SUMS`.
3. Tag the release commit `v1.0.0-beta.4` with a UTC date and make the prerelease with the nine files.
4. Validate and upload 1.0 (12) for Mac and iPhone, add the testing notes and the internal group.
5. Compare the anonymous downloads byte for byte, then refresh the website branch.
6. Record it in the changelog, take the published errors out of the known problems in `PLAN.md` and move this file to `done/`.
