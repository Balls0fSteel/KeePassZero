#!/usr/bin/env bash
# Offline checks for a universal Mac Release build. Never print signing identifiers.
set -euo pipefail
fail() { echo "Bundle check failed: $1" >&2; exit 1; }
[[ $# == 2 ]] || fail "expected --local or --team and a path to the app"
case "$1" in --local|--team) ;; *) fail "invalid mode" ;; esac
app="$2"
extension="$app/Contents/PlugIns/KeePassZeroAutoFill.appex"
scratch=$(mktemp -d)
trap 'rm -f "$scratch/app" "$scratch/extension"; rmdir "$scratch"' EXIT
plist() { /usr/libexec/PlistBuddy -c "Print :$2" "$1" 2>/dev/null; }
info() { plist "$1/Contents/Info.plist" "$2"; }
for kind in app extension; do
    bundle="${!kind}"
    [[ -d "$bundle" ]] || fail "missing $kind"
    codesign --verify --strict "$bundle" 2>/dev/null || fail "$kind signature"
    executable="$bundle/Contents/MacOS/$(info "$bundle" CFBundleExecutable)"
    [[ -x "$executable" ]] || fail "$kind executable"
    archs=" $(lipo -archs "$executable") "
    [[ "$archs" == *" arm64 "* && "$archs" == *" x86_64 "* ]] || fail "$kind architectures"
    codesign -d --entitlements :- "$bundle" >"$scratch/$kind" 2>/dev/null || fail "$kind entitlements"
    [[ $(plist "$scratch/$kind" com.apple.security.app-sandbox) == true ]] || fail "$kind sandbox"
    for capability in network.client network.server; do
        [[ $(plist "$scratch/$kind" "com.apple.security.$capability") != true ]] || fail "$kind network"
    done
    if [[ $1 == --team ]]; then
        [[ -s "$bundle/Contents/embedded.provisionprofile" ]] || fail "$kind profile"
    fi
done
id=$(info "$app" CFBundleIdentifier)
[[ -n "$id" && $(info "$extension" CFBundleIdentifier) == "$id.autofill" ]] || fail "extension ID"
for key in CFBundleVersion CFBundleShortVersionString; do
    value=$(info "$app" "$key")
    [[ -n "$value" && $(info "$extension" "$key") == "$value" ]] || fail "$key mismatch"
done
resources="$app/Contents/Resources"
[[ -s "$resources/AppIcon.icns" ]] || fail "icon"
for notice in LICENSE.md THIRD-PARTY-NOTICES.md; do
    [[ -s "$resources/$notice" ]] || fail "missing $notice"
done
[[ -s "$resources/KPZUI_KPZUI.bundle/Contents/Resources/en.lproj/Localizable.strings" ]] || fail "strings"
[[ $(info "$extension" NSExtension:NSExtensionPointIdentifier) == com.apple.authentication-services-credential-provider-ui ]] || fail "extension point"
for item in Passwords Passkeys OneTimeCodes; do
    key="NSExtension:NSExtensionAttributes:ASCredentialProviderExtensionCapabilities:Provides$item"
    [[ $(info "$extension" "$key") == true ]] || fail "$item capability"
done
if [[ $1 == --team ]]; then
    [[ "$id" != org.example.* ]] || fail "placeholder identifier"
    for key in com.apple.security.application-groups keychain-access-groups; do
        group=$(plist "$scratch/app" "$key:0")
        [[ -n "$group" && $(plist "$scratch/extension" "$key:0") == "$group" ]] || fail "$key mismatch"
    done
    [[ $(plist "$scratch/extension" com.apple.developer.authentication-services.autofill-credential-provider) == true ]] || fail "AutoFill entitlement"
fi
echo "Mac app and embedded AutoFill extension passed $1 checks."
