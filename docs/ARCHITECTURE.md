# Architecture

Decision numbers (D1...) refer to [DECISIONS.md](DECISIONS.md). The optional
[Windows preview](WINDOWS.md) is a native Win32 binary in the FFI package.
Its session model calls the same Rust vault API as the Apple bindings. The
Windows executable owns the UI thread, file selection and clipboard lifetime.

## Layers

```
 +--------------------------------------------------------------+
 |  Frontends (native, one per platform)                        |
 |  Mac app . AutoFill extension . iOS app (later) . others     |
 +--------------------------------------------------------------+
 |  Platform layer (Swift on Apple)                             |
 |  file access, Keychain, Secure Enclave, biometrics,          |
 |  clipboard, hardware-key transport, app-group socket         |
 +-------------------------- UniFFI ----------------------------+
 |  kpz-ffi      the one surface frontends see                  |
 +--------------------------------------------------------------+
 |  kpz-core     model, edits, history, merge, search, TOTP,    |
 |               passkeys, generator, URL matching              |
 |  kpz-hwkey    hardware-key protocol     kpz-browser protocol |
 +--------------------------------------------------------------+
 |  kpz-kdbx     KDBX container, key composition, XML           |
 +--------------------------------------------------------------+
 |  Audited primitives (RustCrypto): AES, ChaCha20, Argon2 ...  |
 +--------------------------------------------------------------+
```

Rules that keep the layers honest:

- **Everything that must behave the same on every platform is in Rust** (D2): parsing,
  writing, crypto, merge, search, code generation, protocol logic.
- **The core does no I/O** (D6). It takes bytes and returns bytes. It does not open files,
  sockets, the keychain or the clock: the caller passes the time in, which also makes TOTP
  and expiry testable. Randomness comes from the operating system through `getrandom`.
- **The platform layer has no format or crypto logic.** It moves bytes, asks the user for
  things, and talks to the operating system.
- **Frontends hold no secrets longer than a user action needs** (D7, D12).

## Rust workspace

Edition 2024, resolver 3, toolchain pinned in `rust-toolchain.toml`, workspace lints, one
`Cargo.lock` committed. `#![forbid(unsafe_code)]` in every crate except `kpz-ffi` (D17) and the Windows modules of `kpz-browser` (D24)
and `kpz-update` (D46).

