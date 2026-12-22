#!/usr/bin/env bash
# Runs the Android tests that need a device, on one emulator or phone.
#
#   tools/android-test.sh <serial> [core|cloud|fill|app|offline]...   default: all
#   app is the online app, offline the one without internet (D38)
#
# Build first: cd android && ./gradlew assembleDebug assembleAndroidTest
# Several devices can run at the same time. The passkey tests need Android 14 or later with
# Play services. Results go to target/android/device-tests/<serial>-<module>.txt.
set -uo pipefail
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
serial="${1:?serial, see: adb devices}"; shift
[[ $# -gt 0 ]] || set -- core cloud fill app offline
sdk="${ANDROID_HOME:-$(sed -n 's/^sdk\.dir=//p' "$root/android/local.properties")}"
adb=("$sdk/platform-tools/adb" -s "$serial")
aapt="$(ls -d "$sdk"/build-tools/* | sort -V | tail -1)/aapt2"
built="$root/target/android" out="$root/target/android/device-tests" failed=0
mkdir -p "$out"

put() { "${adb[@]}" install -r -t -g "$1" >/dev/null || { echo "cannot install $(basename "$1")" >&2; exit 1; }; }
name() { "$aapt" dump packagename "$1"; }

for module in "$@"; do
    test="$built/$module/outputs/apk/androidTest/debug/$module-debug-androidTest.apk"
    app=""
    if [[ $module == app || $module == offline ]]; then
        kind=online; [[ $module == offline ]] && kind=offline
        test="$built/app/outputs/apk/androidTest/$kind/debug/app-$kind-debug-androidTest.apk"
        app="$built/app/outputs/apk/$kind/debug/app-$kind-debug.apk"
    fi
    client="$built/fillclient/outputs/apk/debug/fillclient-debug.apk"
    [[ -n $app ]] && put "$app"
    [[ $module == fill ]] && put "$client"
    put "$test"
    log="$out/$serial-$module.txt"
    "${adb[@]}" shell am instrument -w -r "$(name "$test")/androidx.test.runner.AndroidJUnitRunner" >"$log" 2>&1
    if grep -q '^OK (' "$log"; then
        echo "$serial $module: $(grep '^OK (' "$log")"
    else
        failed=1
        echo "$serial $module: FAILED"
        grep -E '^(FAILURES|Tests run|[0-9]+\) |INSTRUMENTATION_(FAILED|RESULT: shortMsg))' "$log"
    fi
    "${adb[@]}" uninstall "$(name "$test")" >/dev/null
    [[ -n $app ]] && "${adb[@]}" uninstall "$(name "$app")" >/dev/null
    [[ $module == fill ]] && "${adb[@]}" uninstall "$(name "$client")" >/dev/null
done
exit $failed
