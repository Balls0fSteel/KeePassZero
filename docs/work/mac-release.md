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
- [ ] Resolve the current signing failure. Both Debug and Release reported
  `errSecInternalComponent` signing the UI resource bundle. Confirm access
  to the development key locally, then repeat signed build and live AutoFill.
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

## Mac App Store only

- [ ] Freeze version and build number across both targets. Archive with production
  signing and validate in Xcode. Check identifiers, profiles, entitlements,
  supported architectures, app icon and embedded extension. No debug permissions.
- [ ] Prepare store description, support and privacy pages, actual data-use and
  encryption declarations, review instructions and synthetic-only screenshots.
  Verify artwork, window titles and metadata before upload.
- [ ] Obtain upload approval. TestFlight clean install and upgrade must both pass
  with AutoFill, permissions, backup recovery and existing databases.
- [ ] Obtain submission approval. Resolve review feedback, confirm the approved
  build matches the tested one and obtain explicit owner approval for release.
