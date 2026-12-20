# Website

The project website is plain static HTML in `site/`, published on GitHub Pages from the
root of the independent `gh-pages` branch. English only for now.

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

Only the donation page carries approved account links. Add any new public asset to
`PUBLIC_FILES` in `site/build.py` after reviewing it, including its metadata.
The build ignores other files and refuses symlinks in its inputs.
`build.py` fills `{{REPO}}`,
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

## Website-only publication

The beta site has its own branch history. The remote default branch holds the licence
only. Keep application changes local until separately authorized for publication.

For an approved update, build offline with the placeholder above. In a separate
`gh-pages` worktree, refresh only the six rendered HTML pages, CSS and three PNGs.
Keep the existing Jekyll front matter and use `{{ site.github.repository_url }}`
and `{{ '/' | absolute_url }}` for the public URLs. Keep the donation page under
`site/donate.html` with permalink `/donate.html`. Leave Jekyll enabled. Review the
rendered diff and every outgoing commit before pushing only `gh-pages`. Check the
Pages deployment commit and live HTTPS links, including the privacy and support pages.

The Mac draft uses the Pages root for marketing, `privacy.html` for the policy and
`support.html` for help. TestFlight uses the same marketing and privacy URLs.
The support page uses GitHub Issues and TestFlight feedback. Keep contact addresses
and distributor details out of the public repository. Before submission, verify
[Apple’s support URL requirements](https://developer.apple.com/help/app-store-connect/reference/app-information/platform-version-information/)
and arrange an appropriate contact route outside GitHub if needed.

## Future automation

After separate approval to publish the app source and workflow, switching Pages to
GitHub Actions would enable `.github/workflows/pages.yml`. Allow `main` and tags
matching `v*` in the Pages deployment environment and verify a manual run first.
Recheck the beta language and purchase disclosures before public release.
