# Mac daily use before M7

**Goal.** The owner can edit a KeePass database in OneDrive, lock it, reopen it in
KeePassXC and recover a previous version. Use synthetic data for shared tests. Keep
any personal trial and all signing details outside the repository.

See [manual tests](../MANUAL-TESTS.md) and [current signing status](mac-release.md).
The development provisioning result below applies to the earlier build.

## Local engineering

- [x] Rebuild the Mac XCFramework, run Rust and Swift suites, check the ad-hoc app
  embeds the extension. Add these Mac steps to CI.
- [x] Refuse incompatible bins, unknown extension conflicts and unsafe attachment
  remapping. Check the original file contents again after verification.
- [x] Simulate two saved offline copies in separate folders. Deliver one over the
  other, reopen both, verify convergence without repeated saves and restore a backup.
  Check competing edits to one entry and refusal of a different database root.
- [x] Check recovery with a missing item. Do not remove unprocessed copies.
- [x] Add next and previous search commands, including wraparound in sorted results.
- [ ] Verify CI, including dependency checks, after the first authorized push.
- [x] Development provisioning for both targets. Both embedded profiles are present.
  Verified signatures, sandbox, shared app and keychain groups, AutoFill entitlement,
  background launch and extension registration. Enabling the provider and filling
  credentials still require hands-on checks.
- [x] Add field comparisons in history, remember generator settings on Copy and Use,
  pick existing database icons and limit drag references to the original unlock.

## Provider trial

Start with two independent clients and copies of the synthetic KDBX 4 fixture
listed in the [manifest](../../tests/fixtures/MANIFEST.md). A shared host folder
bypasses the sync behavior under test. Use a fresh test folder per run.

1. Open an online-only file. Pin it, restart and unlock offline. After eviction,
   check the app and AutoFill both explain unavailability without replacing it.
2. Pause one client. Add different entries on each device, lock and reconnect.
   Verify both entries in both clients and KeePassXC. Reverse delivery order.
3. Edit the same entry on both devices. Repeat with an edit and a deletion. Check
   history, recycle bin and any conflict copies. Record how each version is recovered.
4. Interrupt a save, rename the file, restart the provider and check stale bookmarks.
   Confirm that the last local save and the remote upload are distinguished.
5. Restore the backup to a separate file. Verify history and attachments in KeePassXC.
   Repeat extension access after a restart without opening the main app first.

| Provider | Owner or environment | Result |
|---|---|---|
| OneDrive | Owner and second client | Pending. First requirement for personal use. |
| Google Drive | Owner | Pending |
| Dropbox | Owner | Pending |
| iCloud Drive | Two devices | Pending for M5 |
| Nextcloud | Ubuntu server and separate Mac client | Guests booted and stopped. Server and client software missing. |

For each run record build, OS, provider version, scenario, expected and actual
result, pass or fail, and recovery steps. No personal file paths or account data.

## Acceptance

- [ ] Owner runs [M4](m4-mac-read.md#hand-checks-for-the-owner) on a copy, including
  keyboard, VoiceOver, clipboard, sleep and screen lock. Check Command-G and
  Shift-Command-G scroll to the selected match.
- [ ] Owner runs [M5](m5-mac-edit.md#hand-checks-for-the-owner) and
  [M6](m6-autofill.md#hand-checks-for-the-owner) in a signed build. Check passkey
  sign-in in both directions. A tester with Touch ID checks both processes.
- [ ] After local recovery, OneDrive and daily sign-in pass, try a separate private
  copy with backups. Edit, lock immediately, reopen and inspect history. Only then
  move to normal use. Stop on lost data, failed recovery or failure to lock.
- [ ] Record personal acceptance separately from remaining device and provider
  results. Continue with [M7–M9](../ROADMAP.md#M7-hardware-keys) after daily use.
  TestFlight upload, submission and release each require owner authorization.
