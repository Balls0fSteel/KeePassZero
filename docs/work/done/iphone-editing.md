# iPhone editing and recovery

The [device checklist](../../IPHONE-MANUAL-TESTS.md) is the acceptance test
for this internal beta. Start with a synthetic local file, then OneDrive.

## Scope and safeguards

- [x] Reuse the shared form and Rust commands for existing KDBX files.
  New entries stay drafts until saved or kept for recovery. Cancel creates
  no empty entry. An editor refuses to overwrite a changed or removed entry.
- [x] Save through the coordinated writer. Compare the original with its
  opening identity, merge a compatible external change, verify the encrypted
  replacement and back up the original before replacing. Require approval
  for a KDBX 3.1 upgrade. Surface failures in the list and entry detail.
- [x] Rotate ordinary backups separately from unsaved changes. Recover
  ciphertext from the home screen even without the original. Export via
  exclusive creation in a user-selected folder. Remove pending recovery
  copies only after a successful merge and save.
- [x] Cover the vault while a background task saves or locks. A valid
  unfinished form goes only to encrypted recovery. Invalid or stale forms
  require device authentication to correct after a refused lock. If the
  draft was applied but the encrypted checkpoint failed, retry the checkpoint
  without sending the unfinished draft to the original. No guarantee of
  persistence if iOS terminates the process before either write completes.
- [x] Use the existing app record and extension identifier. The phone
  profiles did not grant the requested app group. The iOS app now publishes
  extension file references, display names, identifiers and expiry settings
  in a device-only, when-unlocked shared Keychain item. The provider reads
  this into memory per request. The Mac app keeps its existing app group.
  The phone index contains no credentials, vault data or backups.

## Evidence

- [x] 16 hosted tests and two UI tests passed on an iPhone 17 simulator
  running iOS 27.2. The opt-in picker flow selects a disposable file, edits
  a title, saves, locks, reopens and checks the backup list. Follow the
  [simulator preparation](iphone-preview.md) and reset the test app and
  fixture before repeating the edit.
- [x] Hosted tests include failed verification and backup, missing or damaged
  originals, external replacement, backup rotation, Quick Unlock across a
  save, invalid and stale drafts, encrypted draft recovery, exclusive export,
  the Keychain index and a blocked switch to another database.
- [x] All 336 shared Swift package tests passed on Mac.
- [x] Checked the app and provider distribution signatures against their
  embedded profiles, the shared Keychain group, AutoFill, internal-only
  marking, versions, absence of debug entitlement, test files and private
  home paths. Apple validated the signed package.
- [x] Added the iOS platform draft with manual release on the existing app.
  Uploaded 0.1 (5) for internal testing with device test notes. Reused the
  previous builds' encryption answer for unchanged encryption. Confirmed
  valid processing, internal group assignment and active testing. No new
  invitations, public submission or storefront changes. Build 5 supersedes
  build 4 to restart the inactivity timer after authenticating to fix a draft
  that prevented a lock. Navigation resets when the library is covered.
- [ ] Physical iPhone acceptance, including real cloud providers, biometric
  prompts, device memory pressure, interrupted writes and AutoFill into apps.
