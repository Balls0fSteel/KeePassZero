# 1.0 Beta 1 publication

Release the reviewed source as a GitHub prerelease and publish a matching
website from the isolated Pages branch. No Store submission. See the
[beta guide](../BETA.md) for scope and known limitations.

- [x] Confirm destination and existing public refs. Review all 206 outgoing
  commits against the public pseudonym, including 495 paths and 1,839 blobs.
  The corpus is unchanged since the [fixture review](done/release-privacy.md).
  The remaining binary changes are artwork. Review the release commit separately.
- [x] Check the private reporting inbox and test the Rust workspace locally.
- [ ] Verify hosted checks, packaging revision, filenames, notice files,
  checksums, architectures and absence of local paths in the portable files.
- [ ] Publish the prerelease, verify assets, then refresh only the website
  branch and verify its live links. Keep Linux packages local pending the
  runtime reviews in D28 and D30.
