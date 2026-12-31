#!/usr/bin/env bash
# Offline checks for a universal Mac Release build. Never print signing identifiers.
set -euo pipefail
fail() { echo "Bundle check failed: $1" >&2; exit 1; }
[[ $# == 2 ]] || fail "expected --local, --team or --internal and a path to the app"
case "$1" in --local|--team|--internal) ;; *) fail "invalid mode" ;; esac
app="$2"
extension="$app/Contents/PlugIns/VaultBadgerAutoFill.appex"
scratch=$(mktemp -d)
trap 'rm -f "$scratch/app" "$scratch/extension" "$scratch/profile"; rmdir "$scratch"' EXIT
plist() { /usr/libexec/PlistBuddy -c "Print :$2" "$1" 2>/dev/null; }
info() { plist "$1/Contents/Info.plist" "$2"; }
check_paths() {
    local result
    [[ -x "$1" ]] || fail "missing executable"
    if LC_ALL=C grep -aFq -e '/Users/' -e '/Volumes/' -e '/var/folders/' \
        -e "$HOME/" -e "$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)/" "$1"; then
        fail "private build path in executable"
    else
        result=$?
        [[ $result == 1 ]] || fail "could not scan executable"
    fi
}
# Xcode export can leave a valid development signature on a resource
# bundle. Verify the actual signing leaf against the enclosing profile.
check_internal_signing() {
    local bundle=$1 kind=$2 leaf requirement
    security cms -D -i "$bundle/Contents/embedded.provisionprofile" >"$scratch/profile" 2>/dev/null ||
        fail "$kind profile decode"
    [[ $(plist "$scratch/$kind" com.apple.security.get-task-allow) != true ]] || fail "$kind debug permission"
    leaf=$(plutil -extract DeveloperCertificates.0 raw "$scratch/profile" |
        base64 -D | shasum | awk '{print $1}') || fail "$kind distribution certificate"
    # codesign certificate requirements identify a certificate by its SHA-1 fingerprint.
    requirement="certificate leaf = H\"$leaf\""
    codesign -dvv "$bundle" 2>&1 | grep '^Authority=Apple Distribution:' >/dev/null ||
        fail "$kind distribution identity"
    codesign --verify --strict -R="$requirement" "$bundle" 2>/dev/null || fail "$kind profile signer"
    codesign --verify --strict -R="$requirement" "$bundle/Contents/Resources/KPZUI_KPZUI.bundle" 2>/dev/null ||
        fail "$kind UI resource signer"
    if [[ $kind == app ]]; then
        [[ $(info "$bundle" TFInternalTestingOnly) == true ]] || fail "internal testing flag"
        codesign --verify --strict -R="$requirement" "$bundle/Contents/Helpers/vaultbadger-proxy" 2>/dev/null ||
            fail "browser helper signer"
    fi
}
for kind in app extension; do
    bundle="${!kind}"
    [[ -d "$bundle" ]] || fail "missing $kind"
    codesign --verify --strict "$bundle" 2>/dev/null || fail "$kind signature"
    [[ $(info "$bundle" CFBundleDisplayName) == VaultBadger ]] || fail "$kind display name"
    executable="$bundle/Contents/MacOS/$(info "$bundle" CFBundleExecutable)"
    check_paths "$executable"
    archs=" $(lipo -archs "$executable") "
    [[ "$archs" == *" arm64 "* && "$archs" == *" x86_64 "* ]] || fail "$kind architectures"
    # The privacy manifest, and none of the system functions Apple lists that it does not name
    # (boot time, disk space, keyboards). App Store Connect refuses an iPhone build with an
    # undeclared one. The iPhone app shares most of this code; its own part is not checked here.
    manifest="$bundle/Contents/Resources/PrivacyInfo.xcprivacy"
    plutil -lint -s "$manifest" >/dev/null 2>&1 || fail "$kind privacy manifest"
    [[ $(plist "$manifest" NSPrivacyTracking) == false ]] || fail "$kind privacy manifest content"
    for category in UserDefaults FileTimestamp; do
        plutil -convert xml1 -o - "$manifest" | grep -F "NSPrivacyAccessedAPICategory$category<" >/dev/null ||
            fail "$kind privacy manifest content"
    done
    # Properties are reached by method name, so they are not among the undefined symbols.
    used=$(nm -arch arm64 -u "$executable" && otool -arch arm64 -v -s __TEXT __objc_methname "$executable") ||
        fail "$kind system functions"
    if grep -E '_f?stat(v?fs)$|_f?getattrlist(at)?$|_mach_absolute_time$|NSURLVolume(Total|Available)Capacity|NSFileSystem(Free)?Size$|(^|[^A-Za-z])(systemUptime|activeInputModes)$' \
        <<<"$used" >/dev/null; then
        fail "$kind uses a system function the privacy manifest does not name"
    fi
    codesign -d --entitlements :- "$bundle" >"$scratch/$kind" 2>/dev/null || fail "$kind entitlements"
    [[ $(plist "$scratch/$kind" com.apple.security.app-sandbox) == true ]] || fail "$kind sandbox"
    for capability in network.client network.server; do
        [[ $(plist "$scratch/$kind" "com.apple.security.$capability") != true ]] || fail "$kind network"
    done
    if [[ $1 != --local ]]; then
        [[ -s "$bundle/Contents/embedded.provisionprofile" ]] || fail "$kind profile"
        if [[ $1 == --internal ]]; then check_internal_signing "$bundle" "$kind"; fi
    fi
done
check_paths "$app/Contents/Helpers/vaultbadger-proxy"
id=$(info "$app" CFBundleIdentifier)
document=CFBundleDocumentTypes:0
imported=UTImportedTypeDeclarations:0
[[ $(info "$app" "$document:CFBundleTypeRole") == Editor ]] || fail "database role"
[[ $(info "$app" "$document:LSHandlerRank") == Alternate ]] || fail "database handler rank"
[[ $(info "$app" "$document:LSItemContentTypes:0") == org.keepass.kdbx ]] || fail "database type"
[[ $(info "$app" "$imported:UTTypeIdentifier") == org.keepass.kdbx ]] || fail "imported type"
[[ $(info "$app" "$imported:UTTypeTagSpecification:public.filename-extension:0") == kdbx ]] || fail "database extension"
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
if [[ $1 != --local ]]; then
    [[ "$id" != org.example.* ]] || fail "placeholder identifier"
    for key in com.apple.security.application-groups keychain-access-groups; do
        group=$(plist "$scratch/app" "$key:0")
        [[ -n "$group" && $(plist "$scratch/extension" "$key:0") == "$group" ]] || fail "$key mismatch"
    done
    [[ $(plist "$scratch/extension" com.apple.developer.authentication-services.autofill-credential-provider) == true ]] || fail "AutoFill entitlement"
fi
echo "Mac app and embedded AutoFill extension passed $1 checks."
