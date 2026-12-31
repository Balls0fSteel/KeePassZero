# VaultBadger store listings

Use **VaultBadger – KeePass & KDBX** in all three stores. Keep **VaultBadger** on
the device, with **VaultBadger Offline** for the separate Android download.

| Listing | English metadata | Artwork |
|---|---|---|
| Mac and iPhone App Store | [Name](apple/en-US/name.txt) and [subtitle](apple/en-US/subtitle.txt) | App icons in the two Xcode asset catalogs |
| Google Play | [Title](google-play/en-US/title.txt) and [short description](google-play/en-US/short-description.txt) | [512 × 512 icon](google-play/icon.png) |
| Microsoft Store | [Product name and description](windows/listing/description.md) and [package manifest](windows/AppxManifest.xml) | [Package logos](windows/Assets/) |

Update the existing records where available. Keep the application IDs and signing
identities used by installed builds. Check the titles against the fields above
before submission with `python tools/check-brand.py`. Store metadata changes
need a separate publication step.

## When publishing the rename

- Use **VaultBadger** for the public consent screens on Microsoft, Google and
  [Dropbox](../docs/work/dropbox-approval.md). Keep the existing clients,
  redirect URLs and signing certificates.
- Use the [README](../README.md) introduction for the GitHub description.
  Use the VaultBadger [website paths](../docs/WEBSITE.md) for all listings.
  Windows users through Beta 6 need a manual upgrade after the rename.
- Keep the former name on the download page while it links to older builds.
  For the first new release, verify both [setup filenames](../docs/WINDOWS.md#setup-program)
  point to identical files on each architecture.

## Badger artwork

The transparent mascot is available as a [scalable SVG](mascot.svg) and a
[1024 × 1024 PNG](mascot.png). It shares the platform icons’ vector drawing.
From the repository root on macOS, regenerate the assets with
`swift tools/render-icons.swift` then `python tools/windows/make-icon.py`
in the project's Python environment with Pillow. The second command also
renders the Windows setup illustration from the same artwork.