| Crate | Path | Job |
|---|---|---|
| `kpz-kdbx` | `crates/kdbx` | Outer header, KDFs, ciphers, HMAC/hashed block streams, compression, inner header, inner random stream, XML read and lossless write (D4), key composition (password, key file, challenge-response). KDBX 3.1 and 4.x in, 4.1 out. See [KDBX.md](KDBX.md). |
| `kpz-core` | `crates/core` | The `Vault`: groups, entries, history, recycle bin, attachments, custom icons, tags, custom data; commands that edit it; merge (D11); search; field references and placeholders; password generator and strength estimate; TOTP; passkeys; URL matching for AutoFill and browsers. |
| `kpz-store` | `crates/store` | Safe file I/O for non-Apple callers and the CLI: verified atomic save, backups, change detection (D11). Apple frontends use the platform layer instead. |
| `kpz-hwkey` | `crates/hwkey` | Challenge-response protocol for hardware keys: `ChallengeResponse` transport trait (the platform implements it), the one place the response enters the composite key, unlock and save flows, and `SoftwareKey`, a fake device for tests and the CLI (`--hwkey-fake`, test only). The FFI exposes it as the `HardwareKey` callback interface (`crates/ffi/src/hwkey.rs`); the Mac transport (D15) is still to come. |
| `kpz-browser` | `crates/browser` | KeePassXC-Browser native-messaging protocol (D16) as a pure state machine: framing (4-byte length + JSON, 1 MiB limit), NaCl-box envelope with nonce checks, `Session::handle` for change-public-keys, get-databasehash, associate, test-associate, get-logins, set-login, generate-password, get-totp, passkeys-get (D50), passkeys-register (D51), lock-database, and the `BrowserApp` trait (pairing, per-site consent, search, save, passkey assertions and registration, lock) the app implements. No network. Also `relay` (Unix only: copies frames between stdio and a Unix socket, size-bounded) and the `keepasszero-proxy` binary on top of it (socket path from `--socket`, `KEEPASSZERO_BROWSER_SOCKET`, or computed from the app-group identifier fixed at build time (`KPZ_BROWSER_GROUP`) by `socket.rs`, which the app uses too through the FFI; exit codes in the source header). The `BrowserApp` implementation over a vault lives in `kpz-ffi` (`browser.rs` with `BrowserConnection` and the `BrowserHost` callback interface for local approval and account choice, plus the single-use `BrowserPasskeySave` in `browser/registration.rs` for verified writes); database custom data for pairings is `kpz-core`'s `Vault::database_custom_data` and `set_database_custom_data`. See `docs/work/m8-browser.md`. |
| `kpz-ffi` | `crates/ffi` | UniFFI surface over the crates above (D7), plus the bin that generates the Swift bindings. |
| `kpz-update` | `crates/update` | Updates of the installed Windows app (D46): the signed list, the `keepasszero-updater` program, which is the only one that opens a connection, and the owner's signing tool `kpz-release`. Nothing else links it. See [WINDOWS.md](WINDOWS.md#updates). |
| `kpz-cli` | `crates/cli` | The `kpz` dispatcher and optional Linux `tui` feature, packaged together as [kpz-static](LINUX-TERMINAL.md). |
| `kpz-linux` | `crates/linux` | The `session` feature shares reading and saving between terminal and desktop. Only `linux-ui` adds GTK. |
| fuzz targets | `fuzz/` | `cargo-fuzz` targets for every parser that reads untrusted bytes. |

Passkeys start as a module of `kpz-core` and move to their own crate if they grow.

### The FFI surface (D7)

Built in M3 with UniFFI proc-macros (`crates/ffi`, the only crate allowed `unsafe`).
Synchronous calls, no async runtime in Rust. Swift wraps each open database in an actor and
calls the core off the main thread. As built:

- `Vault.open(bytes, credentials, cancel)`, `Vault.create(settings, credentials)`. One
  `Vault` object holds the core vault and the composite key behind a `Mutex`.
- `vault.info()`, `groups()`, `entries(query, options)`, `entry(id)` return **snapshots
  without secret values** (`VaultInfo`, `GroupInfo`, `EntrySummary`, `EntryDetail`):
  plain records the UI can keep, diff and show. A field's value is included only when it
  is neither protected in the file nor sensitive by name.
- `vault.reveal(id, field)` returns one stored value as bytes, `resolve(id, field)` the
  same with references and placeholders resolved, `attachment(id, name)` an attachment's
  bytes; all on demand.
- `vault.apply(command, now)` performs one edit and returns the new revision;
  `revision()` reads it.
- `vault.totp(id, now)` (code and seconds left), `matchUrl(url, options)`; free functions
  `generatePassword(profile)`, `profileEntropy(profile)`, `estimateStrength(password)`,
  `hardenProcess()` (no core dumps; the one `unsafe` call).
- `vault.save(options, cancel)` returns bytes; `verifySaved(bytes, cancel)` checks the
  read-back copy before it may replace the file (D11); `merge(otherBytes,
  otherCredentials, now, cancel)` returns a report.
- `vault.lock()` drops all key material and decrypted content; every later call fails
  with `Locked`. It returns at once: save, verify and merge run their KDF outside the
  vault's mutex, and `lock()` cancels it (the call then returns `Locked`).
