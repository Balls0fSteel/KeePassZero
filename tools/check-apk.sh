#!/usr/bin/env bash
# Checks a finished Android package: no surprising permission (INTERNET is for :cloud, D35),
# only processors our core is built for, 16 KB page alignment, no debug or private leftovers.
#
#   tools/check-apk.sh target/android/app/outputs/apk/release/app-release.apk
set -euo pipefail
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
apk="${1:?apk}"
sdk="${ANDROID_HOME:-$(sed -n 's/^sdk\.dir=//p' "$root/android/local.properties")}"
tools="$(ls -d "$sdk"/build-tools/* | sort -V | tail -1)"
bad() { echo "check-apk: $*" >&2; exit 1; }

allowed='INTERNET|CAMERA|HIDE_OVERLAY_WINDOWS|USE_BIOMETRIC|USE_FINGERPRINT'
extra="$("$tools/aapt2" dump permissions "$apk" | sed -n "s/^uses-permission: name='\([^']*\)'.*/\1/p" |
    grep -vE "^android\.permission\.($allowed)$|\.DYNAMIC_RECEIVER_NOT_EXPORTED_PERMISSION$" || true)"
[[ -z $extra ]] || bad "unexpected permissions: $extra"

for abi in $(unzip -Z1 "$apk" 'lib/*' | cut -d/ -f2 | sort -u); do
    unzip -Z1 "$apk" "lib/$abi/libkpz_ffi.so" >/dev/null 2>&1 || bad "no core for $abi"
done
"$tools/zipalign" -c -P 16 4 "$apk" >/dev/null || bad "libraries are not aligned to 16 KB"
# Whole output first: with pipefail, grep -q would end the pipe early.
badging="$("$tools/aapt2" dump badging "$apk")"
[[ $badging != *application-debuggable* ]] || bad "it is a debug build"
# Read, not unpacked: names that differ only in case clash on a Mac.
# JNA's published library holds a path of its own author.
paths="$(unzip -p "$apk" -x 'lib/*/libjnidispatch.so' | LC_ALL=C grep -aoE '/(Users|home)/[a-z][A-Za-z0-9_.-]*' | wc -l || true)"
[[ $paths -eq 0 ]] || bad "a private path is inside"
echo "check-apk: fine ($(du -h "$apk" | cut -f1 | tr -d ' '))"
