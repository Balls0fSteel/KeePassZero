# Download page: Windows section (draft)

**The download page now lives in `site/download.html`** (docs/WEBSITE.md), which fills in
the version and links from the newest GitHub release. This file stays as the Store-facing
reference of the same text; keep the two in step. Nothing here is published by itself.

## Which Windows download?

There are two Windows versions of KeePassZero. Both open the same databases.

| | Portable (GitHub) | Microsoft Store |
|---|---|---|
| Browser extension (KeePassXC-Browser) | Yes | **No** |
| Updates | Download each new release yourself | Automatic |
| First start | Windows SmartScreen warns, because the file is not signed | No warning |
| Settings, Windows Hello, backups and drafts | In your user folder; kept if you delete the app | Inside the app; **removed when you uninstall it** |
| Your databases | Anywhere you choose | Anywhere you choose |

Choose the Store version if you do not need the browser extension and want automatic
updates. Choose the portable version if you want your browser to fill in passwords.

You can install both. Each keeps its own settings and Windows Hello, so set them up in
each. Both can open and save the same database safely.

## Portable download

For each release there are two files per kind of PC. Both go in the same folder:

- `keepasszero-windows-<version>-x64.exe` and `keepasszero-proxy-<version>-x64.exe`: most
  PCs.
- `keepasszero-windows-<version>-arm64.exe` and `keepasszero-proxy-<version>-arm64.exe`:
  PCs with an ARM processor, such as Snapdragon.
- `LICENSE.md` and `THIRD-PARTY-NOTICES.md`: the licence and the notices for the software
  KeePassZero includes.
- `SHA256SUMS`: the fingerprints of all the files above.

The proxy is only needed for the browser extension. KeePassZero runs without it.

### Check your download

In PowerShell, in the download folder:

```powershell
Get-FileHash .\keepasszero-windows-<version>-x64.exe -Algorithm SHA256
```

The long number it prints must match the line for that file in `SHA256SUMS`. If it does
not, delete the file and download it again.

### The SmartScreen warning

The portable files are not code-signed, so on first start Windows may say "Windows
protected your PC". If the hash matched, choose **More info**, then **Run anyway**. The
Store version does not show this warning.
