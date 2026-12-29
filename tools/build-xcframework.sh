#!/usr/bin/env bash
# Build KPZCoreFFI.xcframework and the Swift bindings for the KPZCore package (D7).
#
#   tools/build-xcframework.sh             macOS (arm64 + x86_64), iOS device, iOS simulator
#   tools/build-xcframework.sh --mac-only  macOS slices only, for quick iteration
#
# Builds `kpz-ffi` as a release static library per Apple target, merges the two macOS
# slices with `lipo`, generates the Swift file, C header and module map with the
# workspace's own `uniffi-bindgen-swift` (no global tool), and assembles the XCFramework.
# Outputs (both untracked):
#   apple/Packages/KPZCore/KPZCoreFFI.xcframework
#   apple/Packages/KPZCore/Sources/KPZCore/Generated/KPZCore.swift
# Needs Xcode and the Rust targets listed below (`rustup target add ...`).

set -euo pipefail

mac_only=0
for arg in "$@"; do
    case "$arg" in
        --mac-only) mac_only=1 ;;
        -h | --help)
            sed -n '2,13p' "$0" | sed 's/^# \{0,1\}//'
            exit 0
            ;;
        *)
            echo "unknown option: $arg (try --help)" >&2
            exit 2
            ;;
    esac
done

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$root"

package="apple/Packages/KPZCore"
xcframework="$package/KPZCoreFFI.xcframework"
generated="$package/Sources/KPZCore/Generated"
target_dir="${CARGO_TARGET_DIR:-target}"
work="$target_dir/xcframework"
lib="libkpz_ffi.a"

mac_targets=(aarch64-apple-darwin x86_64-apple-darwin)
ios_targets=(aarch64-apple-ios aarch64-apple-ios-sim)
targets=("${mac_targets[@]}")
if [[ $mac_only -eq 0 ]]; then
    targets+=("${ios_targets[@]}")
fi

# Match the package's minimum systems (D9) so the linker does not warn about newer objects.
export MACOSX_DEPLOYMENT_TARGET=26.0
export IPHONEOS_DEPLOYMENT_TARGET=26.0
export CARGO_INCREMENTAL=0

installed="$(rustup target list --installed)"
for t in "${targets[@]}"; do
    if ! grep -qx "$t" <<<"$installed"; then
        echo "missing Rust target $t: rustup target add $t" >&2
        exit 1
    fi
done

start=$SECONDS

(
    source tools/apple-release-flags.sh
    for t in "${targets[@]}"; do
        echo "==> kpz-ffi for $t"
        nice -n 19 cargo build --quiet --package kpz-ffi --lib --release --target "$t"
    done
)

echo "==> Swift bindings"
nice -n 19 cargo build --quiet --package kpz-ffi --features bindgen --bin uniffi-bindgen-swift
rm -rf "$work"
mkdir -p "$work/headers" "$work/swift" "$work/macos"
nice -n 19 "$target_dir/debug/uniffi-bindgen-swift" \
    --swift-sources --headers --modulemap \
    --module-name KPZCoreFFI --modulemap-filename module.modulemap \
    "$target_dir/${mac_targets[0]}/release/$lib" "$work/swift"
mv "$work/swift/KPZCoreFFI.h" "$work/swift/module.modulemap" "$work/headers/"

echo "==> XCFramework"
lipo -create \
    "$target_dir/${mac_targets[0]}/release/$lib" \
    "$target_dir/${mac_targets[1]}/release/$lib" \
    -output "$work/macos/$lib"
args=(-library "$work/macos/$lib" -headers "$work/headers")
if [[ $mac_only -eq 0 ]]; then
    for t in "${ios_targets[@]}"; do
        args+=(-library "$target_dir/$t/release/$lib" -headers "$work/headers")
    done
fi
rm -rf "$xcframework"
nice -n 19 xcodebuild -create-xcframework "${args[@]}" -output "$xcframework" >/dev/null

mkdir -p "$generated"
cp "$work/swift/KPZCore.swift" "$generated/KPZCore.swift"

echo "==> done in $((SECONDS - start)) s: $xcframework ($(du -sh "$xcframework" | cut -f1))"
