#!/usr/bin/env bash
# Build the browser proxy (`vaultbadger-proxy`, crate kpz-browser) and put it into the app
# bundle at Contents/Helpers/. Run by the "Embed browser proxy" build phase of the Mac app
# (apple/VaultBadger.xcodeproj); Xcode supplies the environment (ARCHS, CONFIGURATION,
# TARGET_BUILD_DIR, CONTENTS_FOLDER_PATH, signing settings).
#
# - The app group is compiled into the proxy as KPZ_BROWSER_GROUP (from Local.xcconfig, never
#   tracked) so the proxy can find the app's socket in the group container by itself.
# - A universal binary when ARCHS has both; Rust targets come from rustup.
# - Signed with the build's identity (hardened runtime) unless signing is off; with
#   KPZ_PROXY_ENTITLEMENTS set it is sandboxed with the app group. $(KPZ_APP_GROUP) in that
#   file is replaced here.
# - The build phase has user script sandboxing off (cargo writes to target/).
#
# Can be run by hand for a quick check: SRCROOT=apple ARCHS=arm64 CONFIGURATION=Debug \
#   TARGET_BUILD_DIR=/tmp/out CONTENTS_FOLDER_PATH=App.app/Contents tools/embed-proxy.sh

set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$root"
export PATH="$HOME/.cargo/bin:/opt/homebrew/bin:$PATH"
export CARGO_INCREMENTAL=0
export KPZ_BROWSER_GROUP="${KPZ_BROWSER_GROUP:-}"

profile_flag=()
profile_dir=debug
if [[ "${CONFIGURATION:-Debug}" == "Release" ]]; then
    source tools/apple-release-flags.sh
    profile_flag=(--release)
    profile_dir=release
fi

archs="${ARCHS:-$(uname -m)}"
binaries=()
for arch in $archs; do
    case "$arch" in
        arm64) triple=aarch64-apple-darwin ;;
        x86_64) triple=x86_64-apple-darwin ;;
        *) echo "embed-proxy: unsupported architecture $arch" >&2; exit 1 ;;
    esac
    nice -n 19 cargo build --quiet --package kpz-browser --bin vaultbadger-proxy \
        ${profile_flag[@]+"${profile_flag[@]}"} --target "$triple"
    binaries+=("${CARGO_TARGET_DIR:-target}/$triple/$profile_dir/vaultbadger-proxy")
done

dest="${TARGET_BUILD_DIR:?}/${CONTENTS_FOLDER_PATH:?}/Helpers"
mkdir -p "$dest"
rm -f "$dest/vaultbadger-proxy"
if [[ ${#binaries[@]} -gt 1 ]]; then
    lipo -create "${binaries[@]}" -output "$dest/vaultbadger-proxy"
else
    cp "${binaries[0]}" "$dest/vaultbadger-proxy"
fi

if [[ "${CODE_SIGNING_ALLOWED:-YES}" == "YES" && -n "${EXPANDED_CODE_SIGN_IDENTITY:-}" ]]; then
    sign=(--force --sign "$EXPANDED_CODE_SIGN_IDENTITY" --options runtime
        --identifier "${BUNDLE_ID_PREFIX:-org.example.keepasszero}.proxy")
    tmp=""
    if [[ -n "${KPZ_PROXY_ENTITLEMENTS:-}" ]]; then
        tmp="$(mktemp)"
        sed "s|\$(KPZ_APP_GROUP)|${KPZ_APP_GROUP:-}|g" "${SRCROOT:-apple}/$KPZ_PROXY_ENTITLEMENTS" >"$tmp"
        sign+=(--entitlements "$tmp")
    fi
    codesign "${sign[@]}" "$dest/vaultbadger-proxy"
    [[ -z "$tmp" ]] || rm -f "$tmp"
fi
echo "embedded $dest/vaultbadger-proxy"
