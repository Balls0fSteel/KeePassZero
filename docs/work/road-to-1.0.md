# Road to 1.0

**Goal:** a list of everything between today and a 1.0 the owner can ship.
The work is done in waves by worker agents, and the orchestrator reviews and merges
each one. Started 2026-12-18. The owner asked for Windows as a 1.0 platform. The Mac
mostly needs hand checks and the remaining milestones (M7 to M9).

**Done when:** every unchecked item below is checked or explicitly moved after 1.0
by the owner.

## Shared engine (both platforms)

- [x] M9 engine hardening: one memory budget for opening, key-file budgets, a group
  depth limit of 128 and iterative walks (wave 1). Model parse and serialize still
  recurse, bounded by that depth.
- [x] Indexed merge for large vaults: 40,000 entries in 0.57 s, down from 7.3 s. A
  300-case golden test pins the results to the old code (wave 3).
- [x] M7 `kpz-hwkey`: challenge-response protocol, software fake, unlock and save
  with a key, FFI callback interface (waves 1 and 2). Quick unlock is refused for
  such databases.
- [ ] M7: verify the challenge convention black-box against a
  KeePassXC YubiKey database (needs a real key: owner).
- [x] M8 `kpz-browser`: protocol state machine, FFI `BrowserConnection` over the
  vault with consent callbacks, `keepasszero-proxy` relay (waves 2 and 3).
- [ ] M8: check the 12 protocol guesses black-box against the real extension
  ([list](m8-browser.md)), `get-database-groups`, locked/unlocked signals.
- [x] Whole-app security review after M7 and M8 (wave 8, `docs/reviews/2026-12-19-whole-app.md`,
  R1-R12 fixed or documented); dependencies rechecked and `THIRD-PARTY-NOTICES.md` reconciled
  with each shipped artifact. The Windows hardware-key UI gets its own pass.

## Mac

