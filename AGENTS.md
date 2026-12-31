# Repository instructions

VaultBadger is a free, source-available password manager for KeePass databases (KDBX).
A Rust core does all format, crypto and model work; each platform gets a native frontend.
Apple comes first: a Swift/SwiftUI Mac app, then iPhone and iPad. Licence: PolyForm
Noncommercial 1.0.0.

**Status: apps for Mac, iPhone, Android, Windows and Linux (GTK and terminal) are built; the
owner's hand checks are pending.** `kpz-kdbx` reads KDBX 3.1/4.x and writes 4.1, `kpz-core`
edits, merges, searches, resolves references, generates and rates passwords, makes one-time
codes and matches URLs, `kpz-store` saves safely, `kpz` drives it all, and `kpz-ffi` is the
surface the apps use (with the `KPZCore` Swift package on Apple). Its `desktop` modules are
shared by the Windows and Linux apps. All apps open, edit, save safely (verified, backed up,
merged on outside change), import and export. AutoFill, browser and hardware-key support
differ by platform; see [docs/BACKLOG.md](docs/BACKLOG.md) for what is still missing where.
State and next steps: [PLAN.md](PLAN.md).

## Read first

- [PLAN.md](PLAN.md) whole, and the newest entries of [CHANGELOG.md](CHANGELOG.md).
- Then only what the task needs:

| Document | Holds |
|---|---|
| [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) | Layers, crates, Swift packages, processes, repo layout |
| [docs/DECISIONS.md](docs/DECISIONS.md) | Numbered decisions (D1...) with reasons |
| [docs/KDBX.md](docs/KDBX.md) | File format notes, what we read and write, interop conventions |
| [docs/SECURITY_DESIGN.md](docs/SECURITY_DESIGN.md) | Threat model, memory, clipboard, locking, quick unlock, safe saving |
| [docs/UX.md](docs/UX.md) | Windows, tabs, layout, shortcuts, Liquid Glass rules |
| [docs/TESTING.md](docs/TESTING.md) | Test layers, fixtures, interop, fuzzing, how to run |
| [docs/ROADMAP.md](docs/ROADMAP.md) | Milestones M0-M9 with "done" criteria |
| [docs/BACKLOG.md](docs/BACKLOG.md) | Open design items and post-1.0 ideas |
| [docs/WEBSITE.md](docs/WEBSITE.md) | The GitHub Pages website in `site/`: build, preview, owner setup |
| [packaging/STORES.md](packaging/STORES.md) | Store names and icons, artwork regeneration and `tools/check-brand.py` |
| [docs/ANDROID.md](docs/ANDROID.md) | The Android app: use, build, test (and [phone checks](docs/ANDROID-MANUAL-TESTS.md)) |
| [docs/WINDOWS-GUIDE.md](docs/WINDOWS-GUIDE.md) | User guide to the Windows app (and [docs/MAC-GUIDE.md](docs/MAC-GUIDE.md) for the Mac) |

## Hard rules

1. **Never lose user data (D4, D11).** A save keeps everything another KeePass app wrote,
   including fields we do not understand. Every write is verified before it replaces the file.
2. **Clean room (D5).** KeePass, KeePassXC, KeePassium, KeePassDX and Strongbox are GPL or
   AGPL. Do not copy, port or paraphrase their source, and do not open it to see "how they
   did it". Work from the public format documents and from black-box tests against files
   those apps write. MIT/Apache/BSD code may be read and, with a notice, used.
3. **No home-made cryptography (D3).** Primitives come from audited crates. We write the
   container format, not ciphers, hashes or KDFs.
4. **No secrets in logs, errors, panics, test output or crash reports.** That covers
   passwords, keys, field values, entry titles, user names, URLs and file paths of databases.
5. **No network (D1).** Nothing in 1.0 opens a connection, except the Android app's `:cloud`
   module and the iPhone app's `KPZCloud` package to the cloud service the user signed in to (D35, D39), and the
   separate updater of the installed Windows app, `crates/update`, off until the user agrees (D46). Any other feature that needs one is
   opt-in, off by default, and needs a decision entry first.
