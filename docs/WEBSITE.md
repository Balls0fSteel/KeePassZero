# Website

The project website is plain static HTML in `site/`, published on GitHub Pages from the
root of the independent `gh-pages` branch. English only for now.

## What it holds

| File | Content |
|---|---|
| `site/index.html` | What VaultBadger is; beta status and platform availability |
| `site/download.html` | Apple TestFlight, Linux source, the newest release's files, `Get-FileHash` check, SmartScreen note |
| `site/privacy.html` | The app collects and sends us nothing (D1), and what the Android and iPhone apps do with cloud storage (D35-D37, D39); the site sets no cookies; GitHub hosts it. This is the Store listings' privacy policy URL |
| `site/support.html` | Apple beta installation, safe troubleshooting, TestFlight feedback and GitHub Issues |
| `site/donate.html` | Optional donations, separate from product support |
| `site/404.html` | Not-found page (links are made root-relative at build time) |
| `site/css/style.css`, `site/img/` | One stylesheet (light and dark); VaultBadger icon PNGs (no metadata) |
| `update.txt` | Not in `site/`: the signed list of Windows versions (D46). It is made for a release and exists only on `gh-pages`, see below |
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
Actions) or `--repo owner/name`, and `{{WINDOWS_EXAMPLE}}` (the x64 portable
filename for the checksum example). In `download.html` the block between
`<!-- build:release -->` and `<!-- /build:release -->` is replaced with the newest
non-draft release's `vaultbadger-setup-<v>-{x64,arm64}.exe`, `vaultbadger-windows-<v>-{x64,arm64}.exe`,
`vaultbadger-proxy-<v>-{x64,arm64}.exe` and `SHA256SUMS` links, read from the GitHub
releases API or a reviewed JSON file. With no release it shows "No release yet" and links
the releases page. Only `https://github.com/` asset URLs are used. A placeholder left
unfilled, a broken local link or malformed HTML fails the build.
Older releases use the `keepasszero-` prefix. When both prefixes are present, the
builder prefers `vaultbadger-` and hides the duplicate setup downloads. The Android
links and Linux tag refer to the tested beta and change with the release notes.

## Build and preview locally

Activate a Python virtual environment and use a placeholder repository name.

```
python -m unittest discover -s site -v
python site/build.py --offline --repo example/VaultBadger
open -g _site/index.html
```

`--offline` skips the API; `--releases-json FILE` feeds a saved API answer. `_site/` is not tracked.

## Website-only publication

The [live pages](https://balls0fsteel.github.io/KeePassZero/download.html)
offer Beta 6. The signed update list covers both Windows architectures.

The beta site has its own branch history. Never merge application source into it.
The workflow checks the site without deploying. For an approved release,
save the public releases API response outside the tracked tree, verify the tag
and asset list, and pass it to the builder with `--releases-json FILE`
and `--repo owner/name`, using the published repository's actual owner and name.
The public project path is still `/KeePassZero/`. Check the root-relative links
on `404.html` against that path. Use `--offline` only for local previews.

In a separate
`gh-pages` worktree, refresh only the six rendered HTML pages, CSS and three PNGs.
Keep the existing Jekyll front matter and use `{{ site.github.repository_url }}`
and `{{ '/' | absolute_url }}` for the public URLs. Keep the donation page under
`site/donate.html` with permalink `/donate.html`. Leave Jekyll enabled. The commit hook
looks for `tools/privacy-check.sh`, which this branch lacks: put an untracked copy there
for the commit and remove it afterwards. Review the
rendered diff and every outgoing commit before pushing only `gh-pages`. Check the
Pages deployment commit and live HTTPS links, including the privacy and support pages.

**The update list.** Installed Windows copies read `update.txt` at the root of the site. Refreshing the pages must keep it. A new one is signed on the owner's
computer after the GitHub release is out ([steps](work/windows-release.md#github-release-checklist-owner)) and added as it is: it has
no front matter, and a changed byte makes every copy refuse it. Git must not change its line endings.

The Mac draft uses the Pages root for marketing, `privacy.html` for the policy and
`support.html` for help. TestFlight uses the same marketing and privacy URLs.
The support page uses GitHub Issues and TestFlight feedback. Keep contact addresses
and distributor details out of the public repository. Before submission, verify
[Apple’s support URL requirements](https://developer.apple.com/help/app-store-connect/reference/app-information/platform-version-information/)
and arrange an appropriate contact route outside GitHub if needed.
