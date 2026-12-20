#!/usr/bin/env bash
# Local preview. A public release also needs the static runtime licence review.
set -euo pipefail
cd "$(dirname "$0")/../.."
arch=${1:-$(uname -m)}
case "$arch" in
  aarch64) machine=AArch64 ;;
  x86_64) machine="Advanced Micro Devices X86-64" ;;
  *) echo "Expected aarch64 or x86_64" >&2; exit 2 ;;
esac
export LC_ALL=C CARGO_INCREMENTAL=0 CARGO_TARGET_DIR="$PWD/target"
export CARGO_ENCODED_RUSTFLAGS="--remap-path-prefix=$HOME=build"$'\x1f'"--remap-path-prefix=$PWD=src"$'\x1f-C\x1ftarget-feature=+crt-static'
target="$arch-unknown-linux-gnu"
nice -n 19 cargo build --locked --release --target "$target" -p kpz-cli --features tui
version=$(cargo metadata --locked --format-version 1 --no-deps | jq -er '.packages[] | select(.name=="kpz-cli") | .version')
file="$CARGO_TARGET_DIR/$target/release/kpz"
elf=$(readelf -W -h -l -d "$file")
if ! grep -Eq 'Type: +DYN ' <<<"$elf" || ! grep -Fq "$machine" <<<"$elf" ||
   grep -Eq 'INTERP|NEEDED' <<<"$elf"; then
    echo "Expected a static PIE for $arch" >&2
    exit 1
fi
if grep -aFq -e "$HOME/" -e "$PWD/" "$file"; then
    echo "Build path found in executable" >&2
    exit 1
fi
mkdir -p dist/linux
scratch=$(mktemp -d dist/linux/.terminal.XXXXXXXX)
trap 'rm -rf -- "$scratch"' EXIT
name="kpz-static-$version-$arch"
install -m755 "$file" "$scratch/$name"
cp LICENSE.md THIRD-PARTY-NOTICES.md "$scratch/"
(cd "$scratch" && nice -n 19 tar --owner=0 --group=0 --numeric-owner -czf "$name.tar.gz" "$name" LICENSE.md THIRD-PARTY-NOTICES.md &&
    sha256sum "$name" "$name.tar.gz" > "$name.sha256")
mv "$scratch/$name"{,.sha256,.tar.gz} dist/linux/
(cd dist/linux && sha256sum --check "$name.sha256")
