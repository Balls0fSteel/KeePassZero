#!/usr/bin/env bash
# Build the GTK editor on Linux. Only the packaging tool fetches the pinned
# AppImage runtime, and only if a local copy isn't supplied.
set -euo pipefail
cd "$(dirname "$0")/../.."
arch=${1:-$(uname -m)}
case "$arch" in
  aarch64)
    asset=657373827
    digest=9a72a744d221576c9347ec074243acc5c3c7568896b12714e0e82e9f0bf47900 ;;
  x86_64)
    asset=657374641
    digest=617aa77314d57c8b8e4fae9c3f0b35af7b30d5529cb69e98f64f92510ed98a46 ;;
  *) echo "Expected aarch64 or x86_64" >&2; exit 2 ;;
esac
export CARGO_INCREMENTAL=0
export CARGO_ENCODED_RUSTFLAGS="--remap-path-prefix=$HOME=build"$'\x1f'"--remap-path-prefix=$PWD=src"
export CARGO_TARGET_DIR="$PWD/target"
args=()
bin="$CARGO_TARGET_DIR/release/vaultbadger"
if [[ $arch != "$(uname -m)" ]]; then
    target="$arch-unknown-linux-gnu"
    args=(--target "$target")
    bin="$CARGO_TARGET_DIR/$target/release/vaultbadger"
fi

mkdir -p dist/linux
scratch=$(mktemp -d dist/linux/.build.XXXXXXXX)
trap 'rm -rf -- "$scratch"' EXIT
runtime="$scratch/runtime-$arch"
if [[ -n ${KPZ_RUNTIME_DIR:-} ]]; then
    cp "$KPZ_RUNTIME_DIR/runtime-$arch" "$runtime"
else
    curl -fsSL --proto '=https' -H 'Accept: application/octet-stream' \
        "https://api.github.com/repos/AppImage/type2-runtime/releases/assets/$asset" -o "$runtime"
fi
echo "$digest  $runtime" | sha256sum --check --status || { echo "Invalid AppImage runtime" >&2; exit 1; }

nice -n 19 cargo build --locked --release -p kpz-linux --features linux-ui "${args[@]}"
# The app copies the proxy to the user's data folder when browser integration is turned on.
nice -n 19 cargo build --locked --release -p kpz-browser --bin vaultbadger-proxy "${args[@]}"
version=$(cargo metadata --locked --format-version 1 --no-deps | jq -er '.packages[] | select(.name=="kpz-linux") | .version')
id=org.vaultbadger.VaultBadger
app="$scratch/VaultBadger.AppDir"
install -Dm755 "$bin" "$app/usr/bin/vaultbadger"
install -Dm755 "$(dirname "$bin")/vaultbadger-proxy" "$app/usr/bin/vaultbadger-proxy"
install -Dm755 packaging/linux/AppRun "$app/AppRun"
install -Dm644 packaging/linux/vaultbadger-kdbx.xml "$app/usr/share/mime/packages/vaultbadger-kdbx.xml"
install -Dm644 "packaging/linux/$id.desktop" "$app/usr/share/applications/$id.desktop"
cp "$app/usr/share/applications/$id.desktop" "$app/"
desktop-file-validate "$app/$id.desktop"
install -Dm644 site/img/icon-128.png "$app/usr/share/icons/hicolor/128x128/apps/$id.png"
cp site/img/icon-128.png "$app/$id.png"
ln -s "$id.png" "$app/.DirIcon"
install -Dm644 -t "$app/usr/share/doc/vaultbadger" LICENSE.md THIRD-PARTY-NOTICES.md
nice -n 19 mksquashfs "$app" "$scratch/filesystem" -all-root -noappend -comp gzip -no-progress -quiet
name="VaultBadger-$version-$arch.AppImage"
cat "$runtime" "$scratch/filesystem" > "$scratch/$name"
chmod 755 "$scratch/$name"
mv "$scratch/$name" "dist/linux/$name"
(cd dist/linux && sha256sum "$name" > "$name.sha256" && cat "$name.sha256")
