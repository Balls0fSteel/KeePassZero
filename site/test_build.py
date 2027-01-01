import json
import shutil
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

import build

REL = [
    {"tag_name": "v9.9.9", "draft": True, "assets": []},
    {"tag_name": "v1.2.3", "draft": False, "prerelease": False,
     "html_url": "https://github.com/o/n/releases/tag/v1.2.3",
     "assets": [{"name": n, "browser_download_url": f"https://github.com/o/n/releases/download/v1.2.3/{n}"}
                for n in ("vaultbadger-setup-1.2.3-x64.exe", "vaultbadger-setup-1.2.3-arm64.exe",
                          "vaultbadger-windows-1.2.3-x64.exe", "vaultbadger-proxy-1.2.3-x64.exe",
                          "vaultbadger-windows-1.2.3-arm64.exe", "vaultbadger-proxy-1.2.3-arm64.exe",
                          "SHA256SUMS", "other.msix")]},
]


def built(releases):
    d = tempfile.TemporaryDirectory()
    out = Path(d.name) / "_site"
    build.build(out, "example/VaultBadger", releases)
    return d, out


class Tests(unittest.TestCase):
    def test_platform_previews_do_not_replace_the_desktop_release(self):
        for tag in ("browser-preview-1", "android-v1.0.0-beta.8"):
            preview = {"tag_name": tag, "draft": False, "prerelease": True, "assets": []}
            self.assertEqual(build.pick_release([preview, *REL]), REL[1])

    def test_only_reviewed_files_are_published(self):
        with tempfile.TemporaryDirectory() as d:
            root = Path(d).resolve()
            site = root / "site"
            out = root / "out"
            for name in (*build.PUBLIC_FILES, "partials/header.html", "partials/footer.html"):
                (site / name).parent.mkdir(parents=True, exist_ok=True)
                shutil.copyfile(build.SITE / name, site / name)
            (site / "draft.html").write_text("draft")
            (site / "img/extra.png").write_bytes(b"draft")
            with patch.object(build, "SITE", site):
                build.build(out, "example/VaultBadger", [])
                self.assertEqual({p.relative_to(out).as_posix() for p in out.rglob("*") if p.is_file()},
                                 {*build.PUBLIC_FILES, ".nojekyll"})

    def test_linked_inputs_are_refused(self):
        with tempfile.TemporaryDirectory() as d:
            root = Path(d).resolve()
            (root / "index.html").symlink_to(build.SITE / "index.html")
            with patch.object(build, "SITE", root), self.assertRaisesRegex(build.BuildError, "index.html"):
                build.build(root / "out", "example/VaultBadger", [])

    def test_urls(self):
        u = build.urls("Ann/Proj")
        self.assertEqual(u["SITE_URL"], "https://ann.github.io/Proj/")
        self.assertEqual(build.urls("ann/ann.github.io")["SITE_URL"], "https://ann.github.io/")
        with self.assertRaises(build.BuildError):
            build.urls("nonsense")

    def test_no_release(self):
        d, out = built([])
        page = (out / "download.html").read_text()
        self.assertIn("No release yet", page)
        self.assertIn("vaultbadger-windows-&lt;version&gt;-x64.exe -Algorithm", page)
        self.assertIn("https://github.com/example/VaultBadger/releases", page)
        self.assertNotIn("{{", page)
        d.cleanup()

    def test_release_links_skip_drafts_and_unknown_files(self):
        d, out = built(REL)
        page = (out / "download.html").read_text()
        self.assertIn("v1.2.3", page)
        self.assertNotIn("9.9.9", page)
        self.assertIn("releases/download/v1.2.3/vaultbadger-proxy-1.2.3-arm64.exe", page)
        self.assertIn("releases/download/v1.2.3/SHA256SUMS", page)
        self.assertNotIn("other.msix", page)
        self.assertIn("vaultbadger-windows-1.2.3-x64.exe -Algorithm", page)
        d.cleanup()

    def test_beta_downloads_and_platforms(self):
        releases = json.loads(json.dumps(REL).replace("1.2.3", "1.0.0-beta.1"))
        releases[1]["prerelease"] = True
        d, out = built(releases)
        self.addCleanup(d.cleanup)
        page = (out / "download.html").read_text()
        self.assertIn("v1.0.0-beta.1</a> (pre-release)", page)
        for kind in ("setup", "windows", "proxy"):
            for arch in ("x64", "arm64"):
                self.assertIn(f"/vaultbadger-{kind}-1.0.0-beta.1-{arch}.exe", page)
        self.assertIn("SHA256SUMS", page)
        self.assertIn("TestFlight", page)
        self.assertIn("no official Linux binaries", page)
        self.assertNotIn("No release yet", page)

    def test_pre_rename_downloads_and_checksum_example(self):
        old = json.loads(json.dumps(REL).replace("vaultbadger-", "keepasszero-"))
        d, out = built(old)
        self.addCleanup(d.cleanup)
        page = (out / "download.html").read_text()
        self.assertIn("keepasszero-windows-1.2.3-x64.exe -Algorithm", page)
        self.assertIn("/keepasszero-setup-1.2.3-arm64.exe", page)
        self.assertIn("VaultBadger", page)

    def test_do_not_list_compatibility_setups_twice(self):
        releases = json.loads(json.dumps(REL))
        assets = releases[1]["assets"]
        aliases = json.loads(json.dumps(assets[:2]).replace("vaultbadger-", "keepasszero-"))
        assets[:0] = aliases
        block, _ = build.release_block(releases[1], "https://github.com/o/n/releases")
        self.assertNotIn("keepasszero-setup-", block)
        self.assertIn("vaultbadger-setup-1.2.3-x64.exe", block)
        self.assertIn("vaultbadger-setup-1.2.3-arm64.exe", block)

    def test_search_title_and_app_brand(self):
        d, out = built([])
        self.addCleanup(d.cleanup)
        home = (out / "index.html").read_text()
        self.assertIn("<title>VaultBadger – Free KeePass Password Manager for KDBX Files</title>", home)
        self.assertIn("<h1>VaultBadger</h1>", home)
        self.assertIn('rel="canonical" href="https://example.github.io/VaultBadger/"', home)

    def test_foreign_asset_urls_are_dropped(self):
        rel = [{"tag_name": "v1.0.0", "assets": [
            {"name": "SHA256SUMS", "browser_download_url": "https://evil.example/SHA256SUMS"}]}]
        block, _ = build.release_block(build.pick_release(rel), "https://github.com/o/n/releases")
        self.assertNotIn("evil", block)

    def test_all_pages_no_placeholders_and_nav(self):
        d, out = built([])
        for name in ("index.html", "download.html", "privacy.html", "support.html", "donate.html", "404.html"):
            text = (out / name).read_text()
            self.assertNotIn("{{", text)
            self.assertNotIn("<script", text)
        support = (out / "support.html").read_text()
        self.assertIn('href="support.html" aria-current="page">Support</a>', support)
        self.assertIn('href="donate.html">Donate</a>', support)
        self.assertIn('href="https://github.com/example/VaultBadger/issues"', support)
        self.assertIn('href="download.html" aria-current="page"', (out / "download.html").read_text())
        self.assertIn('href="/VaultBadger/css/style.css"', (out / "404.html").read_text())
        self.assertTrue((out / ".nojekyll").exists())
        d.cleanup()

    def test_public_pages_exclude_contact_addresses(self):
        d, out = built([])
        self.addCleanup(d.cleanup)
        for path in out.rglob("*.html"):
            text = path.read_text().lower()
            self.assertNotIn("mailto:", text, path.name)
            self.assertNotRegex(text, r"[a-z0-9._%+-]+@[a-z0-9.-]+\.[a-z]{2,}", path.name)

    def test_unfilled_placeholder_fails(self):
        with self.assertRaises(build.BuildError):
            build.render("<p>{{NOPE}}</p>", build.urls("a/b"), "", "", "x.html", "", "1")

    def test_broken_link_fails(self):
        d = tempfile.TemporaryDirectory()
        (Path(d.name) / "a.html").write_text('<p><a href="missing.html">x</a></p>')
        with self.assertRaises(build.BuildError):
            build.check_links(Path(d.name))
        d.cleanup()

    def test_no_external_requests(self):
        d, out = built(REL)
        import re
        for p in out.glob("*.html"):
            text = p.read_text()
            # nothing is loaded from another site
            self.assertEqual(re.findall(r'src="(https?://[^"]+)"', text), [], p.name)
            # links go only to these places (the PayPal link is the Support page's donation link)
            for url in re.findall(r'href="(https?://[^"]+)"', text):
                self.assertTrue(url.startswith(("https://github.com/", "https://docs.github.com/",
                                                  "https://www.paypal.com/ncp/payment/",
                                                  "https://example.github.io/VaultBadger/")), url)
        d.cleanup()


if __name__ == "__main__":
    unittest.main()
