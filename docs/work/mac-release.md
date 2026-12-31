# Mac 1.0 release checklist

Ship only after the [manual checklist](../MANUAL-TESTS.md), engineering checks
and owner sign-off are complete. Rerun against the exact release commit. Keep
signing metadata, account details and test logs outside Git.

## Engineering evidence

- [x] Local Rust format and Clippy, workspace tests including KeePassXC, release
  tests, all Swift packages and rebuilt universal Mac framework.
- [x] All eight fuzz targets completed 30-second smoke runs. Repeat for longer
  before release. Refresh the separate fuzz lockfile with core dependencies.
- [x] Dependency policy passed locally. RustSec reported unmaintained basic-toml
  (binding generation) and chrono (test oracle). Neither ships in the default
  library graph. Recheck upstream fixes before freezing the release.
- [x] Synthetic 10,000-entry round trip and search. One local release run took
  209 ms to save, 419 ms to verify, 198 ms to reopen and 3.2 ms for one search.
  This uses a deliberately cheap fixture KDF and excludes UI and provider time.
- [x] Icon assets and ad-hoc Release archive. Verify with
  `tools/check-mac-bundle.sh --local <app>`. Use `--team` on a universal
  development build to additionally check profiles and shared groups.
- [x] Development signing restored for the universal Release archive. The
  Mac app, AutoFill extension and browser helper passed signature checks.
  Live AutoFill still needs a tester.
- [ ] Run hosted CI after an authorized push and review every job.
- [ ] Review memory limits, deep nesting, stale copies of sensitive data, backup
  failure behavior, simultaneous edits and merge refusals. Repeat whole-app
  security review after M7 and M8. Verify private reporting works.
- [ ] Complete desktop compatibility fixtures, provider trials, accessibility,
  large-database UI and memory measurements and catalog review.
- [ ] Complete M7 hardware transport and key round trip, M8 sandboxed browser
  host installation, pairing, revocation, per-site consent and login saving.
- [ ] Reconcile notices and licence texts with the shipping dependency graph.
  Validate the [Mac guide](../MAC-GUIDE.md) against the shipping UI.

## First Mac internal beta

- [x] Create the macOS record and a private internal group with manual build
  selection. Use the existing distribution and installer identities and a
  separate Mac App Store profile for the app and AutoFill.
- [x] Archive 0.1 (2) from the source corresponding to `9f2033c` with Apple Distribution signing from
  the start. Use separate profile specifiers per target in a private
  configuration. Set `CURRENT_PROJECT_VERSION` for both targets. Export with
  `testFlightInternalTestingOnly` enabled and automatic version management
  off. Check `TFInternalTestingOnly` in the packaged app, both version
  numbers, nested signatures, sandbox and absence of debug permissions.
- [x] Validate the signed package with Apple. Keep the staging directory
  private but use `umask 022` when archiving and exporting. Owner-only
  profiles or signature resources in the payload cause validation error 90255.
- [x] Expand the exported installer with `pkgutil --expand-full` into
  a fresh private directory and run `tools/check-mac-bundle.sh --internal`
  on the extracted app. Build 1 passed initial validation but failed Apple
  processing with ITMS-90284. Both UI resource bundles had retained their
  development signatures. Check the signers against each embedded profile.
- [x] Apple processed build 2 as valid and internal only. Testing notes added.
- [x] Export compliance answered for build 2 with no distribution in France.
  Apple reports Ready for Beta Testing. Verified the internal group includes
  build 2 and no other builds.
- [x] Both approved testers invited. App Store Connect confirmed both invitations.
- [x] Mac 0.1 (3) passed package checks and Apple validation. App Store Connect
  confirmed internal-only beta testing in the same group alongside build 2.
  The Mac encryption implementation and export answer are unchanged.
- [x] Mac and iPhone 1.0 (6) from `e15ceb4` passed package checks and Apple
  validation and are in internal beta testing. Encryption is unchanged. Right after
  processing, Apple may answer "not found" for several minutes when a build
  joins the group. Repeat only that step.
- [x] Mac and iPhone 1.0 (7) from `a7658f7` passed the same checks and are in internal
  beta testing. It carries the passkey flag fix, which only a real registration confirms.
- [x] Mac and iPhone 1.0 (8) from `27cadb7` passed the same checks and are in internal
  beta testing. It fixes the one-time-code countdown.
- [x] Mac and iPhone 1.0 (9) from `a224348` passed the same checks and are in internal
  beta testing. It fixes the Mac search freeze.
- [x] Mac and iPhone 1.0 (10) from `bb59baf` passed the same checks and are in internal
  beta testing. It fixes the Mac crash while searching.
- [x] Mac and iPhone 1.0 (11) from `62c9111`, the Beta 3 commit, passed the same checks and are in internal
  beta testing. It brings changing and removing codes and passkeys. Encryption is unchanged.
- [x] Mac and iPhone 1.0 (12) from `20c3485`, the Beta 4 version commit, passed the same checks and are in internal
  beta testing. The encryption libraries are unchanged. See the [Beta 4 record](done/beta-4.md).
- [x] Mac and iPhone 1.0 (13) from `9bc2d97`, for Beta 5, passed the same checks and are in internal beta testing. The encryption
  libraries are unchanged. See the [Beta 5 record](done/beta-5.md).
- [x] Mac and iPhone 1.0 (14) from `687d742` passed package checks and Apple
  validation. Both are in internal beta testing with the existing group.
  The encryption implementation is unchanged. See the [Beta 6 record](done/beta-6.md).
- [ ] Install from TestFlight on macOS 26 or later. Run the
  [first session](../MANUAL-TESTS.md)
  with disposable databases. Test the upgrade from build 3 to 14, including
  Finder opening, separate entry editors and resizing.
- [ ] Use a new build number and a separate distribution export for any
  external testing or App Store submission. Obtain approval first.

## App Store name

- [ ] Apply the [name and subtitle](../../packaging/STORES.md) to the existing
  Mac and iPhone record. Check that the device and AutoFill names stay short.

## Mac App Store only

- [ ] Exclude France when configuring initial storefront availability.
  Revisit the encryption declaration before adding France.

- [ ] Search the iPhone archive for the system functions Apple wants declared, as `tools/check-mac-bundle.sh` does for the
  Mac app, and compare them with `apple/Config/PrivacyInfo.xcprivacy`.
- [ ] Freeze version and build number across both targets. Archive with production
  signing and validate in Xcode. Check identifiers, profiles, entitlements,
  supported architectures, app icon and embedded extension. No debug permissions.
- [ ] Rebuild the XCFramework and archive from the reviewed revision. Run the
  bundle check on the exported app, including the private path scan. Keep the
  archive, symbols and installer out of the source release.
- [x] Verify GitHub Pages links for marketing, support and privacy on the Mac
  draft and the marketing and privacy links on TestFlight.
- [ ] Review public seller identity and the support contact route before submission.
  Keep the Apple distributor anonymous on the project site.
- [ ] Prepare store description, actual data-use and
  encryption declarations, review instructions and synthetic-only screenshots.
  Verify artwork, window titles and metadata before upload.
- [ ] Obtain upload approval. TestFlight clean install and upgrade must both pass
  with AutoFill, permissions, backup recovery and existing databases.
- [ ] Obtain submission approval. Resolve review feedback, confirm the approved
  build matches the tested one and obtain explicit owner approval for release.