- [x] Verify Release signing and validate the first internal Mac package
  with Apple. See the [TestFlight checklist](mac-release.md#first-mac-internal-beta).
- [ ] Owner hand checks M4, M5, M6; provider trials (OneDrive first, then Google Drive,
  Dropbox, two-device iCloud, Nextcloud); desktop KeePassXC fixtures.
- [x] M7 transport: USB HID over the OTP interface (D27), `com.apple.security.device.usb`, spike
  in [m7-hwkey](m7-hwkey.md); unlock, new database and change key with a key (wave 8). Real
  key, Input Monitoring prompt and App Store review: owner hand checks.
- [x] M8 on the Mac: manifest install through an open panel, proxy in the bundle,
  owner-only app-group socket, pairing, consent and revoke (wave 4). Browser hand
  checks open ([list](m8-browser.md)).
- [ ] M9: accessibility pass, large-database UI and memory, string catalogs, guide
  check, hosted CI, App Store metadata, TestFlight clean install and upgrade.

## Windows (preview to 1.0)

The preview opens, edits entries, saves safely and merges. It still lacks:

- [x] Group management, entry and group deletion (recycle bin), move entry (wave 1).
  Moving groups, emptying the bin and undo remain.
- [x] Attachments: view, add, save out, remove (wave 4). Replace in place remains.
- [x] Password generator and strength line in the editor (wave 4).
- [x] Entry history (list, compare without values, restore, delete), custom fields
  and tags (wave 5).
- [x] Create a new database; change master key; database settings (wave 7).
- [x] Settings: lock timeout, clipboard time, start-up behaviour ("At start", wave 8);
  settings moved to `%LOCALAPPDATA%` (D27).
- [x] Several databases open at once, as separate windows (wave 7).
- [x] Windows Hello quick unlock (D23, wave 7); real prompt is an owner hand check.
- [x] Hardware-key transport on Windows: HID feature reports, unlock, new database, change
  master key, keyed saves (wave 8). Keyed vaults cannot use edit snapshots yet (see PLAN).
- [ ] Browser support on Windows: native-messaging host registration (after M8 core).
- [x] Packaging: Store MSIX and portable exe with `SHA256SUMS` (D22, wave 7). Store
  account, identity values and submission: owner ([checklist](windows-release.md)).
- [ ] Hand checks on physical x64 and ARM64 hardware and live OneDrive conflicts
  ([checklist](../WINDOWS-MANUAL-TESTS.md)).

## Questions for the owner

Answered 2026-12-18: Windows is in 1.0 (D22); Store MSIX plus a portable exe with
`SHA256SUMS` on GitHub; Windows Hello (D23) and browser support on Windows are in
wave 7; several databases open as separate windows. Still open: is M8 required for
the Mac 1.0 before its browser hand checks pass?

## Waves

| Wave | Worker | Area | State |
|---|---|---|---|
| 1 | Sonnet | Windows groups and deletion | merged; 38 client and 544 workspace tests on Windows |
| 1 | Sonnet | Engine hardening (budget, iterative traversal) | merged; indexed merge still open |
| 1 | Sonnet | `kpz-hwkey` crate with fake transport | merged |
| 2 | Sonnet | M7 FFI: device callback, unlock and save with a key | merged; Mac transport and UI open |
| 2 | Sonnet | M8 `kpz-browser` protocol crate | merged; proxy, app wiring and black-box checks open |
| 3 | Sonnet | M8 app wiring: `BrowserApp` over the vault, FFI object, `keepasszero-proxy` | merged |
| 3 | Sonnet | Indexed merge for large vaults | merged |
| 4 | Sonnet | Windows generator, strength and attachments | merged; 51 client and 549 workspace tests on Windows |
| 4 | Sonnet | M8 Mac side: socket path, listener, settings, consent prompts, manifest install | merged; browser hand checks open |
| 5 | Sonnet | Windows history, custom fields, tags | merged; 66 client and 563 workspace tests on Windows |
| 5 | Sonnet | Security review (read-only), then Rust and Swift fixes | merged |
| 6 | Sonnet | Windows review fixes (Save as guard, atomic new entry) | merged; 69 client and 563 workspace tests on Windows |

## Security review of waves 1 to 4 (2026-12-18)

A read-only Sonnet review of the new browser, hardware-key, budget, merge and Windows
code. Fixed and merged (Rust: findings 2-4, 6, 8, 9, 12, 13; Swift: 1, 5, 10, 11); see
the CHANGELOG. Windows items, fixed in wave 6:

- [x] Attachment **Save as** can overwrite the open database, its key file or a backup
  (only the overwrite prompt guards it). Refuse those destinations by file ID; write the
  plaintext temp file owner-only and clean up stale `.kpz-attachment-*.tmp` files; move
  the write off the UI thread.
- [x] `commit_at` applies `AddEntry` then `EditEntry` in memory before staging; if the
  edit fails, an empty entry stays in the session. Undo or apply both atomically.
| 7 | Sonnet | Phase 1: database lifecycle; browser transport for Windows; packaging | merged; 111 client and 568 workspace tests on Windows |
| 7 | Sonnet | Phase 2: app settings, recent files, separate windows | merged; 130 client tests, one intermittent native-test failure (1 of 6 runs) open |
| 7 | Sonnet | Phase 3: Windows Hello (D23) | merged; 150 client tests; Hello unavailable in the VM |
| 7 | Sonnet | Phase 3: browser support in the Windows UI | merged; 171 client tests |
| 7 | Sonnet | Phase 4: security review of the new Windows code, then fixes | merged; 185 client tests 14 of 14 runs; wave 7 done |
| 8 | Sonnet | YubiKey OTP-HID protocol in Rust, KDF floor, vault key change | merged; constants checked against Yubico's ykcore (frame-CRC bug fixed in review) |
| 8 | Sonnet | Mac IOKit transport and spike; Mac hardware-key screens | merged; Swift 15/92/220 |
| 8 | Sonnet | Windows settings to LOCALAPPDATA, "At start"; notices and guides | merged |
| 8 | Sonnet | Whole-app security review, then Rust, Swift and Windows fixes | merged; 612 workspace, 210 client tests 4 of 4 runs |
| 8 | Sonnet | Windows hardware-key screens | merged; 243 client tests 4 of 4 runs |
