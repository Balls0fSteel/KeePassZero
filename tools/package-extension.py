"""Package the store upload, unpacked development ZIP or Windows companion."""

import argparse
import hashlib
import json
from pathlib import Path
import tomllib
import zipfile

ROOT = Path(__file__).resolve().parents[1]
EXT = ROOT / "extension"
FILES = (
    "manifest.json", "panel.html", "panel.css", "panel.js", "worker.js", "native.js",
    "platform.js", "sites.js", "fields.js", "bridge.js", "webauthn.js", "vendor/nacl-fast.js",
    "vendor/TweetNaCl-LICENSE.txt", "icons/16.png", "icons/32.png", "icons/64.png", "icons/128.png",
)


def firefox_manifest(manifest):
    del manifest["minimum_chrome_version"]
    manifest["background"] = {"scripts": ["worker.js"], "type": "module"}
    manifest["permissions"].remove("storage")
    manifest["description"] = (
        "Fill and save logins, fill one-time codes and use passkeys with the "
        "VaultBadger Windows desktop app. Requires the Windows browser preview."
    )
    manifest["browser_specific_settings"] = {
        "gecko": {
            "id": "{0c3791a1-0e91-4bc4-a1ec-d54ea33f198b}",
            # First version with documentIds for scripting and runtime messages.
            "strict_min_version": "153.0",
            # Mozilla counts transmission to the local native app.
            "data_collection_permissions": {
                "required": ["authenticationInfo", "personallyIdentifyingInfo",
                             "browsingActivity", "websiteContent"]
            }
        }
    }


def package(out, windows=None, store=False, firefox=False):
    manifest = json.loads((EXT / "manifest.json").read_bytes())
    version = manifest["version"]
    out.mkdir(parents=True, exist_ok=True)
    if store or firefox:
        # The Chromium public key pins the ID for local builds only.
        del manifest["key"]
        if firefox:
            firefox_manifest(manifest)
        upload = {name: EXT / name for name in FILES}
        upload["manifest.json"] = (json.dumps(manifest, indent=2) + "\n").encode()
        if firefox:
            upload["LICENSE.txt"] = ROOT / "LICENSE.md"
        channel = "firefox" if firefox else "chrome-store"
        archive(out / f"vaultbadger-{version}-{channel}.zip", upload)
        return
    files = {"extension/" + name: EXT / name for name in FILES}
    files["START-HERE.md"] = ROOT / "docs/EXTENSION.md"
    for name in ("LICENSE.md", "THIRD-PARTY-NOTICES.md"):
        files[name] = ROOT / name
    name = f"vaultbadger-extension-{version}-preview"
    if not windows:
        archive(out / f"{name}.zip", files)
        return
    with (ROOT / "Cargo.toml").open("rb") as f:
        app = tomllib.load(f)["workspace"]["package"]["version"]
    sums = {}
    for line in (windows / "SHA256SUMS").read_text(encoding="utf-8-sig").splitlines():
        digest, filename = line.split("  ", 1)
        sums[filename] = digest
    for arch in ("x64", "arm64"):
        # Store users install from the listing. Never put an unpacked copy next to the app.
        bundle = {k: v for k, v in files.items() if not k.startswith("extension/")}
        bundle["TweetNaCl-LICENSE.txt"] = EXT / "vendor/TweetNaCl-LICENSE.txt"
        for kind in ("windows", "proxy"):
            filename = f"vaultbadger-{kind}-{app}-{arch}.exe"
            path = windows / filename
            if hashlib.sha256(path.read_bytes()).hexdigest() != sums.get(filename):
                raise ValueError(f"Unverified executable {filename}")
            bundle[filename] = path
        archive(out / f"{name}-windows-{arch}.zip", bundle)


def archive(dest, files):
    # Explicit file list, fixed metadata and no developer paths or hidden files.
    with zipfile.ZipFile(dest, "w") as z:
        for name, source in sorted(files.items()):
            info = zipfile.ZipInfo(name)
            info.create_system = 3
            info.external_attr = 0o100644 << 16
            data = source if isinstance(source, bytes) else source.read_bytes()
            z.writestr(info, data, compress_type=zipfile.ZIP_DEFLATED)
    print(hashlib.sha256(dest.read_bytes()).hexdigest(), dest.name, sep="  ")


if __name__ == "__main__":
    args = argparse.ArgumentParser(description=__doc__)
    mode = args.add_mutually_exclusive_group()
    mode.add_argument("--windows", type=Path, help="dist from tools/windows/package.ps1")
    mode.add_argument("--store", action="store_true", help="extension-only Chrome Web Store upload")
    mode.add_argument("--firefox", action="store_true", help="Firefox Add-ons upload")
    args.add_argument("--out", type=Path, default=ROOT / "dist/extension")
    options = args.parse_args()
    package(options.out, options.windows, options.store, options.firefox)
