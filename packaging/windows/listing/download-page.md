# Download page: Windows section (draft)

**The download page now lives in `site/download.html`** (docs/WEBSITE.md), which fills in
the version and links from the newest GitHub release. This file stays as the Store-facing
reference of the same text; keep the two in step. Nothing here is published by itself.

## Which Windows download?

There are three. All open the same databases.

| | Setup program (GitHub) | Portable (GitHub) | Microsoft Store |
|---|---|---|---|
| Browser extension (KeePassXC-Browser) | Yes | Yes | **No** |
| Updates | Offered by the app, after asking | Download each new release yourself | Automatic |
| First start | SmartScreen warns about the setup, because it is not signed | SmartScreen warns, for the same reason | No warning |
| Settings, Windows Hello, backups and drafts | In your user folder; backups and drafts are kept when you uninstall | In your user folder; kept if you delete the app | Inside the app; **removed when you uninstall it** |
| Your databases | Anywhere you choose | Anywhere you choose | Anywhere you choose |

Choose the Store version if you do not need the browser extension and want automatic
updates. Choose the setup program if you want your browser to fill in passwords, and the portable version
if you do not want to install anything.

The Store version can be used beside the others. It keeps its own settings and Windows Hello, so set them up in
each. Both can open and save the same database safely.

## Setup program

`vaultbadger-setup-<version>-x64.exe` for most PCs, `vaultbadger-setup-<version>-arm64.exe` for PCs with an ARM
processor. It needs no administrator unless you install for all users.

## Portable download

For each release there are two files per kind of PC. Both go in the same folder:

- `vaultbadger-windows-<version>-x64.exe` and `vaultbadger-proxy-<version>-x64.exe`: most
  PCs.
- `vaultbadger-windows-<version>-arm64.exe` and `vaultbadger-proxy-<version>-arm64.exe`:
  PCs with an ARM processor, such as Snapdragon.
- `LICENSE.md` and `THIRD-PARTY-NOTICES.md`: the licence and the notices for the software
  VaultBadger includes.
- `SHA256SUMS`: the fingerprints of all the files above.

The proxy is only needed for the browser extension. VaultBadger runs without it.

### Check your download

In PowerShell, in the download folder:

```powershell
Get-FileHash .\vaultbadger-windows-<version>-x64.exe -Algorithm SHA256
```

The long number it prints must match the line for that file in `SHA256SUMS`. If it does
not, delete the file and download it again.

### The SmartScreen warning

The setup program and the portable files are not code-signed, so on first start Windows may say "Windows
protected your PC". If the hash matched, choose **More info**, then **Run anyway**. The
Store version does not show this warning.
