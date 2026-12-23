# 1.0 Beta 3 publication

A GitHub prerelease with the source, the portable Windows files and both Android apps, and TestFlight 1.0 (11) for Mac
and iPhone from the same commit. Steps as for [Beta 2](beta-2.md).

- [x] Check every outgoing commit with `tools/privacy-check.sh`, the authors, dates and time zones.
- [x] Rust, Android, Windows and Apple checks pass on the release commit.
- [x] TestFlight build 11 is in the internal group.
- [x] Publish and compare the downloads.
- [x] Refresh the website.

## Results

- The annotated tag `v1.0.0-beta.3` points to `62c9111`. The
  [packaging run](https://github.com/Balls0fSteel/KeePassZero/actions/runs/51310338387) on that commit made the Windows files;
  the Android packages were built and signed locally. They have the app IDs and the signing key of Beta 2. Compared all nine
  anonymous downloads byte for byte.
- TestFlight: Mac and iPhone 1.0 (11) passed the package checks and Apple's validation, and are in the internal group.
- Local: 624 Rust tests, nine slow fixtures, doctests, the tests of all three Swift packages, and all 218 Android device tests on
  Android 14, 16 and 16 with 16 KB pages. One AutoFill test on Android 16 failed under heavy load and passed when its set ran again.
- Windows: 272 client tests passed on a logged-in desktop on the feature commit `71bc5b6`. Only version numbers and documents
  changed after it.
- Hosted: Linux, Windows, Android, interop, fuzzing and policy checks passed. **The two Mac jobs never started**, as for Beta 2.
- Pages commit `9d021f9` is live. Checked all six pages and their links.
- Still open: the hand checks of the new editing on real devices.
