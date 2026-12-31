# Windows release (D22)

Goal: ship the Windows client with 1.0 through the Microsoft Store (MSIX, signed by the
Store) and as a setup program and portable executables with `SHA256SUMS` on GitHub Releases.

Done when: a Store submission passed certification, and a GitHub release holds both
executables and `SHA256SUMS`. Every step below needs the owner's word; no agent registers
accounts, submits, tags or publishes.

How the artifacts are built: [WINDOWS.md](../WINDOWS.md#packaging).
`tools/windows/package.ps1` makes `dist/` (portable exe and the `vaultbadger-proxy-<version>-<arch>.exe`
beside it, `vaultbadger-setup-<version>-<arch>.exe`, `LICENSE.md` and `THIRD-PARTY-NOTICES.md` as separate files, and `SHA256SUMS` listing
all of them) and `dist/store/` (MSIX per architecture, optional bundle; each MSIX also carries
`LICENSE.md` and `THIRD-PARTY-NOTICES.md` beside `VaultBadger.exe`). The `windows-package.yml` workflow does the same
on `v*` tags and manual runs. Its artifact includes only matching packages, executables,
notices and checksums from `dist/`.

## Before either release

- [ ] Windows hand checks from [WINDOWS-MANUAL-TESTS.md](../WINDOWS-MANUAL-TESTS.md) pass
      on x64 and on ARM64 (the Store package is the one people will run).
- [ ] Version in the workspace `Cargo.toml` is the release version; CHANGELOG entry written.
- [ ] `THIRD-PARTY-NOTICES.md` matches the dependency graph again if `Cargo.lock` changed
      since its "Reconciled on" date (`cargo tree -e normal` per artifact and target), and
      `cargo deny check` and `cargo audit` are clean or each finding is recorded in `deny.toml`.
- [ ] A packaged build from a clean checkout started and unlocked the demo database.
- [ ] Check the actual release files against `SHA256SUMS`. Inspect both clients and
      proxies for private paths and debug references. Keep Store identity metadata
      and packages out of the portable downloads.

- [ ] Edition checks (D25), on a test machine with synthetic data
  - install the portable edition first, then the Store edition, and on a clean machine
    the other way round; each opens and saves the same database, and each change is
    visible to the other;
  - the Store edition shows browser support as unavailable, and the portable edition's
    browser support still works with the Store edition installed;
  - Windows Hello set up in both editions; turning it off in one leaves the other working;
  - uninstall the Store edition: the database is unchanged (compare its SHA-256), and the
    portable edition's settings and backups are still there.

## Microsoft Store checklist (owner)

- [ ] Partner Center developer account (individual or company; the owner's registration
      and fee).
- [ ] Reserve **VaultBadger – KeePass & KDBX** ([store metadata](../../packaging/STORES.md)).
- [ ] Copy the **Product identity** values (Package/Identity/Name, Package/Identity/Publisher,
      Publisher display name) into an untracked `packaging/windows/store-identity.local.json`
      (`Name`, `Publisher`, `PublisherDisplayName`) or the `KPZ_MSIX_*` variables. They are
      never committed.
- [ ] Build with the identity: `tools/windows/package.ps1 -Bundle`; upload
      `dist/store/VaultBadger-<version>.msixbundle` (or the per-architecture `.msix` files).
- [ ] Age rating questionnaire (no user-generated content, no network, no purchases).
- [ ] Privacy policy URL: the app collects, stores and sends nothing (D1). The policy text
      says exactly that. The URL is the website's privacy page, `<site address>privacy.html`
      (`site/privacy.html`, docs/WEBSITE.md), once the owner has set up GitHub Pages.
- [ ] Store listing: text from [listing/description.md](../../packaging/windows/listing/description.md),
      keeping its "Store version" paragraph (D25: no browser support, app data inside the
      package and removed on uninstall); category (Utilities & tools or Productivity), screenshots
      from the demo database only (metadata stripped; check window titles, taskbar and file
      dialogs for paths and names), the license (PolyForm Noncommercial 1.0.0).
- [ ] Declare the `runFullTrust` restricted capability with its justification (a classic
      desktop app packaged as MSIX).
- [ ] Submit for certification; fix findings; publish when it passes.

## GitHub release checklist (owner)

- [ ] Tag `v<version>` on the release commit (the owner pushes the tag).
- [ ] Wait for the `Windows package` workflow; download `vaultbadger-windows-dist`.
- [ ] Check the hashes with `Get-FileHash` against `SHA256SUMS`.
- [ ] Attach `vaultbadger-setup-<version>-{x64,arm64}.exe`,
      its identical `keepasszero-setup-<version>-{x64,arm64}.exe` copies for older updaters,
      `vaultbadger-windows-<version>-{x64,arm64}.exe`,
      `vaultbadger-proxy-<version>-{x64,arm64}.exe`, `LICENSE.md`, `THIRD-PARTY-NOTICES.md` and
      `SHA256SUMS` (the plain exe stays a single-file download; the two notice files are
      separate assets, listed in `SHA256SUMS`). Do not attach the MSIX files (Store only).
- [ ] Release notes: what is new, the SmartScreen warning and how to verify the hash,
      Store link, how each edition is updated (D46), and which edition to choose.
- [ ] **Then** offer it to installed copies ([how](../WINDOWS.md#updates)): sign `update.txt` with the owner's key from the files that were
      published, and put it on the `gh-pages` branch beside the pages. Name the release and the newest test version if both are to be offered. Fetch it from the live
      site and check it with `kpz-release show`. Last, let an installed older version update itself. Taking the file back withdraws
      the offer.
- [ ] Download page: `site/download.html` fills in the version and links from the
      release by itself (refresh the independent Pages branch after publication); check
      the page afterwards. Its text mirrors
      [listing/download-page.md](../../packaging/windows/listing/download-page.md).
