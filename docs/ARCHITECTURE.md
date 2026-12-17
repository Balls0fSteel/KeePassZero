# Architecture

Decision numbers (D1...) refer to [DECISIONS.md](DECISIONS.md). Nothing here is built yet;
this is the shape the code grows into.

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
`Cargo.lock` committed. `#![forbid(unsafe_code)]` in every crate except `kpz-ffi` (D17).

| Crate | Path | Job |
|---|---|---|
| `kpz-kdbx` | `crates/kdbx` | Outer header, KDFs, ciphers, HMAC/hashed block streams, compression, inner header, inner random stream, XML read and lossless write (D4), key composition (password, key file, challenge-response). KDBX 3.1 and 4.x in, 4.1 out. See [KDBX.md](KDBX.md). |
| `kpz-core` | `crates/core` | The `Vault`: groups, entries, history, recycle bin, attachments, custom icons, tags, custom data; commands that edit it; merge (D11); search; field references and placeholders; password generator and strength estimate; TOTP; passkeys; URL matching for AutoFill and browsers. |
| `kpz-store` | `crates/store` | Safe file I/O for non-Apple callers and the CLI: verified atomic save, backups, change detection (D11). Apple frontends use the platform layer instead. |
| `kpz-hwkey` | `crates/hwkey` | Challenge-response protocol for hardware keys; the transport is a trait the platform implements (D15). |
| `kpz-browser` | `crates/browser` | KeePassXC-Browser protocol: message types, key exchange, encryption, request handling against a `Vault`. Also the bin `keepasszero-proxy` (D16). |
| `kpz-ffi` | `crates/ffi` | UniFFI surface over the crates above (D7), plus the bin that generates the Swift bindings. |
| `kpz-cli` | `crates/cli` | Bin `kpz`: list, show, create, edit, merge, verify. Built for tests and interop checks first; may become a user tool later. |
| fuzz targets | `fuzz/` | `cargo-fuzz` targets for every parser that reads untrusted bytes. |

Passkeys start as a module of `kpz-core` and move to their own crate if they grow.

### The FFI surface (D7)

Synchronous calls, no async runtime in Rust. Swift wraps each open database in an actor and
calls the core off the main thread. The shape, to be refined in M3:

- `Vault.open(bytes, credentials)`, `Vault.create(settings, credentials)`
- `vault.save()` returns bytes; `vault.merge(otherBytes, credentials)` returns a report
- `vault.groups()`, `vault.entries(query)`, `vault.entry(id)` return **snapshots without
  secret values**: plain records the UI can keep, diff and show
- `vault.reveal(id, field)` returns one secret as bytes, on demand
- `vault.apply(command)` performs one edit and returns the new revision number
- `vault.totp(id, now)`, `generatePassword(profile)`, `matchUrl(url)`
- `vault.lock()` drops all key material and decrypted content
- Credentials: password, key-file bytes, and a challenge-response callback the platform
  implements
- Errors are a typed enum that tells "wrong key" from "damaged file" from "unsupported",
  and never contains secret data
- `open`, `save`, `verifySaved` and `merge` take an optional `CancelToken`; cancelling it
  from another thread ends the KDF with `Cancelled` (AES-KDF stops between rounds; an
  Argon2 run is abandoned on a worker thread, which finishes and wipes its result)

The Swift bindings are generated by a bin target inside the workspace, so no global tool is
needed. `tools/build-xcframework.sh` builds the static library for each Apple target,
generates the bindings and assembles `KPZCoreFFI.xcframework` (not tracked).

## Apple side

```
apple/
  KeePassZero.xcodeproj      thin: targets, entitlements, build phases
  Config/
    Base.xcconfig            tracked, no identifiers
    Local.xcconfig.example   tracked template
    Local.xcconfig           untracked: team, bundle prefix (D10)
  App-macOS/                 app entry point, menus, window and tab management
  AutoFill/                  credential provider extension
  App-iOS/                   later
  Packages/
    KPZCore/                 generated bindings + XCFramework + Swift conveniences
    KPZPlatform/             OS services (below)
    KPZUI/                   SwiftUI views and view models shared by Mac and iOS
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

## Other platforms (later)

The same core serves every platform. Frontends that are not Swift either use UniFFI's other
bindings (Kotlin for Android) or link the Rust crates directly (a Rust GTK or Win32
frontend). `kpz-store` gives them the same safe-save
behaviour the Apple platform layer has.
