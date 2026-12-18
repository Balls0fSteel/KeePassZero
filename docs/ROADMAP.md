# Roadmap

Milestones to 1.0 on the Mac and, since D22, on Windows (the Windows gaps are listed in
[road-to-1.0](work/road-to-1.0.md)). Numbers stay stable. Each milestone gets a work file in
`docs/work/` when it starts. A milestone is done when its criteria hold, its tests pass and
its hand checks are recorded. Order may change; the engine comes before any UI.

## M0: Foundation (done)

The design documents, repository rules and privacy guard.

## M1: Engine, read

[Work file](work/m1-engine-read.md).

- Cargo workspace, toolchain pin, lints, CI.
- `kpz-kdbx`: read KDBX 3.1 and 4.x; all ciphers, KDFs and key-file forms; typed errors.
- `kpz-core`: read-only model (groups, entries, history, attachments, icons, tags, custom data).
- `kpz-cli`: `kpz info`, `kpz ls`, `kpz show`.
- Fixture corpus with manifest; fuzz targets for every parser.

**Done when:** every fixture opens and matches its manifest; wrong keys and damaged files
give the right errors; differential tests against the `keepass` crate pass; fuzzing runs
clean for an agreed time.

## M2: Engine, write and merge

- Lossless KDBX 4.1 writer (D4); upgrade from 3.1.
- Edit commands with history and recycle bin; create a database; change credentials and KDF.
- Merge (D11). `kpz-store`: verified atomic save, backups, change detection.
- `kpz` gains create, edit, merge, verify.
- Security review of the engine, recorded in `docs/`.

**Done when:** round-trip and property tests pass on the whole corpus; `keepassxc-cli` in
CI reads what we write and we read what it writes; a save interrupted at any step leaves
the original file intact; the review's findings are fixed or listed.

## M3: Core services and FFI

- Search; field references and placeholders; password generator and strength estimate.
- TOTP in each convention; URL matching with the public-suffix list.
- `kpz-ffi` surface (D7); `tools/build-xcframework.sh`; `KPZCore` Swift package.

**Done when:** a Swift test opens a fixture through the XCFramework, lists entries, reveals
a field and gets a correct one-time code; no secret appears in any snapshot type.

## M4: Mac app, read

- Xcode project, packages, sandbox, `Local.xcconfig` scheme (D10).
- Welcome view, open, unlock (password, key file), tabs (D8), three-column layout, search,
  copy with clipboard rules, lock and auto-lock (D12), settings.
- Quick unlock with Touch ID (D13).

**Done when:** a daily user of another KeePass app can open their databases read-only in
tabs and do everything they do from the keyboard; hand checks for Touch ID, sleep and
screen-lock locking are recorded; VoiceOver reaches every control.

## M5: Mac app, edit

- Entry and group editing, generator, attachments, custom icons, tags, history view.
- Create database; database settings; auto-save; safe save through file coordination;
  external-change merge and its UI; backups.
- Undo for edits and moves.

**Done when:** two devices editing one file in iCloud Drive converge without loss (hand
check); every injected save failure leaves the original intact and the user informed; the
app is used daily by the owner on a real database with backups on.

## M6: AutoFill extension

- Credential-provider extension: passwords, one-time codes, passkeys (create and sign in).
- Extension unlock inside its memory limit (quick-unlock design finalised).
- Opt-in identity store with its explanation and passkey registration. The Mac extension
  cannot save new passwords. Browser login saving belongs to M8.

**Done when:** fill works in Safari and in a third-party app for all three credential
kinds; a passkey made here signs in from KeePassXC and the other way round; the memory
limit is measured and documented.

## M7: Hardware keys

- `kpz-hwkey` challenge-response; Mac transport (D15); unlock and save flows with a key.

**Done when:** a database KeePassXC protects with a YubiKey opens and saves here and still
opens there (hand check with a real key); without a key the tests use a software fake.

## M8: Browser support

- `kpz-browser` protocol and `keepasszero-proxy` (D16); pairing, revocation, per-site consent.
- Installing the native-messaging manifest from inside the sandbox.

**Done when:** the unmodified KeePassXC-Browser extension fills and saves logins in Chrome
and Firefox against KeePassZero (hand check), and a browser paired with KeePassXC on the
same database keeps working.

## M9: 1.0 hardening and release

- Whole-app security review; accessibility pass; performance on the large database.
- String catalogs complete; user documentation; `THIRD-PARTY-NOTICES.md` complete.
- TestFlight clean install and upgrade, Mac App Store release (D21), app icon and artwork.
- Windows: Microsoft Store MSIX and a portable executable with `SHA256SUMS` on GitHub
  Releases (D22); Windows Hello quick unlock (D23).

**Done when:** the release checklist written in this milestone passes and the owner says ship.

## After 1.0

iPhone and iPad app first, then the ideas in [BACKLOG.md](BACKLOG.md): Auto-Type, menu-bar
search, importers and exporters, reports, SSH agent, and frontends for other platforms.
