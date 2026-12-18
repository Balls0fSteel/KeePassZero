# M8 browser support: engine half (`kpz-browser`)

## Goal
The KeePassXC-Browser protocol as a platform-neutral Rust state machine, so the unmodified
extension can fill and save against KeePassZero (D16). This half has no I/O; the proxy
binary, the Unix socket, the sandbox manifest install and the browser hand check follow.

## Done criteria
- Framing, envelope, actions and the app trait exist and are tested (done, see below).
- **Open:** unmodified KeePassXC-Browser fills and saves in Chrome and Firefox against the app (hand check); a browser already paired with KeePassXC on the same database keeps working.

## Checklist
- [x] `crates/browser`: framing (`framing.rs`), envelope (`crypto.rs`), session and actions (`session.rs`), app trait (`app.rs`)
- [x] Tests: framing round trip, size limits, truncation; envelope against an independent client; replayed, reflected and wrong nonces; associate, test-associate, get-logins; consent denied; revoked pairing; unpaired session cannot save
- [x] Dependencies and notices
- [x] App wiring: `BrowserApp` over the FFI vault (`crates/ffi/src/browser.rs`), `BrowserConnection` + `BrowserHost` callback interface, associations in database custom data (`kpz-core` `dbdata.rs`)
- [x] `keepasszero-proxy` stdio relay (`crates/browser/src/relay.rs`, `src/bin/keepasszero-proxy.rs`), tests over socketpairs and the real binary
- [ ] Mac app: listen on the Unix socket (one `BrowserConnection` per accepted connection, frames as in `framing`), implement `BrowserHost` (pairing sheet, consent prompt, save on `saveNeeded`), write `keepasszero-socket` next to the proxy, short socket path (macOS limit 104 bytes)
- [ ] Native-messaging manifest install from the sandbox (BACKLOG spike)
- [ ] **Browser hand check** (Chrome, Firefox; a KeePassXC-paired database)

## Source used (clean room, D5)
Only the protocol description `keepassxc-protocol.md` of keepassxc-browser, branch
`develop`, fetched 2026-12-18 from raw.githubusercontent.com/keepassxreboot/keepassxc-browser/develop/keepassxc-protocol.md.
No source code of KeePassXC, keepassxc-browser or keepassxc-proxy was opened. The page was read through a summarising fetch tool, so some detail may have been lost.

## Dependencies (D17)
- `crypto_box` 0.9.1 (MIT OR Apache-2.0, RustCrypto nacl-compat): NaCl box, the construction the protocol uses. Default features off, `alloc` + `salsa20` on. Pulls `crypto_secretbox`, `salsa20` 0.10 (a second generation next to our 0.11), `poly1305`, `curve25519-dalek` 4 (BSD-3-Clause). Only a 0.10 pre-release is newer, so 0.9.1 was chosen. Keys come from `getrandom`, so no `rand`.
- `serde_json` 1.0.157 (MIT OR Apache-2.0): JSON; already in the lockfile. We use `Value`, no derive.
- `sha2`, `base64`, `getrandom`, `zeroize`: already in the workspace.
- `cargo-deny` is not installed here, so `cargo deny check` was not run; CI runs it. Expect only the `multiple-versions` warning (`salsa20`, `crypto-common`, `cipher`).

## Decisions
- The crate does not depend on `kpz-core`; the app implements `BrowserApp` and uses `match_url`. Keeps the engine testable and the FFI untouched.
- No default consent anywhere: `BrowserApp::consent` is asked per request (Fill, Save, Totp) with the site as `scheme://host[:port]`.
- `set-login`, `generate-password`, `get-totp`, `lock-database` need an association proven in the same session (by `associate`, `test-associate` or a matching `keys` entry) and still present in the app; this is stricter than the description requires. Revoking = the app stops returning the association.
- A repeated or reflected nonce is refused (memory of 4096 nonces per session); a new `change-public-keys` resets the session.
- Errors are plain (unencrypted) replies with static text; no field values in any error.
- `lock-database` locks, then answers `errorCode` 1 as the description shows.
- Claimed version `2.7.9` (`PROTOCOL_VERSION`).
- Association storage convention (in the app, helpers in `app.rs`): database custom data key `KPXC_BROWSER_<name>`, value the identification public key in standard base64.

