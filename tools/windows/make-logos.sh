#!/bin/sh
# Regenerates the MSIX logo PNGs from the Mac app icon (macOS only, uses sips).
# Run from the repository root; the output is committed.
set -eu
src=apple/App-macOS/Assets.xcassets/AppIcon.appiconset/Vault-512x512-2x.png
out=packaging/windows/Assets
mkdir -p "$out"
for spec in Square44x44Logo:44 Square150x150Logo:150 StoreLogo:50; do
  sips -z "${spec#*:}" "${spec#*:}" "$src" --out "$out/${spec%%:*}.png" >/dev/null
done
sips -z 150 150 "$src" --out "$out/Wide310x150Logo.png" >/dev/null
sips -p 150 310 --padColor 081630 "$out/Wide310x150Logo.png" >/dev/null
# Strip text chunks and profiles that could carry machine details.
for f in "$out"/*.png; do sips -d profile "$f" >/dev/null 2>&1 || true; done
