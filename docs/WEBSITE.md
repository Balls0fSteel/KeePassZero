# Website

The project website is plain static HTML in `site/`, deployed by GitHub Pages from this
repository by `.github/workflows/pages.yml`. English only for now.

## What it holds

| File | Content |
|---|---|
| `site/index.html` | What KeePassZero is; status "before 1.0", no dates |
| `site/download.html` | Mac (Mac App Store, not released yet, D21); Windows edition table (D25), the newest release's files, `Get-FileHash` check, SmartScreen note |
| `site/privacy.html` | The app collects and sends nothing (D1); the site sets no cookies; GitHub hosts it. This is the Store listings' privacy policy URL |
| `site/support.html` | Mac beta installation, safe troubleshooting, TestFlight feedback and GitHub Issues |
| `site/donate.html` | Optional donations, separate from product support |
| `site/404.html` | Not-found page (links are made root-relative at build time) |
| `site/css/style.css`, `site/img/` | One stylesheet (light and dark); the Mac app icon's PNGs (no metadata) |
| `site/partials/` | Header and footer, inserted into every page |
| `site/build.py`, `site/test_build.py` | The build and its unit tests (standard library only) |

No external requests: no CDN, fonts, analytics or scripts. The pages work without JavaScript.
Edition facts on the download page come from D22 and D25; keep them in step with
`packaging/windows/listing/description.md`.

## Placeholders and releases

Tracked files hold no account name and no site URL. `build.py` fills `{{REPO}}`,
`{{REPO_URL}}`, `{{SITE_URL}}`, `{{RELEASES_URL}}` from `GITHUB_REPOSITORY` (set by
Actions) or `--repo owner/name`, and `{{VERSION}}`. In `download.html` the block between
`<!-- build:release -->` and `<!-- /build:release -->` is replaced with the newest
non-draft release's `keepasszero-windows-<v>-{x64,arm64}.exe`,
`keepasszero-proxy-<v>-{x64,arm64}.exe` and `SHA256SUMS` links, read from the GitHub
releases API with the workflow token. With no release it shows "No release yet" and links
the releases page. Only `https://github.com/` asset URLs are used. A placeholder left
unfilled, a broken local link or malformed HTML fails the build.

## Build and preview locally

Activate a Python virtual environment and use a placeholder repository name.

```
python -m unittest discover -s site -v
python site/build.py --offline --repo example/KeePassZero
open -g _site/index.html
```

`--offline` skips the API; `--releases-json FILE` feeds a saved API answer. `_site/` is not tracked.

## One-time setup by the owner

Nothing deploys until the owner pushes to a public repository.

1. The repository must be public (free GitHub Pages).
2. Settings > Pages > Build and deployment > Source: **GitHub Actions**.
3. Settings > Environments > `github-pages` > Deployment branches and tags: allow `main`
   and add the tag rule `v*` (release events run on the release's tag).
4. Run the `Pages` workflow once (Actions > Pages > Run workflow). The site address is
   shown in the deploy job and in Settings > Pages.
5. Check the deployed pages before setting listing links. Use the GitHub Pages root for
   marketing, `privacy.html` for the privacy policy and `support.html` for user help.
   Before public submission, add approved public contact details to the support page
   per [Apple’s support URL requirements](https://developer.apple.com/help/app-store-connect/reference/app-information/platform-version-information/).
   Review purchase disclosures again if the app enables purchases.

The site then rebuilds on pushes to `main` that touch `site/`, and when a release is
published, edited or deleted.