## Ambiguities to check black-box against the real extension
1. Nonce increment: little-endian with carry (libsodium style) assumed; the description only says "incremented".
2. Whether the encrypted inner payload carries `action` (we accept both; if present it must match the outer one) and what the outer response carries (we send `action`, `message`, `nonce`).
3. Error replies: sent plain with `action`, `error`, `errorCode` (number), `nonce` (incremented, when known). Only code 1 is in the description; all other codes (3, 4, 5, 6, 7, 8, 15, 16, 17) are ours and the extension may key behaviour on its own numbers.
4. `change-public-keys` reply: we add `success` ("true") and `nonce`.
5. `associate`: we require `key` to equal the session key from the key exchange; the hash in the reply is the hex SHA-256 of the app's database identity. Whether the extension tolerates a hash that differs from KeePassXC's (it should treat it as opaque, but a pairing made with KeePassXC may compare hashes) is unknown.
6. Custom-data key and value format for associations (`KPXC_BROWSER_<name>` / base64) must be verified against a database that KeePassXC paired, including whether KeePassXC also stores a per-association creation time or the key under a second item.
7. `get-logins` entry fields: we send `login`, `name`, `password`, `uuid`, `expired` ("true" only when set). The description lists no `uuid`, `group`, `stringFields`, `totp`, `skipAutoSubmit`; the extension may expect some (for example `uuid` for `get-totp`).
8. `set-login` reply (`count: null`, empty `entries`, `error`: ""), `generate-password` reply (we send `password` and also `entries[0].password`), `count` as a string.
9. `requestID` on `generate-password` is not echoed yet; the description says it identifies error replies.
10. Not covered (not needed for fill and save): `get-database-groups`, `create-new-group`, `request-autotype`, `passkeys-get`, `passkeys-register`, `database-locked` / `database-unlocked` signals. Groups matter if the extension's save dialog calls `get-database-groups` first; check.
11. `set-login` with `uuid` set (update) and `downloadFavicon` handling; the app decides.
12. Framing limit: 1 MiB both ways; browsers allow 64 MiB from the browser, but a request this size is not legitimate.

## Findings
- 22 tests pass (`cargo nextest run -p kpz-browser`).

## Second step: decisions (app wiring, FFI, proxy)
- **Where the `BrowserApp` impl lives:** `kpz-ffi` (`browser.rs`), not `kpz-browser`. The vault, its lock, undo history and revision counter live behind the FFI `Vault`; implementing there reuses them (an edit is one undoable step, a lock is the real lock) and keeps `kpz-browser` free of `kpz-core`.
- **FFI (D7):** `BrowserConnection::new(vault, host)`, `handle(request: Data) -> Data`. `BrowserHost` (callback interface, may block while the user decides, so call `handle` off the main thread): `approvePairing(fingerprint) -> String?` (nil refuses), `consent(kind, site, association) -> Bool`, `saveNeeded()`, `databaseLocked()`. A host callback that throws counts as a refusal. Never auto-approve.
- **Database identity** is the root group UUID (16 raw bytes); the protocol shows its SHA-256.
- **Associations:** database custom data `KPXC_BROWSER_<name>` = base64 key, written through `Vault::set_database_custom_data` (other items, attributes and unknown elements untouched). Not undoable; it clears undo and redo so that undoing an older edit cannot drop a pairing. A name already used by a different key is refused (no takeover). Revoking = removing the item (no UI yet).
- **get-logins:** `match_url` default options (recycle bin excluded), entries with an expiry at or before now excluded, references resolved. The form's `submitUrl` is ignored on purpose: a page chooses it, and another site's entries must not leave under this site's consent.
- **set-login:** new entry goes to `groupUuid`, else a group named `group`, else a group "Browser Passwords" under the root (created); never the recycle bin. Title is the host. With `uuid` it updates only an entry that matches the request URL, only when user name or password differ (history keeps the old one). One undoable step; `saveNeeded` follows.
- **Time** is the system clock (requests carry none); tests do not depend on it.
- **Proxy:** `keepasszero-proxy`, in `kpz-browser` (std only). Local Unix socket only (D1). Frames are the same on the socket as on stdio (4-byte native-order length + JSON, 1 MiB cap checked before allocation, both directions). Socket path: `--socket PATH`, else `KEEPASSZERO_BROWSER_SOCKET`, else first line of `keepasszero-socket` next to the executable. The group-container name depends on the signing team (kept out of tracked files), so the app writes that file when browser support is turned on; browsers cannot pass arguments to a manifest-launched host (Chrome adds only the origin, Firefox the manifest path), hence the file. Exit codes 0/1/2 (no path)/3 (cannot connect)/4 (not Unix); fixed stderr text without paths. Non-Unix builds only print "unsupported".
- **Not done:** the app side of the socket (listener, permissions 0600 in the group folder), the manifest install (BACKLOG spike), `database-locked` push signals, `get-database-groups`, the hand check.
- Extra dev-dependencies of `kpz-ffi` (tests only): `crypto_box`, `serde_json`, `base64`; `sha2` and `zeroize` are now normal dependencies of `kpz-ffi` (already in the workspace).

## Review note (orchestrator)

- **Socket-path file next to the proxy will not work as shipped.** A signed, sandboxed
  app cannot write into its own bundle (it would also break the signature), and
  browsers pass no arguments to a native-messaging host. Before the Mac wiring,
  replace option 3 with a location the proxy can compute itself: for example the
  app-group container path derived from a group identifier baked into the proxy at
  build time (from `Local.xcconfig`, never tracked), or read from the proxy's own
  embedded Info.plist. Keep `--socket` and the environment variable for tests.