- Quick unlock (D20): `vault.quickUnlockMaterial()` (97 bytes, secret), the constructor
  `Vault.openWithQuickUnlock(bytes, material, cancel)` (no KDF when the file's KDF
  fingerprint matches) and `vault.unlockPath()` (credentials, quick unlock with or without
  the KDF) so the app knows when to refresh the material.
- Library queries: `SearchOptions` filters by `groupId` (with `includeSubgroups`), `tag`,
  `hasOtp`, `hasPasskey` and `expiresBeforeUnix`; `vault.tags()` gives tags with counts;
  records carry `hasOtp`, `hasPasskey` and a group's `totalEntryCount`.
- The vault keeps the transformed key of the file it read and of its last save, so verify
  reuses the key the save derived and a save that keeps the seed runs no KDF.
- `Credentials`: password bytes and key-file bytes. The challenge-response part (D15)
  is the `HardwareKey` callback interface the platform implements, passed to
  `Vault.openWithHardwareKey` / `createWithHardwareKey`: the session keeps the base key
  parts and asks the device on open and at every save (new KDF seed, D18); such vaults refuse
  quick unlock. The device may block for a touch, so call these off the main thread.
- `VaultError` is a flat enum without data (wrong key, not KDBX, damaged, unsupported,
  too large, invalid key file, no credentials, locked, not found, invalid argument,
  cancelled, upgrade required, save failed, internal): it cannot carry secret data.
- `open`, `save`, `verifySaved` and `merge` take an optional `CancelToken`; cancelling it
  from another thread ends the KDF with `Cancelled` (AES-KDF stops between rounds; an
  Argon2 run is abandoned on a worker thread, which finishes and wipes its result).
- Secrets cross as bytes (`Data`) where Swift can keep them so: `reveal`, `resolve`,
  `attachment`, `generatePassword`, `estimateStrength`, credentials. Field values in
  edits are `String` in Swift (text fields give strings) and a one-time code is a
  `String`. On the Rust side every incoming secret is lifted straight into a wiping type
  (UniFFI custom types over `SecretBytes`/`SecretString`). Swift cannot wipe its copies
  (see SECURITY_DESIGN.md, Memory).

The Swift bindings are generated by a bin target inside the workspace
(`uniffi-bindgen-swift`, behind the `bindgen` feature), so no global tool is needed.
`tools/build-xcframework.sh` builds the static library for macOS (arm64 + x86_64), iOS
and the iOS simulator, generates the bindings into the `KPZCore` package and assembles
`KPZCoreFFI.xcframework` (neither is tracked; `--mac-only` builds only the macOS slice).
`apple/Packages/KPZCore` is a Swift 6 package: the binary target, the generated bindings
and a few conveniences (`Credentials.password`, `revealString`, calls that take a `Date`), tested with `swift test`.

## Apple side

```
apple/
  KeePassZero.xcodeproj      thin, hand-written: one app target, synchronized folder
                             App-macOS/, local packages, shared scheme
  Config/
    Base.xcconfig            tracked, no identifiers; ad-hoc signing by default
    Local.xcconfig.example   tracked template
    Local.xcconfig           untracked: team, bundle prefix (D10), cloud service IDs (D39)
  App-macOS/                 app entry point, menus, window and tab management,
                             entitlements (sandbox, user-selected read-only, bookmarks)
  AutoFill-macOS/                  credential provider extension
  App-iOS/                   the iPhone app
  AutoFill-iOS/              its credential provider extension
  Packages/
    KPZCore/                 generated bindings + XCFramework + Swift conveniences
    KPZPlatform/             OS services (below)
    KPZUI/                   SwiftUI views (Views/) and models (Models/) shared by Mac
                             and iOS; depends on KPZCore and KPZPlatform
    KPZCloud/                all network code: sign-in, OneDrive, Dropbox, Google Drive
                             (D39); linked by the iPhone app and its extension only
```

Almost all Swift code lives in the local packages so it builds and tests with
`swift test`, and so the project file stays small and merges cleanly. Swift 6 language mode
with strict concurrency.

