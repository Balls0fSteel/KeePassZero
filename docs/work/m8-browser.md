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
- [ ] App wiring: a `BrowserApp` over `kpz-core` (`match_url`, edit API, custom data for associations)
- [ ] `keepasszero-proxy` stdio relay (not started; local IPC only, D1) and the socket in the app-group container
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
