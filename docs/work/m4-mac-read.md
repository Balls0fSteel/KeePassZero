# M4: Mac app, read

Goal: [ROADMAP.md M4](../ROADMAP.md#m4-mac-app-read). Xcode project, packages, sandbox,
`Local.xcconfig` scheme (D10); welcome view, open, unlock (password, key file), tabs (D8),
three-column layout, search, copy with clipboard rules, lock and auto-lock (D12),
settings; quick unlock with Touch ID (D13). Read-only: no saving from the app in M4.

Started 2026-12-17 as a SWAT push (orchestrator integrates and commits; workers in
worktrees, one writer per file).

## Done when (from the roadmap)

- [ ] A daily user of another KeePass app can open their databases read-only in tabs and
      do everything they do from the keyboard.
- [ ] Hand checks recorded: Touch ID, sleep and screen-lock locking (owner, with steps).
- [ ] VoiceOver reaches every control.
- Also: `xcodebuild` builds the app headless (ad-hoc signed); `swift test` passes in
  every package; view snapshots rendered headless and inspected.

## Decisions in this push

- **D20: quick-unlock secret** (written in DECISIONS.md). Owner 2026-12-17: wrap both. One blob holds the
  composite key, the transformed key and a fingerprint of the KDF (seed + parameters),
  encrypted to a Secure Enclave P-256 key bound to the current biometric set (ECIES,
  `.eciesEncryptionCofactorVariableIVX963SHA256AESGCM`), stored in the data-protection
  keychain, this device only. Open uses the transformed key when the file's fingerprint
  matches, else the composite key with a full KDF; the blob is refreshed after each full
  unlock. Expires 7 days after the last full unlock (setting), and is removed when the
  credentials change (M5) or the user turns quick unlock off.
- **Signing:** the tracked project builds ad-hoc signed with no team
  (`CODE_SIGN_IDENTITY = -`). `apple/Config/Local.xcconfig` (untracked, optional include)
  sets team and bundle prefix. Without a team, quick unlock reports itself unavailable
  (the keychain refuses: missing entitlement) instead of failing. The owner does not know
  Xcode signing: when the Touch ID hand check comes, give step-by-step instructions
  (Xcode > Settings > Accounts, pick the team in Local.xcconfig, build, check).
- **Defaults:** lock on sleep, screen lock, user switch and quit: on; idle lock 10
  minutes; clipboard cleared after 30 s; quick unlock off until turned on per database.
- **Project file:** hand-written `apple/KeePassZero.xcodeproj` using file-system
  synchronized groups (no file lists), so it stays small; no XcodeGen/Tuist (not
  installed, D17). Almost all code in packages `KPZPlatform`, `KPZUI` (ARCHITECTURE.md).

## Plan

Wave 0 (one Opus worker, then orchestrator review/commit): Xcode project + Config +
`App-macOS` shell (empty window, menus), entitlements (sandbox, user-selected read-only
files, bookmarks app-scope), packages `KPZPlatform` and `KPZUI` with the public API stubs
below, `xcodebuild` headless build script line in AGENTS.md/TESTING.md.

Wave 1 in parallel (disjoint files):

| Worker | Part | Files |
|---|---|---|
| Opus | Rust/FFI: quick-unlock material (export composite + transformed key + KDF fingerprint as `SecretBytes`; open from it), KDF outside the vault mutex (M3 open item), best-effort `mlock`, any FFI the UI needs (group filter, smart lists: one-time codes, expiring, recycle bin) | `crates/ffi`, `crates/core` (open/key paths), `crates/kdbx` if needed |
| Opus | `KPZPlatform`: bookmarks and coordinated reads, recent list, `QuickUnlockStore` (protocol, Secure Enclave impl, in-memory fake), lock triggers (sleep, screen lock, user switch, idle, quit), clipboard (concealed marker, transient, clear-if-still-ours), screen-capture block, settings | `apple/Packages/KPZPlatform` |
| Opus | `KPZUI` models: database session (vault on a background actor, cancel, lock), unlock, library (groups, smart lists, tags, search, sort), detail (fields, reveal, OTP countdown), copy actions; tests | `apple/Packages/KPZUI/Sources/KPZUI/Models`, tests |
| Sonnet | `KPZUI` views per UX.md: welcome, unlock form, split view, table, detail, settings; string catalog; headless snapshots (ImageRenderer to PNG) | `apple/Packages/KPZUI/Sources/KPZUI/Views` |

Wave 2: App-macOS wiring (window tabs per database, menus and shortcuts from UX.md,
settings scene, restore tabs locked), accessibility pass, reviews (Gemini: UI/a11y from
snapshots; Opus blind: platform security), fixes, docs.

## Checklist

- [x] Wave 0 skeleton builds headless (01c436b; app starts with `open -g` and quits)
- [x] FFI quick-unlock material, KDF outside lock, mlock (ac7055d)
- [x] KPZPlatform (43d4145)
- [x] KPZUI models (43d4145; quick unlock wired to the core)
- [x] KPZUI views + snapshots (1cdd76d)
- [x] App wiring, menus, tabs, settings (b3f8e7d)
- [x] Reviews and fixes (Gemini UI review: b3f8e7d; Codex security review, 15 findings: 6489f12; unusual KDF cost asked first: db36f6a, 4a91754)
- [x] Hand-check instructions for the owner (below)
- [x] D20, PLAN, CHANGELOG, ARCHITECTURE, SECURITY_DESIGN, UX, AGENTS
- [ ] Owner's hand checks (table below); then mark M4 done and move this file to done/

## Findings

- Usage at the start: Claude weekly 66%, Codex 75% used (resets 2026-12-21).
- Wave 2 running from 43d4145: app wiring (Opus: tabs, menus, locking, screen capture,
  settings, accessibility), Codex security review of KPZPlatform + models, Gemini UI
  review of snapshots.
- Wave 1 (done) ran from 01c436b: Rust/FFI (Opus), KPZPlatform (Opus), KPZUI models (Opus),
  KPZUI views (Sonnet). Models use a `QuickUnlockClient` protocol until the FFI lands.
- `ImageRenderer` cannot draw List/Table/NavigationSplitView; the snapshot helper has a
  `.hostingView` mode (off-screen NSHostingView, `cacheDisplay`).
- Package tests do not run through `xcodebuild test` on the app scheme; `swift test` per
  package.
- Xcode 27.3, macOS SDK 27.3, Swift 6.4.4; one signing identity in the keychain (not used
  by default). No xcodegen, tuist or xcbeautify.
- Idle time: `CGEventSource.secondsSinceLastEventType` with `.null` measures time since a
  null event, not user input; the store uses `CGEventType(rawValue: ~0)` (any input).
- Universal Clipboard: `NSPasteboard.prepareForNewContents(with: .currentHostOnly)`.
- Without a team the keychain answers a read with "not found" but a delete of a missing
  item with -34018 (missing entitlement); the store probes with a delete.
- This Mac has no Touch ID sensor paired: Touch ID can only be checked by the owner with
  a Touch ID keyboard and a team in `Local.xcconfig`.

## Hand checks for the owner

The app in M4 can only read: the sandbox gives it read-only access to the files you pick,
so trying it with your real databases cannot change them. For a first try, the test
databases in `tests/fixtures/` work too: `k40_aeskdf10_aes_pw.kdbx` (password `demopass`)
and `gen_k41_chacha20_argon2id_pw_otp_refs.kdbx` (password `fixturepass`, one-time codes).

**Build and start the app** (Terminal, in the repository folder):

1. `tools/build-xcframework.sh --mac-only` (about a minute).
2. `xcodebuild -project apple/KeePassZero.xcodeproj -scheme KeePassZero -configuration
   Debug -derivedDataPath build/m4 build`
3. `open build/m4/Build/Products/Debug/KeePassZero.app`

Or open `apple/KeePassZero.xcodeproj` in Xcode and press Command-R.

**Signing, only needed for Touch ID.** Apple lets an app use the Secure Enclave (the chip
behind Touch ID) only when the app is signed by a developer team. The build above is
signed "ad hoc": it runs on this Mac but has no team, so Touch ID stays off and says why.
To give it your team, once:

1. Open Xcode > Settings > Accounts, press +, choose Apple ID and sign in. A free Apple
   account is enough for apps on your own Mac. Your name appears with a team under it
   ("Personal Team" for a free account).
2. Find the team ID: ten letters and digits. Xcode shows it when you select the team in
   that list (or developer.apple.com > Account > Membership for a paid account).
3. In `apple/Config/`, copy `Local.xcconfig.example` to `Local.xcconfig` (that file is
   ignored by Git, so your team ID never enters the repository). Fill in:
   `DEVELOPMENT_TEAM = <your team ID>`, `BUNDLE_ID_PREFIX = com.<your name>.keepasszero`,
   and remove the `//` in front of the two `CODE_SIGN_...` lines.
4. Build again (step 2 above, adding `-allowProvisioningUpdates`, or Command-R in Xcode).
   Xcode makes the certificate and profile for your Mac by itself.
5. Touch ID needs a Mac with a Touch ID sensor or a Magic Keyboard with Touch ID.

Done 2026-12-18 for the owner: a team-signed development build (wildcard team profile,
keychain access group present, starts) in the ignored `build/m4-signed/` folder. Notes:
the signing certificate must sit in an unlocked keychain the build can see (a locked
build keychain makes `codesign` prompt); `KPZ_ENTITLEMENTS` in `Local.xcconfig` switches
to `KeePassZero-Signed.entitlements`; without an Xcode account sign-in, `xcodebuild`
needs `-allowProvisioningUpdates` with an App Store Connect API key.

**Checks** (write the date, macOS version and result next to each):

| # | Check | Steps | Result |
|---|---|---|---|
| 1 | Tabs | Open two databases with Command-O: two tabs, titled with the file name, a lock symbol while locked. Open the first again: its tab is selected, no new tab. Command-W closes a tab; after the last one the welcome window returns. | |
| 2 | Restore | With two tabs open, quit (Command-Q) and start again: both come back locked. Settings > General > "Remember recently opened databases" off, quit, start: none come back. | |
| 3 | Keyboard | Unlock, select an entry. Command-C then paste elsewhere: the password. Select text in the notes, Command-C: that text. Command-B user name, Command-U URL, Option-Command-C one-time code, Shift-Command-U opens the URL, Shift-Command-R reveals, Command-F search, Command-L lock, Shift-Command-L lock all. Command-V still pastes into the password field. | |
| 4 | Clipboard | Copy a password: the notice says it clears in 30 s; after 30 s the clipboard is empty. Copy, then copy something else yourself: it is not cleared. Copy and quit: empty. A nearby iPhone does not get it (Universal Clipboard); a clipboard manager does not keep it. | |
| 5 | Sleep | Unlock, Apple menu > Sleep, wake: locked. | |
| 6 | Screen lock | Unlock, Control-Command-Q, log back in: locked. Same with the screen saver starting. | |
| 7 | User switch | Unlock, switch to another user from the menu bar, come back: locked. | |
| 8 | Idle | Settings: lock after 1 minute. Leave the Mac alone for about 75 s: locked. | |
| 9 | Screen capture | Settings > Security > "Hide windows from screenshots": Shift-Command-5 shows the window blank. | |
| 10 | Touch ID, ad hoc | Without a team: File > "Use Touch ID for This Database" is off and says why. | |
| 11 | Touch ID, signed | With a team: turn it on, lock, click the tab: Touch ID is offered. Cancel: the password form stays. Unlock with Touch ID: instant. After 7 days (or set 1 day and change the clock): the password is asked. Enrol a new finger: Touch ID no longer opens it. || Deferred: the owner has no Touch ID hardware; to be checked by a community tester (signed build exists). |
| 12 | Recent list | Quit, move the database file in Finder, start: the recent entry still opens it. | |
| 13 | VoiceOver | Command-F5, move through welcome, unlock form, sidebar, table, detail, settings: every control is announced with a name; the tab says "Locked"; copying says "Password copied". | |
| 14 | Full Keyboard Access | System Settings > Accessibility > Keyboard > Full Keyboard Access on; Tab reaches every control. | |
| 15 | Dark sidebar | In dark mode the sidebar text is light (headless renders draw it dark; check on screen). | |
