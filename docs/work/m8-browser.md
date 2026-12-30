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
- [x] Proxy socket path computed by the proxy itself (`crates/browser/src/socket.rs`, build-time `KPZ_BROWSER_GROUP`), nothing written into the bundle (review note below is resolved)
- [x] Mac app (headless-tested): `BrowserSocketServer` (KPZPlatform), `BrowserBridge` + sheets + Browser settings tab (KPZUI), one `BrowserConnection` per accepted client, `BrowserHost` implemented, save on `saveNeeded`, revoke through the FFI
- [x] Native-messaging manifest install from the sandbox: generation, folder logic and bookmark (`NativeMessagingManifest.swift`), open panel in `BrowserViews.swift` (the panel itself is a hand check)
- [x] Proxy embedded in the app bundle (`Contents/Helpers/keepasszero-proxy`) by the "Embed browser proxy" build phase (`tools/embed-proxy.sh`)
- [ ] **Browser hand check** (below)

## Hand checks (owner, team-signed build; not done)
1. Chrome and Firefox with the unmodified KeePassXC-Browser extension: Install… writes the manifest, the extension connects, pairing sheet appears, fill, save a new login, one-time code.
2. If Chrome says "access to the native messaging host is forbidden", the origin in the manifest is wrong (the IDs were checked on 2026-12-28).
3. A database already paired with KeePassXC: the pairing keeps working (association format, ambiguity 6 below), and revoke removes it.
4. The sandboxed proxy (`KeePassZeroProxy-Signed.entitlements`: app sandbox + the app group) launches from Chrome/Firefox and reaches the socket in the group container (BACKLOG spike). If the sandbox blocks it, sign the proxy without the sandbox entitlement (Developer ID builds) and re-check; App Store rules may need the sandbox.
5. Socket path length with the real team id and a long user name (the settings tab says so if it is too long).
6. Edge, Brave, Vivaldi, Chromium folders in the open panel.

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
- The crate depends on `kpz-core` only for `site_of` (the consent site, parsed by the matcher's own parser, so prompt and match cannot disagree); the app implements `BrowserApp` and uses `match_url`.
- No default consent anywhere: `BrowserApp::consent` is asked per request (Fill, Save, Totp) with the site as `scheme://host[:port]`.
- `set-login`, `generate-password`, `get-totp`, `lock-database` need an association proven in the same session (by `associate`, `test-associate` or a matching `keys` entry) and still present in the app; this is stricter than the description requires. Revoking = the app stops returning the association.
- A repeated or reflected nonce is refused (memory of 4096 nonces per session); a new `change-public-keys` resets the rights but KEEPS the nonce memory (and refuses a repeated key-exchange nonce), so captured requests cannot be replayed after it.
- Errors are plain (unencrypted) replies with static text; no field values in any error.
- `lock-database` locks, then answers `errorCode` 1 as the description shows.
- Claimed version `2.7.9` (`PROTOCOL_VERSION`).
- Association storage convention (in the app, helpers in `app.rs`): database custom data key `KPXC_BROWSER_<name>`, value the identification public key in standard base64.

## Ambiguities (as written before the check; the answers are in the next section)
1. Nonce increment: little-endian with carry (libsodium style) assumed; the description only says "incremented".
2. Whether the encrypted inner payload carries `action` (we accept both; if present it must match the outer one) and what the outer response carries (we send `action`, `message`, `nonce`).
3. Error replies: sent plain with `action`, `error`, `errorCode` (number), `nonce` (incremented, when known). Only code 1 is in the description; all other codes (3, 4, 5, 6, 7, 8, 15, 16, 17) are ours and the extension may key behaviour on its own numbers.
4. `change-public-keys` reply: we add `success` ("true") and `nonce`.
5. `associate`: we require `key` to equal the session key from the key exchange; the hash in the reply is the hex SHA-256 of the app's database identity. Whether the extension tolerates a hash that differs from KeePassXC's (it should treat it as opaque, but a pairing made with KeePassXC may compare hashes) is unknown.
6. Custom-data key and value format for associations (`KPXC_BROWSER_<name>` / base64) must be verified against a database that KeePassXC paired, including whether KeePassXC also stores a per-association creation time or the key under a second item.
7. `get-logins` entry fields: we send `login`, `name`, `password`, `uuid`, `expired` ("true" only when set). The description lists no `uuid`, `group`, `stringFields`, `totp`, `skipAutoSubmit`; the extension may expect some (for example `uuid` for `get-totp`).
8. `set-login` reply (`count: null`, empty `entries`, `error`: ""), `generate-password` reply (we send `password` and also `entries[0].password`), `count` as a string.
9. `requestID` on `generate-password` is not echoed yet; the description says it identifies error replies.
10. Still open are `get-database-groups`, `create-new-group` and `request-autotype`. Desktop passkeys support [sign-in](done/desktop-passkey-sign-in.md) with `passkeys-get` (D50) and [creation](done/desktop-passkey-registration.md) with `passkeys-register` (D51).
11. `set-login` with `uuid` set (update) and `downloadFavicon` handling; the app decides.
12. Framing limit: 1 MiB both ways; browsers allow 64 MiB from the browser, but a request this size is not legitimate.

## Checked with the real extension (2026-12-28)
KeePassXC-Browser 1.10.5.1, unmodified, in Edge 159 on Windows 11, in a throw-away profile with test data. It was only run;
its source was not read. First against a small host around `kpz_browser::Session` that logs the messages, driven by scripts.

- **Right as it was:** key exchange and nonce increment (1), action and envelope (2), plain error replies (3, 4), our database hash (5), pairing, filling by the
  icon, saving a new login (New) and a changed one (Update, comes with the entry's `uuid`), locking from the popup, coming back after a lost connection.
- **Codes never worked.** `get-totp` comes with the entry's `uuid` and no `url`, which we refused with error 8. And the extension only offers a code when the
  login in the `get-logins` reply has a `totp` field. Now the reply carries `"totp": "1"` as a sign (it is never typed into a page; the
  code itself still needs its own question), and the site in the question is that of the page the login was given to (D47).
- **Generated passwords arrived as `[object Object]`** because of our extra `entries` list. The reply is now `password` alone (8).
- **`triggerUnlock: "true"`** stands beside `message` in `get-databasehash` when the user clicked the icon or a button, not when a page loaded. The
  apps for Windows and Mac bring the unlock window forward then.
- `get-database-groups` is asked before New; our "unknown action" answer is fine, the login is saved in the default group (10).
- A page with nothing but a code field shows no icon and sends nothing, whatever we answer. That is the extension.
- **A page loaded while everything was locked stays dead after the unlock**, however often its icon is clicked, until the app says `database-unlocked`.
  The apps for Windows and Mac now send it and `database-locked` to every browser that has asked something (D47). It makes the extension ask again at once.
- **Pair did nothing** when the database already had a pairing of that name, as with Edge on a second PC: the name was refused after the click, without a word.
  Now the second one is stored as "Microsoft Edge 2".
- **A cut connection costs clicks.** With the real Windows app: after a lock and unlock on a connection the app had closed, six clicks filled nothing.
  So a connection now outlives saves and locks on Windows and Linux too, and goes on with the database that is open then (D47).
- **"Asked by" said "cmd"**: Chrome and Edge start the proxy through `cmd.exe`. The program above the system's own `cmd.exe` is named now.
- **IDs and host name** are right: the name by running it, the IDs in the stores of Chrome, Edge and Firefox. The apps no longer warn about them.
- Still open: 6 (a pairing made by KeePassXC itself), Firefox and Chrome themselves, and everything on the Mac.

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
- **Proxy:** `keepasszero-proxy`, in `kpz-browser` (std only). Local Unix socket only (D1). Frames are the same on the socket as on stdio (4-byte native-order length + JSON, 1 MiB cap checked before allocation, both directions). Socket path: `--socket PATH`, else `KEEPASSZERO_BROWSER_SOCKET`, else computed from the build-time app group (superseded: the first design read a file next to the executable, which a signed app cannot write; see the Mac side section). Exit codes 0/1/2 (no path)/3 (cannot connect)/4 (not Unix)/5 (path too long); fixed stderr text without paths. Non-Unix builds only print "unsupported".
- **Not done:** the app side of the socket (listener, permissions 0600 in the group folder), the manifest install (BACKLOG spike), `get-database-groups`, the hand check.
- Extra dev-dependencies of `kpz-ffi` (tests only): `crypto_box`, `serde_json`, `base64`; `sha2` and `zeroize` are now normal dependencies of `kpz-ffi` (already in the workspace).

## Review note (orchestrator)

- **Socket-path file next to the proxy will not work as shipped.** A signed, sandboxed
  app cannot write into its own bundle (it would also break the signature), and
  browsers pass no arguments to a native-messaging host. Before the Mac wiring,
  replace option 3 with a location the proxy can compute itself: for example the
  app-group container path derived from a group identifier baked into the proxy at
  build time (from `Local.xcconfig`, never tracked), or read from the proxy's own
  embedded Info.plist. Keep `--socket` and the environment variable for tests.

## Mac side (third step): design and decisions
- **Socket path:** `<real home>/Library/Group Containers/<group>/kpz-b.sock`. The app asks the system for the group folder and gets the full path from the FFI (`browser_socket_path`, one copy of the file name and the 103-byte check); the proxy builds it from `HOME` (a sandboxed process's `HOME` is stripped back from `.../Library/Containers/<id>/Data`) and the group identifier compiled in from `KPZ_BROWSER_GROUP`. Too long: the proxy exits 5, the app shows "unavailable". `KPZ_BROWSER_GROUP` is `$(KPZ_APP_GROUP)` from `Local.xcconfig` only (empty in ad-hoc builds: proxy exit 2 without `--socket`/env, and the app says browser support needs a team-signed build). `--socket` and `KEEPASSZERO_BROWSER_SOCKET` stay for tests.
- **Listener:** POSIX socket on its own thread, `poll` with 200 ms ticks, file chmod 0600 before `listen`, `getpeereid` must equal our uid, a thread per client, frames as in `framing` (4-byte native-order length, 1 MiB cap before allocation). Created when the setting is on and removed on turn-off and quit.
- **Which database:** a connection is bound at accept time to the unlocked tab used last, else the first unlocked; none unlocked answers "database not opened". A connection outlives a lock: with each request after it, the bridge looks for the tab that is open now.
- **Questions:** sheets in the tab's window (`BrowserPromptSheet`), queued; the connection thread blocks on a semaphore (never the main thread); Escape, a turn-off, quit or two minutes without answer is a refusal. The app comes forward when a question arrives. Pairing asks for a name and shows the fingerprint.
- **FFI change (data-loss fix):** `lock-database` no longer locks the vault inside the FFI (that dropped unsaved edits, against rule 1). `BrowserHost.database_locked` became `lock_requested`; the app calls `lockSoon()` (save, then lock). The browser still gets "database not opened". Added `Vault.browser_associations()`, `Vault.revoke_browser_association(name, now)` and `browser_socket_path(container)`.
- **Manifest:** host name `org.keepassxc.keepassxc_browser` (same as KeePassXC's: installing replaces its file, the UI says so). Chrome family gets `allowed_origins`, Firefox `allowed_extensions` . The user picks the browser's `NativeMessagingHosts` folder or its parent (anything else refused); a read-write security-scoped bookmark is kept in the shared defaults, and `refreshManifests()` rewrites the files at launch so a moved app keeps working.
- **Proxy in the bundle:** `tools/embed-proxy.sh` from a Run Script phase (user-script sandboxing off for the app target): cargo per arch, lipo, `Contents/Helpers/keepasszero-proxy`, signed with the build identity and, with `KPZ_PROXY_ENTITLEMENTS`, sandboxed with the app group. Skipped signing when `CODE_SIGNING_ALLOWED=NO`.
- **Tests:** Rust 22+ (`socket.rs` path tests, proxy exit code 2, FFI revoke/list/socket path, lock request), KPZPlatform socket and manifest tests, KPZUI bridge tests (listener follows setting and is 0600, connection bound to the unlocked database and error reply on garbage, refusals by timeout/turn-off, answer paths) and snapshots (pairing, consent, Browser tab).
- **Not done:** `get-database-groups`, choosing the database per request, the hand checks above.

- The app target turns off Xcode user-script sandboxing (`ENABLE_USER_SCRIPT_SANDBOXING = NO`) so the "Embed browser proxy" phase can run cargo and write to `target/`. Revisit before release: declare input and output files and turn it back on if cargo can be pointed at a derived-data folder.

## Swift review fixes (browser edits, socket, prompts)
- Editor bookkeeping: dirtiness is read live (`DatabaseEditor.isDirty`, from `vault.revision() != savedRevision`) at lock, close, quit, save and merge; `mergeIn` compares the revision before the merge, `report.revision` and the revision at the decision point, so any browser edit around the merge stays unsaved. `BrowserGate` (per editor) refuses browser requests once a lock, close or quit starts saving (the bridge answers "Database not opened" and denies waiting prompts); the lock waits for requests already inside the vault and saves what they changed (up to three rounds) before `vault.lock()`. No FFI hook needed; a hook that lets the host veto `handle` per request would still be tidier than the Swift gate.
- Socket: peer pid via `LOCAL_PEERPID`; executable path must equal the bundled `Contents/Helpers/keepasszero-proxy`; in a team-signed app the peer must also satisfy the same team's Apple-anchored requirement (ad-hoc/unsigned builds: path only, a speed bump not a boundary). Limits: 8 clients, one open question per connection (a second drops the connection), 4 open questions overall, the app comes forward once for the first. The socket is bound in a private 0700 folder, chmod 0600, then renamed into place (no process-wide umask). `start()` refuses a live listener and removes only a stale file.
- Prompts show "Asked by <app>" (the proxy's parent process, else "Unknown process").
- Hand check addition: the peer check with the team-signed build (the proxy launched by Chrome/Firefox must pass the signature requirement; a sandboxed proxy path may differ if the system shows a translocated or resolved path).

## Security review fixes (A-E, H)
- **Match level:** browser fills, set-login updates and get-totp match at `MatchLevel::Host` (the consent names one host); `Domain` level leaked sibling subdomains' entries.
- **References:** `set-login` refuses `{REF:` (any case) in user name or password (error 17); `find_logins` returns the literal text of a field that holds `{REF:`, no resolution. Entries using references fill their placeholder text (documented limit; the "referenced entry also matches the site" refinement was not built).
- **get-totp:** (the `url` rule is replaced by D47) needs a non-empty page `url` (error 8); consent names that site; `BrowserApp::totp(url, uuid)` answers only for an entry matching the URL at Host level. `BrowserHost` callback signature unchanged (Totp's `site` is now filled, not empty).
- **Consent site:** `kpz_core::site_of` (same parser as the matcher); the old `site_of` split the authority at `/?#` only.
- **Session:** `verified` is name -> proven key, re-checked on every use against the live association (constant-time compare, plain loop, no new dependency); the nonce memory is kept across `change-public-keys` (chosen over rotating the host key: the replay window is what matters and rotation would break clients that reconnect with the same key pair).
- **Wiping:** the decrypted request map and the reply tree have every string zeroized after use. Remaining: serde_json parser and number/key strings, the `Login` copies inside `json!` are wiped, the OS socket buffers are not ours.

## Windows transport (D24; the UI is wired, see "Windows UI" below)
Code: `crates/browser/src/winpipe.rs` (named-pipe plumbing, the crate's only `unsafe`),
`winrelay.rs`, `keepasszero-proxy` on Windows; `crates/ffi/src/bin/windows/browser.rs` (pipe
server) and `browser_manifest.rs` (registry).
- **Pipe:** `\\.\pipe\keepasszero-browser-<first 8 bytes of SHA-256 of the user's SID, hex>`;
  the proxy and the app compute it the same way, so another user's pipe is never used. Proxy
  overrides for tests: `--pipe <name>`, `KEEPASSZERO_BROWSER_PIPE`. Exit codes as on Unix
  (0, 1, 2 = no pipe name, 3 = not listening); fixed stderr text. The proxy opens the pipe
  with identification-level impersonation only.
- **Server security:** DACL `D:P(A;;GA;;;<current user SID>)` (protected, one ACE: no
  Everyone, Authenticated Users, SYSTEM or administrators), `PIPE_REJECT_REMOTE_CLIENTS`,
  `FILE_FLAG_FIRST_PIPE_INSTANCE` on the first instance (a name already taken makes `start`
  fail with `AddrInUse`). I/O is overlapped, because one thread reads while another writes on
  the same handle (a synchronous pipe handle would serialise them).
- **Peer check:** `GetNamedPipeClientProcessId`, image path (`QueryFullProcessImageNameW`)
  canonically equal to `keepasszero-proxy.exe` next to the client executable, else disconnect
  before a `BrowserConnection` exists. A speed bump, not a boundary (same user, recycled
  process ids), like the Mac path check; no signature check (the GitHub exe is unsigned, D22).
  "Asked by" is the proxy's parent process (Toolhelp snapshot), file name without `.exe`,
  else "Unknown process".
- **Limits (as Mac):** 8 clients, 1 open question per connection (a second denies both and
  drops the client), 4 open questions overall, 1 MiB frames, 120 s without answer = refusal.
- **UI interface:** `PipeServer::start(ServerConfig)` / `stop()`; `ServerConfig::for_current_user(
  vault_provider, events)`. The UI gets `BrowserEvent`s on an `mpsc` channel: `Pairing` and
  `Consent` carry a `reply` sender (blocking the connection thread, never the UI thread; a
  dropped sender is a refusal), `SaveNeeded` and `LockRequested` need no answer (save, then
  lock: never drop an edit). Each event names the `database` (the vault the connection was
  bound to by `vault_provider`; without one, requests get "Database not opened" and a click sends `UnlockRequested`).
- **Registry:** per browser `HKCU\Software\<vendor>\NativeMessagingHosts\org.keepassxc.keepassxc_browser`
  (Chrome `Google\Chrome`, Chromium, Edge `Microsoft\Edge`, Brave `BraveSoftware\Brave-Browser`,
  Vivaldi, Firefox `Mozilla`); default value = manifest path under `%LOCALAPPDATA%\KeePassZero\`
  (`...chrome.json` for the Chrome family, `...firefox.json`). **It replaces KeePassXC's
  registration** (same host name): call `registration()` first; `Registration::Other(path)` means
  something else is registered and the UI must warn. `remove()` deletes only a registration that
  points at our manifest. The Vivaldi and Chromium keys are unverified guesses.
- **Tests (VM):** framing and error reply over a real pipe, oversized length drops the client,
  a different image path is refused with the vault provider never called, 8 clients then a 9th
  refused, name taken once, missing proxy, DACL read back (exactly one ACCESS_ALLOWED ACE: the
  user's SID), question limits and timeout, registry write/replace/remove under a test subkey,
  manifest JSON; `crates/browser/tests/winrelay.rs` runs the real proxy exe against a pipe.
- **Hand checks (owner, Windows 11):** Chrome, Edge and Firefox with the unmodified
  KeePassXC-Browser extension (pairing sheet, fill, save, one-time code); a machine with
  KeePassXC installed (warning, then replacement, and KeePassXC's own registration restored by its
  settings); extension ids and host name (shared with the Mac check); Brave, Vivaldi and Chromium
  keys; Chrome launching the proxy from the manifest path with spaces in it; the proxy found next
  to the client in the portable exe and in the MSIX package (the MSIX image path may be a
  virtualised or redirected one: re-check the peer comparison there).

## Windows UI (built; hand checks open)
Code: `browser_ui.rs` (hub with the one server, `Link` per window, question dialog, Browser
integration dialog), `browser_gate.rs` (portable: `Gate`, `pick`, `dirty`), small hooks in `ui.rs`
(`link`, `lock`, `finish_lock`, `tick` > `poll_browser`, `complete`, the three snapshot sites),
`settings.rs` (label), `saving::Flush`. User-facing description: `docs/WINDOWS.md` "Browser support".
- **Provider rule:** the unlocked window used last (stamp bumped at unlock, on input and while in
  front); locked windows and windows with a closed gate never answer; none = "Database not opened" until one is open.
  Bound with the first request. `VaultProvider` now returns `Binding { vault, gate }`; each event carries its gate.
- **Why connections were closed on a save** (no longer since 2026-12-28: `serve` binds again when its gate is retired): the Windows window never edits the visible vault; every
  save works on `edit_snapshot()` and the saved (or merged) vault *replaces* the visible one. A
  `BrowserConnection` is bound to one `Arc<Vault>`, so after a replacement it would answer "database
  not opened" forever. The window retires the old gate and `PipeServer::disconnect_gate` closes its
  clients; the extension reconnects (pairings live in the database). Not verified with the real extension.
- **Gate (mirror of `BrowserGate`):** `snapshot()` pauses the gate, waits up to 1.5 s for requests
  already inside (`wait_quiet`; waiting questions notice the pause within 200 ms and refuse), then
  snapshots and records the revision it held. `lock()` pauses first (`stop_requests`), also on close.
  Retired/paused gates answer the plain `Database not opened` error without calling the vault. If a
  request stays inside past 1.5 s the snapshot is refused (a UI save reports its usual failure; a
  flush is not retried for that revision).
- **Dirty:** `Link::is_dirty` = live `vault.revision()` against `snapped.or(clean)`; `clean` is the
  revision when the vault was opened or replaced by a save. `tick` calls `sync_browser` when no write,
  edit form or unlock is running; `SaveNeeded` is therefore only a nudge. Lock saves first when dirty
  (`flush_browser(true)`; skipped when the lock's own draft write already holds the changes).
- **Save path:** `saving::Flush` (new, in `saving.rs`): encrypt, stage a pending copy, `Revision::finish`
  with `Mode::Save` (replace only the identity this session read, verify the readback, on `Changed`
  merge with the disk copy through `merged_for_save` and write the merge). The merge keeps the local
  (browser) changes; a test merges a concurrent external group with a browser pairing item.
- **Not built:** revoke pairings from the UI (the FFI has `revoke_browser_association`), per-request
  database choice, `get-database-groups`.
- **Known limits:** requests during a save (about the KDF time) are refused; a save from the UI drops
  the browser connection.
- **Review fixes (wave 7):** (1) `complete()` no longer opens the old gate before the saved vault replaces
  the visible one (`Link::write_ended(replaced)`); (2) a snapshot that finds a request inside is
  `Snap::Busy` (gate stays paused, retried on the next tick for up to 20 s, never a lock or an
  `InMemory` failure); (3) `lock()` pauses, waits up to 5 s for requests inside (sweeping stale questions
  so their connections leave), checks the revision, flushes (a busy gate then stages a draft in
  Recover instead of dropping the edit) and checks once more before `finish_lock`; (4) the accept loop
  survives clients that connect and drop (`Err` resets the instance; only the stop event ends it;
  `WAIT_FAILED` is an error, not a stop); (5) the proxy checks that the pipe's server process runs as
  the current user; (6) the proxy ships in the portable download (`keepasszero-proxy-<version>-<arch>.exe`,
  found by name) and in each MSIX (`keepasszero-proxy.exe`). Still unverified: that a browser can start
  an executable inside `WindowsApps` (an app execution alias may be needed).
- **MSIX (not verifiable here):** the image path reported for a process started from an MSIX is the real
  path under `C:\Program Files\WindowsApps\...`, so the peer check should hold. Real risks: the package
  now holds `keepasszero-proxy.exe` (package.ps1 stages it), but whether a browser may start an
  executable under `WindowsApps` is unchecked, and HKCU and
  `%LOCALAPPDATA%` writes of a packaged app are virtualised, so Install would register nothing the
  browser can see unless `unvirtualizedResources` and write virtualisation off are set in the manifest.
  Hand check in `docs/WINDOWS-MANUAL-TESTS.md`.
- **Tests (VM):** `browser_gate` (rule, gate, dirty), `browser` (gate refusal, paused question,
  disconnect), `browser_ui` (provider, dirty, snapshot waiting, event routing, settings start/stop and
  messages, install/remove under a test registry root, dialog default Deny and abort, pairing name),
  `ui` native (fake client pairs, consent, saves a login that survives reopen; denied changes nothing;
  closed gate answers "not opened", lock saves a browser edit and merges with an external change;
  frontmost rule over real windows).
- **Hand checks:** see `docs/WINDOWS-MANUAL-TESTS.md` "Browser support".

