# 1.0 Beta 1 publication

Release the reviewed source as a GitHub prerelease and publish a matching
website from the isolated Pages branch. No Store submission. See the
[beta guide](../../BETA.md) for scope and known limitations.

- [x] Confirm destination and existing public refs. Review all 206 outgoing
  commits against the public pseudonym, including 495 paths and 1,839 blobs.
  The corpus is unchanged since the [fixture review](release-privacy.md).
  The remaining binary changes are artwork. Review the release commit separately.
- [x] Check the private reporting inbox and test the Rust workspace locally.
- [x] Verify the hosted Windows package, packaging revision, filenames, notice files,
  checksums, architectures and absence of local paths in the portable files.
- [x] Publish the prerelease, verify assets, then refresh only the website
  branch and verify its live links. Keep Linux packages local pending the
  runtime reviews in D28 and D30.

## Results

- The annotated tag `v1.0.0-beta.1` points to `8e90c22`. Its
  [packaging run](https://github.com/Balls0fSteel/KeePassZero/actions/runs/50841948707)
  produced the x64 and ARM64 portable clients and proxies. Uploaded only those
  four binaries, both notices and SHA256SUMS. Checked the release digests
  and compared all seven anonymous downloads byte for byte.
- The independent Pages commit `ba63b13` passed deployment. Confirmed all
  six live pages, their links, the stylesheet and three images. All 12 site
  tests passed. The repository homepage links to the site.
- Local tests passed for 612 Rust cases, nine expensive fixtures, doctests
  and all 336 Swift tests. The hosted checks passed on Windows and Linux,
  including interop, fuzzing, dependency policy and the static terminal.
- From the tagged source, the ad-hoc universal Mac archive passed the local
  bundle checks and the unsigned iPhone Release build compiled. Plain Xcode
  builds retain object paths in debug maps, so main now checks the archive
  instead. Check hosted Mac results again before a stable release.
- Apple builds remain invitation-only. No App Store or Microsoft Store
  submission. See the [manual test guide](../../BETA.md) for the next checks.