6. **Dependencies (D17):** few, permissive licences only, justified in the commit that adds
   them, listed in `THIRD-PARTY-NOTICES.md` (created with the first dependency).
7. A decision that changes one of D1-D18 gets a new numbered entry in `docs/DECISIONS.md`;
   old entries are marked superseded, not rewritten.

## Build, test, run

- Rust: `CARGO_INCREMENTAL=0 nice -n 19 cargo nextest run --workspace`; then the slow-KDF
  fixtures with `--release --run-ignored ignored-only`; `cargo fmt --all --check`;
  `cargo clippy --workspace --all-targets -- -D warnings` (CI uses `-D warnings`).
- Headless test tool: `cargo run -p kpz-cli -- info|ls|show|create|edit|merge|passwd|verify|
  search|totp|report|import|export <file> ...` and `generate`, `strength` without a file (bin `kpz`); test
  passwords go in with `--password-stdin`, never as arguments; changes come as a script
  on stdin.
- Interop: `crates/cli/tests/interop.rs` runs against `keepassxc-cli` (installed on the
  development Mac as the Homebrew cask `keepassxc`); it skips itself when the tool is absent.
- Fuzzing: `fuzz/` is its own workspace; `cargo +nightly fuzz run <target>` (see
  `fuzz/README.md`). Nightly and `cargo-fuzz` are installed on the development Mac.
- Layout: `crates/kdbx` (container, crypto wiring, lossless XML tree, session-key
  sealing), `crates/core` (model and services; data files in `crates/core/data`),
  `crates/store` (safe save), `crates/ffi` (UniFFI surface; with `kpz-browser`'s Windows pipe module (D24) and `kpz-update`'s Windows
  modules (D46), the only `unsafe`), `crates/update` (the Windows updater and `kpz-release`, which signs its list), `crates/cli` (`kpz`), `apple/Packages/KPZCore` (Swift package),
  `tests/fixtures` (corpus + `MANIFEST.md`); the fixture table the tests use is
  `crates/kdbx/tests/common/mod.rs`, shared by `crates/core/tests`.
- Gotcha: KDBX 3.1 has no header check before the KDF, so a damaged rounds field costs
  time, not correctness; tests skip opens whose header asks for an expensive KDF.
- Apple: `nice -n 19 tools/build-xcframework.sh` (about a minute; `--mac-only` is
  quicker), then `nice -n 19 swift test` in each of `apple/Packages/KPZCore`,
  `KPZPlatform`, `KPZCloud` and `KPZUI`. The XCFramework and the generated bindings are not tracked.
- iPhone preview: use the full XCFramework, project `apple/VaultBadger-iOS.xcodeproj`
  and scheme `VaultBadger-iOS` on an arm64 simulator. See
  [device checks](docs/IPHONE-MANUAL-TESTS.md) for signing and scope.
- Mac app: `nice -n 19 xcodebuild -project apple/VaultBadger.xcodeproj -scheme
  VaultBadger -configuration Debug -derivedDataPath <scratch dir> build` (ad-hoc signed,
  no team needed; `apple/Config/Local.xcconfig` from the `.example` sets a team). The
  project is hand-written and uses file-system synchronized groups: new files under
  `apple/App-macOS/` need no project edit. Code goes in the packages where it can.
- UI checks run headless. View snapshots: `KPZ_SNAPSHOT_DIR=<dir> swift test` in
  `KPZUI` writes PNGs there (default: a folder in the temporary directory); see
  `Tests/KPZUITests/Support/Snapshot.swift` (`.hostingView` mode for List, Table and split
  views). An app that must show a window starts with `open -g` and is quit afterwards.
- Android preview: [docs/ANDROID.md](docs/ANDROID.md) has the build and test commands
  (`tools/build-android.sh`, `android/gradlew`, `tools/android-emulator.sh`,
  `tools/android-test.sh`, `tools/android-relay.py`, `tools/check-apk.sh`). The library and
  its Kotlin bindings are not tracked. The app ID and signing key live only in the untracked
  `android/local.properties`.
