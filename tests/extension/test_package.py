"""Check the real store artifacts without uploading either one."""

import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
import zipfile


ROOT = Path(__file__).resolve().parents[2]


class PackageTests(unittest.TestCase):
    def build(self, flag):
        with tempfile.TemporaryDirectory() as out:
            subprocess.run([sys.executable, ROOT / "tools/package-extension.py", flag, "--out", out],
                           check=True, capture_output=True)
            with zipfile.ZipFile(next(Path(out).glob("*.zip"))) as archive:
                files = set(archive.namelist())
                self.assertIn("platform.js", files)
                self.assertTrue(all(not name.startswith(("extension/", ".")) for name in files))
                manifest = json.loads(archive.read("manifest.json"))
                self.assertNotIn("key", manifest)
                self.assertNotIn("host_permissions", manifest)
                self.assertEqual(manifest["incognito"], "not_allowed")
                return manifest

    def test_firefox_matches_windows(self):
        manifest = self.build("--firefox")
        settings = manifest["browser_specific_settings"]["gecko"]
        native = (ROOT / "crates/ffi/src/desktop/browser_manifest.rs").read_text()
        self.assertIn(f'VAULTBADGER_FIREFOX_ID: &str = "{settings["id"]}"', native)
        self.assertGreaterEqual(int(settings["strict_min_version"].split(".")[0]), 153)
        self.assertIn("authenticationInfo", settings["data_collection_permissions"]["required"])
        self.assertNotIn("storage", manifest["permissions"])
        self.assertEqual(manifest["background"], {"scripts": ["worker.js"], "type": "module"})

    def test_chromium_uses_service_worker(self):
        manifest = self.build("--store")
        self.assertIn("storage", manifest["permissions"])
        self.assertNotIn("browser_specific_settings", manifest)
        self.assertEqual(manifest["background"], {"service_worker": "worker.js", "type": "module"})
