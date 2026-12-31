"""Check the store title against the device and package display names."""
from pathlib import Path
import plistlib
import xml.etree.ElementTree as ET

ROOT = Path(__file__).resolve().parents[1]
NAME = "VaultBadger"
TITLE = "VaultBadger – KeePass & KDBX"


def check(path: str, actual: str | None, expected: str) -> None:
    if actual != expected:
        raise SystemExit(f"{path}: expected {expected!r}, got {actual!r}")


def main() -> None:
    for path in ("packaging/apple/en-US/name.txt", "packaging/google-play/en-US/title.txt"):
        check(path, (ROOT / path).read_text(encoding="utf-8").rstrip("\n"), TITLE)
    path = "packaging/windows/listing/description.md"
    listing = (ROOT / path).read_text(encoding="utf-8")
    check(path, listing.partition("## Product name\n\n")[2].split("\n")[0], TITLE)
    path = "packaging/windows/AppxManifest.xml"
    manifest = ET.parse(ROOT / path)
    check(path, manifest.findtext("{*}Properties/{*}DisplayName"), TITLE)
    check(path, manifest.find(".//{*}VisualElements").get("DisplayName"), NAME)

    for file, suffix in (("PhoneInfo", ""), ("PhoneAutoFillInfo", " AutoFill")):
        path = f"apple/Config/{file}.plist"
        info = plistlib.loads((ROOT / path).read_bytes())
        check(path, info["CFBundleDisplayName"], NAME + suffix)
    path = "android/fill/src/main/res/values/fill_strings.xml"
    check(path, ET.parse(ROOT / path).findtext("string[@name='fill_app_name']"), NAME)
    for edition, suffix in (("online", ""), ("offline", " Offline")):
        path = f"android/app/src/{edition}/res/values/strings.xml"
        strings = ET.parse(ROOT / path)
        check(path, strings.findtext("string[@name='app_name']"), NAME + suffix)
        if edition == "offline":
            check(path, strings.findtext("string[@name='fill_app_name']"), NAME + suffix)
    path = "packaging/linux/org.vaultbadger.VaultBadger.desktop"
    desktop = (ROOT / path).read_text(encoding="utf-8")
    check(path, desktop.partition("\nName=")[2].split("\n")[0], NAME)
    print("Store titles and launcher names match.")


if __name__ == "__main__":
    main()
