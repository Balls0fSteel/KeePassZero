#!/usr/bin/env python3
"""Builds the VaultBadger website into _site/ (docs/WEBSITE.md). Standard library only.

    python3 site/build.py --offline --repo example/VaultBadger     # local preview, no network
    GITHUB_REPOSITORY=owner/name GITHUB_TOKEN=... python3 site/build.py   # as the workflow does

The donation links are fixed. This script fills repository and site placeholders:
{{REPO}} owner/name, {{REPO_URL}}, {{SITE_URL}} (with trailing slash), {{RELEASES_URL}},
{{WINDOWS_EXAMPLE}} (x64 portable filename), {{HEADER}} and {{FOOTER}} (site/partials).
The block <!-- build:release -->...<!-- /build:release --> of download.html is replaced by the
newest desktop release's Windows files, read from the GitHub releases API. Any placeholder
left over fails the build.
"""
from __future__ import annotations

import argparse
import html
import json
import os
import re
import shutil
import sys
import urllib.request
from html.parser import HTMLParser
from pathlib import Path

SITE = Path(__file__).resolve().parent
PUBLIC_FILES = (
    "index.html", "download.html", "privacy.html", "support.html", "donate.html", "404.html",
    "css/style.css", "img/favicon.png", "img/icon-128.png", "img/icon-512.png",
)
ASSET_RE = re.compile(r"^(?:vaultbadger|keepasszero)-(setup|windows|proxy)-(.+)-(x64|arm64)\.exe$")
PLACEHOLDER_RE = re.compile(r"\{\{[^}]*\}\}")
BLOCK_RE = re.compile(r"<!-- build:release -->.*?<!-- /build:release -->", re.S)
REPO_RE = re.compile(r"^[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+$")


class BuildError(Exception):
    pass


def urls(repo: str) -> dict:
    if not REPO_RE.match(repo):
        raise BuildError(f"repository must look like owner/name, got {repo!r}")
    owner, name = repo.split("/")
    host = f"https://{owner.lower()}.github.io/"
    site = host if name.lower() == f"{owner.lower()}.github.io" else f"{host}{name}/"
    return {
        "REPO": repo,
        "REPO_URL": f"https://github.com/{repo}",
        "SITE_URL": site,
        "RELEASES_URL": f"https://github.com/{repo}/releases",
    }


def fetch_releases(repo: str, token: str | None) -> list:
    req = urllib.request.Request(
        f"https://api.github.com/repos/{repo}/releases?per_page=30",
        headers={"Accept": "application/vnd.github+json", "User-Agent": "site-build"},
    )
    if token:
        req.add_header("Authorization", f"Bearer {token}")
    with urllib.request.urlopen(req, timeout=30) as r:  # noqa: S310 (fixed https URL)
        return json.load(r)


def pick_release(releases: list) -> dict | None:
    """Skip platform-specific releases when selecting the Windows downloads."""
    for rel in releases:
        tag = rel.get("tag_name")
        if tag and not rel.get("draft") and not tag.startswith(("browser-preview-", "android-")):
            return rel
    return None


def release_block(release: dict | None, releases_url: str) -> tuple[str, str]:
    """Return release links and the matching filename for the PowerShell example."""
    if release is None:
        return (f'<p><strong>No release yet.</strong> See the <a href="{releases_url}">'
                "releases page</a> on GitHub.</p>", "vaultbadger-windows-&lt;version&gt;-x64.exe")
    tag = release["tag_name"]
    version = tag[1:] if tag[:1] in "vV" else tag
    links = {}
    for a in release.get("assets", []):
        name = a.get("name", "")
        url = a.get("browser_download_url", "")
        if name == "SHA256SUMS" or ASSET_RE.match(name):
            if url.startswith("https://github.com/"):
                links[name] = url
    example = f"vaultbadger-windows-{version}-x64.exe"
    rows = []
    for arch, label in (("x64", "Most PCs (x64)"), ("arm64", "ARM PCs (arm64)")):
        parts = []
        for kind in ("setup", "windows", "proxy"):
            # New setups also have an identical compatibility copy for old updaters.
            # Offer only the branded download. Releases through Beta 6 have just the old name.
            for prefix in ("vaultbadger", "keepasszero"):
                name = f"{prefix}-{kind}-{version}-{arch}.exe"
                if name in links:
                    if (kind, arch) == ("windows", "x64"):
                        example = name
                    parts.append(f'<a href="{html.escape(links[name])}">{html.escape(name)}</a>')
                    break
        if parts:
            rows.append(f"<li>{label}: " + ", ".join(parts) + "</li>")
    if "SHA256SUMS" in links:
        rows.append(f'<li><a href="{html.escape(links["SHA256SUMS"])}">SHA256SUMS</a></li>')
    page = html.escape(release.get("html_url") or releases_url)
    pre = " (pre-release)" if release.get("prerelease") else ""
    out = f'<p>Newest release: <a href="{page}">{html.escape(tag)}</a>{pre}.</p>'
    if rows:
        out += "\n<ul>\n" + "\n".join(rows) + "\n</ul>"
    else:
        out += "\n<p>This release has no Windows files attached.</p>"
    return out, html.escape(example)


