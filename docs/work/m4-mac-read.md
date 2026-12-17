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
- [ ] FFI quick-unlock material, KDF outside lock, mlock
- [ ] KPZPlatform
- [ ] KPZUI models
- [ ] KPZUI views + snapshots
- [ ] App wiring, menus, tabs, settings
- [ ] Reviews and fixes
- [ ] Hand-check instructions for the owner (Touch ID, sleep, screen lock, VoiceOver)
- [ ] D20, PLAN, CHANGELOG, ARCHITECTURE, TESTING, AGENTS

## Findings

- Usage at the start: Claude weekly 66%, Codex 75% used (resets 2026-12-21).
- Wave 1 running from 01c436b: Rust/FFI (Opus), KPZPlatform (Opus), KPZUI models (Opus),
  KPZUI views (Sonnet). Models use a `QuickUnlockClient` protocol until the FFI lands.
- `ImageRenderer` cannot draw List/Table/NavigationSplitView; the snapshot helper has a
  `.hostingView` mode (off-screen NSHostingView, `cacheDisplay`).
- Package tests do not run through `xcodebuild test` on the app scheme; `swift test` per
  package.
- Xcode 27.3, macOS SDK 27.3, Swift 6.4.4; one signing identity in the keychain (not used
  by default). No xcodegen, tuist or xcbeautify.