- Windows preview: [docs/WINDOWS.md](docs/WINDOWS.md). The optional
  `windows-ui` feature builds `vaultbadger-windows` inside the FFI package.
  Its Win32 calls stay in the binary. Native control tests need a logged-in desktop.
  `tools/windows/package.ps1` makes the portable files, the setup programs (needs NSIS 3) and the MSIX;
  `tools/windows/test-setup.ps1` tests install, update and uninstall on a real Windows.
- Details and the rules for fixtures: [docs/TESTING.md](docs/TESTING.md).

## Privacy before commits and pushes

- Never commit or push secrets or personal details. Keep account names, real names, e-mail
  addresses, locations, machine names and addresses, private paths, signing identifiers and
  unrelated projects out of tracked files and Git metadata.
  Exception (owner, D26): the GitHub Sponsors and PayPal donation links, in
  `.github/FUNDING.yml`, `README.md` and `site/donate.html` only.
- **Public website.** Describe the Apple distributor only as an independent
  third-party developer. Keep names, company details, contact addresses and signing
  metadata out of the site and repository. Use GitHub Issues and TestFlight for help.
  Publish only reviewed site files on the isolated `gh-pages` branch with authorization.
  Never merge the application branch into it. See [website notes](docs/WEBSITE.md).
- **Real databases never enter the repo.** `.gitignore` blocks `*.kdbx`, `*.kdb`, `*.key`
  and `*.keyx` everywhere except `tests/fixtures/`. Do not force-add one.
- **Fixtures are synthetic.** Before committing a database made in another app, decrypt it
  and read the XML: default user name, database name and description, generator, custom
  data, attachment names and timestamps can carry the name of the person or machine that
  made it. Record each fixture in `tests/fixtures/MANIFEST.md`.
- **Screenshots and recordings** show only the demo database, with metadata stripped. Check
  window titles, the menu bar, file dialogs and paths in the picture.
- **Signing:** team ID, bundle ID prefix, provisioning profiles and certificates live in
  `apple/Config/Local.xcconfig` and the keychain, never in tracked files. The tracked
  project must build with the values from `Local.xcconfig.example`.
- **Clock:** tracked files do not name the time zone of the project clock or a machine path.
  Use `TZ=UTC git commit` and `TZ=UTC git tag` for Git metadata. Keep the existing
  project clock for tracking entries. Omit temporary worktree IDs from merge messages.
- Before committing, review the staged diff, filenames, commit message and Git identities.
  `tools/privacy-check.sh` runs as a pre-commit, commit-msg and pre-push hook once enabled
  (`git config core.hooksPath tools/githooks`); it is a net under the review, not a
  replacement, and is not bypassed with `--no-verify`. Personal strings to block go in `.git/info/privacy-patterns` (never tracked).
- Before an authorized push, verify the destination and the exact branches and tags, and
  review every outgoing commit and tag, including messages and intermediate file versions.
  A later deletion leaves earlier copies in history. Pushing needs the owner's word.
- Hold any commit or push that might expose sensitive data. Redact first. If unsure, ask
  without quoting the sensitive value.
- Commits use the configured Git identity and carry no AI attribution.

## Planning and history

- `PLAN.md` is rewritten in place: current state, next steps, questions for the owner. Keep
  it under ~150 lines and link out for detail.
- `CHANGELOG.md` gets an entry per completed change set, newest first, never rewritten.
  Entries and `PLAN.md`'s `Updated:` line start with `YYYY-MM-DD_HHMMSS_<unix epoch>` on the
  project clock; event times in prose are UTC.
- `docs/work/<slug>.md` tracks one multi-session task (goal, done criteria, checklist,
  decisions, findings); move it to `docs/work/done/` when finished.
- Open design questions and later ideas go to `docs/BACKLOG.md`, decisions with their
  reasons to `docs/DECISIONS.md`. Keep decision numbers and milestone numbers stable.