def render(text: str, values: dict, header: str, footer: str, page: str,
           block: str, example: str) -> str:
    if page == "download.html":
        text = BLOCK_RE.sub(lambda _m: block, text)
    text = text.replace("{{HEADER}}", header).replace("{{FOOTER}}", footer)
    for key, val in {**values, "WINDOWS_EXAMPLE": example}.items():
        text = text.replace("{{" + key + "}}", val)
    # mark the current page in the navigation
    text = re.sub(r'(<nav [^>]*>.*?)<a href="%s">' % re.escape(page),
                  r'\1<a href="%s" aria-current="page">' % page, text, count=1, flags=re.S)
    if page == "404.html":
        # served at any path: make local references root-relative
        prefix = "/" + values["SITE_URL"].split("/", 3)[3]
        text = re.sub(r'(href|src)="(?!https?:|#|/|mailto:)([^"]*)"',
                      lambda m: f'{m.group(1)}="{prefix}{m.group(2)}"', text)
    left = PLACEHOLDER_RE.findall(text)
    if left:
        raise BuildError(f"{page}: unfilled placeholder {left[0]}")
    return text


def build(out: Path, repo: str, releases: list | None) -> None:
    # Local drafts and metadata must never enter a Pages deployment.
    for name in (*PUBLIC_FILES, "partials/header.html", "partials/footer.html"):
        src = SITE / name
        if not src.is_file() or src.resolve() != src:
            raise BuildError(f"Missing or linked site input: {name}")
    values = urls(repo)
    header = (SITE / "partials/header.html").read_text(encoding="utf-8")
    footer = (SITE / "partials/footer.html").read_text(encoding="utf-8")
    block, example = release_block(pick_release(releases or []), values["RELEASES_URL"])
    if out.exists():
        shutil.rmtree(out)
    out.mkdir(parents=True)
    for name in PUBLIC_FILES:
        src = SITE / name
        rel = Path(name)
        dst = out / rel
        dst.parent.mkdir(parents=True, exist_ok=True)
        if src.suffix == ".html":
            dst.write_text(render(src.read_text(encoding="utf-8"), values, header, footer,
                                  rel.name, block, example), encoding="utf-8")
        else:
            shutil.copyfile(src, dst)
    (out / ".nojekyll").write_text("", encoding="utf-8")
    check_links(out)


class _Refs(HTMLParser):
    def __init__(self):
        super().__init__()
        self.refs, self.ids, self.stack, self.errors = [], set(), [], []

    def handle_starttag(self, tag, attrs):
        a = dict(attrs)
        if "id" in a:
            self.ids.add(a["id"])
        for k in ("href", "src"):
            if k in a:
                self.refs.append(a[k])
        if tag not in ("meta", "link", "img", "br", "hr", "input"):
            self.stack.append(tag)

    def handle_endtag(self, tag):
        if tag in ("meta", "link", "img", "br", "hr", "input"):
            return
        if not self.stack or self.stack[-1] != tag:
            self.errors.append(f"unexpected </{tag}>")
        else:
            self.stack.pop()


def check_links(out: Path, strict_404: bool = True) -> None:
    """Every page is well-formed and every local link, image and #anchor resolves."""
    pages = {}
    for p in out.glob("*.html"):
        parser = _Refs()
        parser.feed(p.read_text(encoding="utf-8"))
        if parser.errors or parser.stack:
            raise BuildError(f"{p.name}: malformed HTML {parser.errors or parser.stack}")
        pages[p.name] = parser
    for name, parser in pages.items():
        for ref in parser.refs:
            if ref.startswith(("https://", "mailto:")):
                continue
            if ref.startswith("http:"):
                raise BuildError(f"{name}: insecure link {ref}")
            if name == "404.html" and ref.startswith("/"):
                continue
            target, _, frag = ref.partition("#")
            if target and not (out / target).is_file():
                raise BuildError(f"{name}: broken link {ref}")
            if frag and target.endswith(".html") or (frag and not target):
                ids = pages[target or name].ids
                if frag not in ids:
                    raise BuildError(f"{name}: missing anchor {ref}")


def main(argv=None) -> int:
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("--repo", default=os.environ.get("GITHUB_REPOSITORY"),
                    help="owner/name (default: $GITHUB_REPOSITORY)")
    ap.add_argument("--out", default="_site")
    ap.add_argument("--offline", action="store_true", help="do not call the GitHub API")
    ap.add_argument("--releases-json", help="read releases from this saved API answer")
    args = ap.parse_args(argv)
    if not args.repo:
        ap.error("no repository: pass --repo owner/name or set GITHUB_REPOSITORY")
    try:
        if args.releases_json:
            releases = json.loads(Path(args.releases_json).read_text(encoding="utf-8"))
        elif args.offline:
            releases = []
        else:
            releases = fetch_releases(args.repo, os.environ.get("GITHUB_TOKEN"))
        build(Path(args.out), args.repo, releases)
    except (BuildError, OSError, ValueError) as e:
        print(f"build failed: {e}", file=sys.stderr)
        return 1
    print(f"wrote {args.out}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
