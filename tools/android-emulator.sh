#!/usr/bin/env bash
# Headless Android emulators for the app's tests: no window, no sound, low priority.
#
#   tools/android-emulator.sh up 34|36|36-16k   boot (creates the device once), wait, print its serial
#   tools/android-emulator.sh down <serial>     shut that one down
#
# The three have fixed ports, so they can run together: 5554, 5556, 5558. Devices live in
# `avd` next to the SDK. Needs the emulator and the Play Store images of those versions.
set -euo pipefail
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
sdk="${ANDROID_HOME:-$(sed -n 's/^sdk\.dir=//p' "$root/android/local.properties")}"
export ANDROID_HOME="$sdk" ANDROID_AVD_HOME="${ANDROID_AVD_HOME:-$(dirname "$sdk")/avd}"
[[ -z "${JAVA_HOME:-}" && -d "$(dirname "$sdk")/jdk/Contents/Home" ]] && export JAVA_HOME="$(dirname "$sdk")/jdk/Contents/Home"
adb="$sdk/platform-tools/adb"
case "${1:-}" in
    up)
        case "${2:-}" in
            34) port=5554 image="system-images;android-34;google_apis_playstore;arm64-v8a" ;;
            36) port=5556 image="system-images;android-36;google_apis_playstore;arm64-v8a" ;;
            36-16k) port=5558 image="system-images;android-36;google_apis_playstore_ps16k;arm64-v8a" ;;
            *) echo "which: 34, 36 or 36-16k" >&2; exit 2 ;;
        esac
        name="kpz-$2" serial="emulator-$port"
        mkdir -p "$ANDROID_AVD_HOME"
        if [[ ! -d "$ANDROID_AVD_HOME/$name.avd" ]]; then
            echo no | "$sdk/cmdline-tools/latest/bin/avdmanager" create avd -n "$name" -k "$image" -d pixel_7 >/dev/null
            printf 'hw.keyboard=yes\nhw.ramSize=3072\n' >>"$ANDROID_AVD_HOME/$name.avd/config.ini"
        fi
        if ! "$adb" -s "$serial" get-state >/dev/null 2>&1; then
            nohup nice -n 19 "$sdk/emulator/emulator" -avd "$name" -port "$port" -no-window -no-audio \
                -no-boot-anim -no-snapshot -gpu swiftshader_indirect -camera-back virtualscene \
                >"$ANDROID_AVD_HOME/$name.log" 2>&1 &
        fi
        for _ in $(seq 180); do
            [[ "$("$adb" -s "$serial" shell getprop sys.boot_completed 2>/dev/null | tr -d '\r')" == 1 ]] && break
            sleep 1
        done
        [[ "$("$adb" -s "$serial" shell getprop sys.boot_completed 2>/dev/null | tr -d '\r')" == 1 ]] || { echo "$name did not start" >&2; exit 1; }
        for s in window_animation_scale transition_animation_scale animator_duration_scale; do
            "$adb" -s "$serial" shell settings put global $s 0
        done
        "$adb" -s "$serial" shell input keyevent 82
        echo "$serial"
        ;;
    down) "$adb" -s "${2:?serial}" emu kill ;;
    *) sed -n '2,10p' "$0" | sed 's/^# \{0,1\}//'; exit 2 ;;
esac
