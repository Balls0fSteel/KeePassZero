# Testing

A password manager earns trust through its tests. The order of importance: never lose
data, never accept a wrong key, never crash on a bad file, then everything else.

## How to run (from M1)

- Rust: `CARGO_INCREMENTAL=0 nice -n 19 cargo nextest run --workspace`
- Windows and Linux screenshot reader on any host: `CARGO_INCREMENTAL=0 nice -n 19 cargo nextest run -p kpz-ffi --features desktop-qr desktop::qr`.
- Swift packages: `nice -n 19 swift test` in each package under `apple/Packages/`.
  `KPZCore` needs the XCFramework first: `nice -n 19 tools/build-xcframework.sh`
  (about a minute; `--mac-only` for a quicker macOS-only build). Its tests open fixtures
  through the XCFramework, list, reveal, edit and save, get one-time codes, and walk every
  snapshot type with `Mirror` to check that no sentinel secret appears (the M3 acceptance
  test).
- Mac app: `nice -n 19 xcodebuild -project apple/VaultBadger.xcodeproj -scheme
  VaultBadger -configuration Debug -derivedDataPath <scratch dir> build`. It builds ad-hoc
  signed without a team. To check that it starts: `open -g` on the built
  `VaultBadger.app`, `pgrep -f VaultBadger.app/Contents/MacOS/VaultBadger`, then quit it
  (kill that pid). App logic lives in the packages and is tested there with `swift test`;
  the project's scheme has no test bundles of its own yet.
- View snapshots: `KPZ_SNAPSHOT_DIR=<dir> nice -n 19 swift test` in
  `apple/Packages/KPZUI` writes each snapshot as `<name>.png` to that folder (default: a
  folder in the temporary directory). `Snapshot.write` renders with `ImageRenderer` (pure
  SwiftUI) or, with `mode: .hostingView`, through an `NSHostingView` in a window that is
  never shown, which also draws List, Table, Form and split views. Snapshots use demo data
  only.
- Android: [build and test commands](ANDROID.md#building). `tools/android-test.sh <serial>`
  runs all device tests on one emulator or phone; several can run together.
  `tools/android-relay.py <serial>` passes one file between the phone, `kpz` and KeePassXC,
  with a lost save and a conflict copy in between. `tools/check-apk.sh` refuses a finished
  package with any permission not on its list.
- Windows setup and updates: `tools\windows\test-setup.ps1` after `package.ps1`, and again with `-AllUsers` as
  administrator. It installs, updates from a server on 127.0.0.1 with a key made for the run, tampers with the download, keeps files in use
  and uninstalls. Its updater has the feature `test-channel` and is built apart from the release.
  Without a desktop, as over SSH, it leaves out the parts that need the app's window and says so.
- Heavy commands always run at low priority. Tests need no network and must not use it.
- Tests show no windows. A check that needs the running app starts it in the background
  (`open -g`) and quits it afterwards. Simulators are booted one at a time and shut down.
- The app has no sound; if that changes, test runs are muted.

## Layers

| Layer | What it proves |
|---|---|
| Unit tests with published vectors | Each primitive is wired correctly: Argon2, AES-KDF, ChaCha20, Salsa20, HMAC, TOTP (RFC 6238 vectors), key-file forms. |
| Fixture tests | Every file in the corpus opens with its listed credentials and yields the listed content; wrong credentials fail with the "wrong key" error; truncated and bit-flipped copies fail with the "damaged" error. |
| Round-trip tests | Open, save, re-open: the model is equal. The decrypted XML of the saved file is structurally equal to the original apart from fields a save must change (D4). |
| Differential tests | Our reading of each fixture matches the `keepass` crate's (dev-dependency only). |
| Property tests | Random vaults survive save and open; random edit sequences keep invariants (unique UUIDs, history order, recycle-bin rules); merge is idempotent and does not depend on order where it should not. `crates/core/tests/merge_bins.rs` merges three devices with different recycle bins in every order (`KPZ_CASES=20000` for a longer search, in release mode). |
| Live interop | `crates/cli/tests/interop.rs` with `keepassxc-cli` on `PATH` (skipped without it; CI sets `KPZ_REQUIRE_KEEPASSXC=1`): files we write (three cipher/KDF pairs) show the same values and attachments there; files it writes open, upgrade and read back; merges work both ways without KeePassXC reporting conflicts. The comparison of `TimeOtp` codes needs version 2.7.10 (2.7.6 does not read those fields) and is left out below it. Observations are in [KDBX.md](KDBX.md). Later the same with other apps where they can be scripted. |
| Fuzzing | No panic, hang or unbounded allocation on arbitrary bytes, for every parser listed in [SECURITY_DESIGN.md](SECURITY_DESIGN.md). Crashing inputs become regression fixtures. |
| CLI end-to-end | `kpz` scripts create, edit, merge and verify databases through the same code paths the apps use. |
| Swift unit tests | View models, the platform layer with fakes for keychain and files, the safe-save sequence including injected failures at every step. |
| UI checks | Headless snapshot tests of the main views in light and dark, with Reduce Transparency and large text. By-hand checks are listed per milestone in the roadmap. |

## Fixture corpus

`tests/fixtures/`, described by `tests/fixtures/MANIFEST.md`: for each file the app and
version that wrote it, format version, cipher, KDF and parameters, credentials, and what it
contains.

- **Synthetic data only.** Invented names, example domains, random secrets. Test
  credentials are public by design and listed in the manifest.
- **Inspect before committing** (see AGENTS.md, Privacy): other apps write the creator's
  user name and other details into `Meta` and custom data.
- **Wanted coverage:** KDBX 3.1 and 4.0/4.1; each cipher and KDF; password only, key file
  only (each key-file form), both; compressed and not; protected custom fields;
  attachments, large and empty; custom icons; history; recycle bin; tags; references;
  expiry; one-time codes in each convention; passkeys; browser pairing data; custom data
  and plugin data we do not understand; non-ASCII everywhere; an empty database; a large
  one (tens of thousands of entries) for speed.
- **Sources:** KeePassXC and KeePass 2.x are required for M1. KeePassium, KeePassDX and
  Strongbox files are added as they can be produced. Fixtures from permissively licensed
  projects may be reused with a notice; files from GPL projects' test suites are not copied.
- Keep fixtures small. The large speed-test database is generated by a script, not stored.

## Hand checks that tests cannot do

Recorded in the milestone's work file with date and system version: a real YubiKey; Touch
ID on real hardware; AutoFill in Safari and in a third-party app; iCloud Drive with two
devices editing; the browser extension in Chrome and Firefox; VoiceOver through the main
flows.

## CI (set up in M1)

GitHub Actions on macOS and Linux: format, clippy, nextest, licence and advisory checks,
live interop with an installed `keepassxc-cli`, a short fuzz run, Swift package
tests and a universal ad-hoc Release build checked by `tools/check-mac-bundle.sh`.
See [release checks](work/mac-release.md) and [manual tests](MANUAL-TESTS.md).
The release suite includes a synthetic workload. Run it alone with
`CARGO_INCREMENTAL=0 nice -n 19 cargo test --release -p kpz-core --test search large_vault_round_trip_and_search -- --ignored --nocapture`.
 CI installs its own tools. Its Mac job builds with the macOS 26 SDK, whose compiler refuses some code that a newer Xcode takes. On a developer's machine Rust and Xcode are enough; with
`keepassxc-cli` (Homebrew cask `keepassxc`), nightly Rust and `cargo-fuzz` installed, the
interop tests and fuzz runs work locally too. CI logs must not print fixture contents beyond
what the manifest already makes public.