`KPZPlatform` owns:

- **Files:** security-scoped bookmarks, coordinated reads and writes (`NSFileCoordinator`,
  file presenters) so iCloud Drive and other file providers work, verified atomic replace,
  backups, external-change notifications (D6, D11).
- **Keychain and Secure Enclave:** quick unlock (D13), remembered key-file bookmarks.
- **Session security:** auto-lock triggers, clipboard handling, screen-capture block (D12).
- **Hardware-key transports** for `kpz-hwkey` (D15).
- **App group:** shared settings and database references for the extension, and the Unix
  socket the browser proxy connects to (D16).

- **The seam to cloud services** (`CloudFiles`, `CloudAddress`, D39), without any network code.

Minimum systems: macOS 26, iOS 26 (D9).

## Processes

| Process | Sandbox | Role |
|---|---|---|
| KeePassZero.app | App Sandbox | The app. Holds unlocked vaults. Listens on the app-group socket when browser support is on. |
| AutoFill extension | Extension sandbox, tight memory limit | Started by the system to fill passwords, one-time codes and passkeys. Opens the database itself, read-mostly; it writes only for new passkeys and saved logins. Does not depend on the app running. |
| `keepasszero-proxy` | Started by the browser | Relays native-messaging frames between the browser's stdin/stdout and the app's socket. Holds no secrets and understands nothing it relays. |

The app and the extension may have the same file open. Both use the same safe-save path and
merge on external change, so neither overwrites the other (D11).

## Data flow: open, edit, save

1. The platform reads the file's bytes (coordinated, security-scoped) and notes its identity
   (size, modification time, content hash).
2. The UI collects credentials. `Vault.open` parses the header, composes the key (calling
   back for a hardware-key response if needed), runs the KDF off the main thread, checks the
   header HMAC, decrypts and parses.
3. The UI shows snapshots. Edits go through `vault.apply`, which also writes entry history.
4. On save, the platform re-checks the file's identity. If it changed, the newer bytes are
   merged in first. `vault.save()` produces new bytes; the platform writes them to a
   temporary file, the core re-opens that file's bytes to prove they decrypt, then the
   platform replaces the original atomically and rotates backups.
5. On lock, the core drops keys and content; the UI drops its snapshots and returns to the
   unlock form in the same tab.

## Repository layout

```
Cargo.toml  rust-toolchain.toml  rustfmt.toml     (from M1)
crates/     kdbx core store hwkey browser ffi cli
fuzz/
apple/
tests/fixtures/      synthetic databases and key files + MANIFEST.md
tools/               build-xcframework.sh, privacy-check.sh, githooks/
docs/                this folder; docs/work/ for tasks in flight
```

## Android (D34)

Gradle modules in `android/`, on `kpz-ffi` through UniFFI's Kotlin bindings and JNA:

| Module | Job |
|---|---|
| `:core` | Files behind the system picker, safe saving with recovery, the open session, locking, quick unlock, settings, clipboard. No screens. Other modules see only `Api.kt`. |
| `:cloud` | All network code and the `INTERNET` permission: sign-in, OneDrive, Dropbox and Google Drive (D35-D37). |
| `:fill` | Autofill service, passkey and password provider, their pages, the QR scanner. |
| `:app` | The Compose screens. Built as `online` and, without `:cloud`, as `offline` (D38). |
| `:fillclient` | A login app the tests sign in from. Never shipped. |

The app and the services share one process and one open session, so a lock closes both.
`kpz-store` is not used: a provider's file has no atomic replace, see
[safe saving through a provider](work/android.md#safe-saving-through-a-provider).

## Other platforms

The same core serves every platform. Frontends that are not Swift either use UniFFI's other
bindings or link the Rust crates directly (a Rust GTK or Win32
frontend). `kpz-store` gives them the same safe-save
behaviour the Apple platform layer has.
