#!/usr/bin/env bash
# Build the Rust core for the Android app and generate its Kotlin bindings (D7, D34).
#
#   tools/build-android.sh               arm64-v8a, armeabi-v7a and x86_64
#   tools/build-android.sh --arm64-only  arm64 phones and the emulator on Apple Silicon
#
# Outputs (both untracked):
#   android/core/src/main/jniLibs/<abi>/libkpz_ffi.so
#   android/core/src/main/kotlin-generated/
# Needs the NDK (r28 or newer, for 16 KB pages): ANDROID_NDK_HOME, or an `ndk` folder in
# ANDROID_HOME or in the `sdk.dir` of android/local.properties. Needs the Rust targets
# listed below (`rustup target add ...`).

set -euo pipefail

abis=(arm64-v8a armeabi-v7a x86_64)
for arg in "$@"; do
    case "$arg" in
        --arm64-only) abis=(arm64-v8a) ;;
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
api=28 # minSdk of the app

ndk="${ANDROID_NDK_HOME:-}"
if [[ -z $ndk ]]; then
    sdk="${ANDROID_HOME:-}"
    if [[ -z $sdk && -f android/local.properties ]]; then
        sdk="$(sed -n 's/^sdk\.dir=//p' android/local.properties)"
    fi
    if [[ -n $sdk && -d $sdk/ndk ]]; then
        ndk="$sdk/ndk/$(ls "$sdk/ndk" | sort -V | tail -1)"
    fi
fi
bin="$(echo "$ndk"/toolchains/llvm/prebuilt/*/bin)"
if [[ ! -x $bin/llvm-strip ]]; then
    echo "Android NDK not found: set ANDROID_NDK_HOME" >&2
    exit 1
fi

target_for() {
    case "$1" in
        arm64-v8a) echo aarch64-linux-android ;;
        armeabi-v7a) echo armv7-linux-androideabi ;;
        x86_64) echo x86_64-linux-android ;;
    esac
}

export CARGO_INCREMENTAL=0
out="android/core/src/main/jniLibs"
target_dir="${CARGO_TARGET_DIR:-target}"
start=$SECONDS
rm -rf "$out" # the libraries of an earlier run, also of dropped ABIs
for abi in "${abis[@]}"; do
    target="$(target_for "$abi")"
    clang="$bin/${target/armv7-/armv7a-}$api-clang"
    env_name="$(echo "$target" | tr 'a-z-' 'A-Z_')"
    echo "==> kpz-ffi for $abi"
    # Private source paths stay out of the library.
    env "CARGO_TARGET_${env_name}_LINKER=$clang" \
        "CARGO_TARGET_${env_name}_RUSTFLAGS=-C link-arg=-Wl,-z,max-page-size=16384 --remap-path-prefix=$root=/src --remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}=/cargo --remap-path-prefix=${RUSTUP_HOME:-$HOME/.rustup}=/rustup" \
        nice -n 19 cargo rustc --quiet --package kpz-ffi --lib --crate-type cdylib --release --target "$target"
    mkdir -p "$out/$abi"
    "$bin/llvm-strip" --strip-unneeded -o "$out/$abi/libkpz_ffi.so" "$target_dir/$target/release/libkpz_ffi.so"
done

echo "==> Kotlin bindings"
generated="android/core/src/main/kotlin-generated"
nice -n 19 cargo build --quiet --package kpz-ffi --features bindgen --bin uniffi-bindgen
rm -rf "$generated"
# From the unstripped library: it holds the interface description.
nice -n 19 "$target_dir/debug/uniffi-bindgen" generate --language kotlin --no-format \
    --config crates/ffi/uniffi-android.toml \
    --library "$target_dir/$(target_for "${abis[0]}")/release/libkpz_ffi.so" --out-dir "$generated"
echo "==> done in $((SECONDS - start)) s"
du -h "$out"/*/*.so
