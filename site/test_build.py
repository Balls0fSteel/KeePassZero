import json
import tempfile
import unittest
from pathlib import Path

import build

REL = [
    {"tag_name": "v9.9.9", "draft": True, "assets": []},
    {"tag_name": "v1.2.3", "draft": False, "prerelease": False,
     "html_url": "https://github.com/o/n/releases/tag/v1.2.3",
     "assets": [{"name": n, "browser_download_url": f"https://github.com/o/n/releases/download/v1.2.3/{n}"}
                for n in ("keepasszero-windows-1.2.3-x64.exe", "keepasszero-proxy-1.2.3-x64.exe",
                          "keepasszero-windows-1.2.3-arm64.exe", "keepasszero-proxy-1.2.3-arm64.exe",
                          "SHA256SUMS", "other.msix")]},
]


def built(releases):
    d = tempfile.TemporaryDirectory()
    out = Path(d.name) / "_site"
    build.build(out, "example/KeePassZero", releases)
    return d, out


class Tests(unittest.TestCase):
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
        self.assertIn("https://github.com/example/KeePassZero/releases", page)
        self.assertNotIn("{{", page)
        d.cleanup()

    def test_release_links_skip_drafts_and_unknown_files(self):
        d, out = built(REL)
        page = (out / "download.html").read_text()
        self.assertIn("v1.2.3", page)
        self.assertNotIn("9.9.9", page)
        self.assertIn("releases/download/v1.2.3/keepasszero-proxy-1.2.3-arm64.exe", page)
        self.assertIn("releases/download/v1.2.3/SHA256SUMS", page)
        self.assertNotIn("other.msix", page)
        self.assertIn("keepasszero-windows-1.2.3-x64.exe -Algorithm", page)
        d.cleanup()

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
        self.assertIn('href="https://github.com/example/KeePassZero/issues"', support)
        self.assertIn('href="download.html" aria-current="page"', (out / "download.html").read_text())
        self.assertIn('href="/KeePassZero/css/style.css"', (out / "404.html").read_text())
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
                                                  "https://example.github.io/KeePassZero/")), url)
        d.cleanup()


if __name__ == "__main__":
    unittest.main()
