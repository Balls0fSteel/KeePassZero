# iPhone read-only preview

Goal and scope were to open existing KeePass files on an iPhone, support
biometric re-entry, and provide passwords and one-time codes to iOS.
[The device checklist](../../IPHONE-MANUAL-TESTS.md) covers installation and
the acceptance tests that need a real phone.

## Implementation

- [x] Separate iOS 26+ project and shared scheme, with app and credential
  provider targets. Uses the same Rust engine and three Swift packages
  as the Mac. No new dependencies, service accounts or network client.
- [x] Open a KDBX file in place from Files or another app. Keep an optional
  recent list with bookmarks. Use the existing coordinated reader on unlock.
  Browse groups, tags and smart lists, search, inspect entries and codes.
  Keep a single database open. Switching files closes the old session.
- [x] Lock on background, loss of protected data access or five minutes
  idle. Conceal inactive views and clear copies owned by the session on lock.
  Restore the previous position only after authentication.
- [x] Per-database Quick Unlock with the existing Secure Enclave store, current
  biometric enrollment and full-unlock expiry. An automatic prompt is consumed
  before authentication, so a failed prompt can return to password entry.
- [x] Share bookmarks and Quick Unlock with AutoFill via an app group and
  keychain group. Each request unlocks independently. The provider asks for
  user interaction and locks on completion, cancellation or backgrounding.
  Suggestions are opt-in. The iPhone provider does not publish passkeys.

## Verification

Run the full XCFramework build, then test the KeePassZero-iOS scheme on
a disposable, English-language iPhone simulator with parallel testing disabled.
The hosted tests use fixture files from the test bundle and isolated defaults.

- [x] App and extension built for the simulator and in unsigned arm64 Release
  for iPhone. Verified the packaged extension, usage descriptions and absence
  of test files in Release. The simulator registered the provider.
- [x] Hosted tests cover shared container configuration, file and key-file
  opening, wrong passwords, missing files, restoring a bookmark and position,
  unchanged file bytes, disabling recents, biometric fallback, AutoFill
  cancellation, password and code results, and relocking. Quick Unlock tests
  use an in-memory store with the real core. No simulated biometric result
  proves Secure Enclave access.
- [x] UI automation checks settings and the native document picker. Additional
  disposable simulator checks used both a bookmark and a direct selection
  from On My iPhone on iOS 27.2. They unlocked the fixture, opened the
  group sheet and an entry, sent the app to the background, verified the
  entry disappeared, authenticated again and locked the restored detail.
- [x] Shared Swift package tests on Mac passed, including a rerun of the
  platform suite after an interrupted test process.

To repeat the extended picker test, use a fresh, disposable iPhone simulator.
Copy `tests/fixtures/k40_aeskdf10_aes_pw.kdbx` to the root of On My iPhone
as `LibraryTest.kdbx`. Set `SWIFT_ACTIVE_COMPILATION_CONDITIONS='DEBUG KPZ_TEST_FILES'`
on the xcodebuild test command. The UI test uses the English Files labels
and the known test password. Use only a simulator containing test data.

Physical device acceptance remains open. In particular, check cross-process
bookmark access after a restart, keychain sharing, Face ID prompts, actual
filling into other apps, extension memory limits and provider behavior.
No iOS provisioning, distribution or cloud account changes were made.
