# 1.0 Beta 2 publication

A GitHub prerelease with the source, the portable Windows files and, new, both Android apps, and a
matching website. No store submission. Steps as for [Beta 1](beta-1.md).

- [x] Check every outgoing commit with `tools/privacy-check.sh`, the authors, dates and time zones.
- [x] The owner agreed to publish both Android apps with the preview app ID, and the website.
- [x] Rust, Android and Apple checks pass on the release commit, and the hosted ones except two (below).
- [x] Publish, compare the downloads, refresh the website.

## Results

- The annotated tag `v1.0.0-beta.2` points to `8c7e2a6`. The
  [packaging run](https://github.com/Balls0fSteel/KeePassZero/actions/runs/51181956507) made the Windows
  files; the Android packages were built and signed locally from the same commit. Compared all nine anonymous
  downloads byte for byte.
- Local: 620 Rust tests, nine slow fixtures, doctests, 355 Swift tests, the Mac archive check, the iPhone
  Release build, and the Android device tests on Android 14, 16 and 16 with 16 KB pages.
- Hosted: Linux, Windows, Android, interop, fuzzing and policy checks passed. **The two Mac jobs never started:** GitHub
  had no Mac machine free. The same checks passed locally on the same commit.
- Pages commit `e91d385` is live. Checked all six pages and their links.
- The website branch has no `tools` folder, so its commit hook stops. Link the main checkout's `tools` into that
  worktree for the commit and the push, and remove the link afterwards.
